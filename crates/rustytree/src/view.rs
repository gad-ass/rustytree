//! The window: the bar, the tree, the map and the lists, the settings and the questions asked over them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, Div, DragMoveEvent, Entity, FocusHandle, FontWeight, HoverListenerMode, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, NavigationDirection, Pixels,
    Point, ScrollHandle, ScrollStrategy, SharedString, Stateful, StyleRefinement, UniformListScrollHandle, Window, WindowBackgroundAppearance, canvas, div, px, relative, uniform_list};
use rf_ui::input::{Input, InputEvent, InputState};
use rf_ui::scrollbar::{Scrollbar, ScrollbarMode};
use rf_ui::title_bar::{Labels, Surface, TitleBar};
use rf_ui::{Icon, IconName as I, h_flex, v_flex};
use rustytree_scan::changes::How;
use rustytree_scan::dupes::Step;
use rustytree_scan::map::{self, Loose, What};
use rustytree_scan::piles::{Numbered, Pile};
use rustytree_scan::same::Same;
use rustytree_scan::saved::Head;
use rustytree_scan::watch::Watch;
use rustytree_scan::{Filter, Kind, Method, NodeId, Options, Outcome, Scan, State, Tree};

use crate::age::Age;
use crate::aim::{Aim, Means};
use crate::ask::{self, Card, List, Said, Tone};
use crate::basket::{self, Basket};
use crate::beside::{self, Spot};
use crate::cloud::{self, Here};
use crate::copies::{self, Copies, Line, Stay};
use crate::fetch::{self, Bad, Fetch};
use crate::folders::Folders;
use crate::hand::Hand;
use crate::kept::{self, Compare, Kept};
use crate::flow::{Drawn, Flow};
use crate::lang::{self, LANGS, say};
use crate::look::{self, Look, opaque};
use crate::model::{self, Ask, Model, Row, Tab};
use crate::older::{self, Older, Ticked};
use crate::paint::{self, Map, Marked};
use crate::preview::{Preview, Told};
use crate::queue::{self, Done, Job, Lock};
use crate::ready;
use crate::recycle::{self, Asked, Checked, No};
use crate::settings::{AgeColors, By, COLORS, Column, CopyColors, OlderColors, Paint, Settings, Small};
use crate::shade::{self, Shade, Way};
use crate::spots::Spots;
use crate::text;
use crate::win::{self, Drive};
use crate::Args;

#[path = "moving.rs"]
mod moving;
#[path = "clouded.rs"]
mod clouded;
#[path = "back.rs"]
mod back;
#[path = "start.rs"]
mod start;
#[path = "newer.rs"]
mod newer;
#[path = "tidy.rs"]
mod tidy;
#[path = "keys.rs"]
mod keys;

/// So long the map keeps its places while files go to the bin.
const MAP_RESTS: Duration = Duration::from_secs(2);
const ROW: f32 = 30.;
use clouded::Clouded;
use keys::{Area, Keys};

/// Why an entry has no box.
fn needed() -> &'static str {
    say("Windows, a program or your account needs this, so it stays.")
}

/// The columns after the name, in their order, and how wide they are.
const COLUMNS: [(Column, f32); 6] = [(Column::Share, 118.), (Column::Size, 76.), (Column::Disk, 76.), (Column::Files, 78.), (Column::Folders, 70.), (Column::Date, 88.)];
/// The column of the duplicates, which is there only beside them.
const COPIES: f32 = 88.;
/// The column of what changed, which is there only beside an earlier scan.
const CHANGE: f32 = 84.;
/// A line of the list of what changed: two lines of text.
const CHANGED_ROW: f32 = 44.;
/// More colours for the types than the ones they start with.
const SWATCHES: [&str; 14] = ["#B02839", "#E0533D", "#C67B02", "#C9B22C", "#6FAF7A", "#2E8B57", "#1FA39A", "#00A1D9", "#3B7DD8", "#5665F9", "#9E50AB", "#D65C9E", "#8A6D5A", "#65656D"];

/// The look before the first frame: rustyfiles' file, else Windows' light or dark.
pub fn first_look(a: &Args, cx: &App) -> Look {
    let read = look::file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| Look::parse(&t));
    let mut l = read.unwrap_or_else(|| {
        Look::plain(match a.theme.as_deref() {
            Some("light") => false,
            Some("dark" | "black") => true,
            _ => rf_ui::theme::dark(cx.window_appearance()),
        })
    });
    if let Some(code) = a.lang.clone().filter(|c| c != "system") {
        l.language = code;
    }
    l
}

/// The language chosen in this window's settings, else the look's. It decides too from which side the window is laid out.
pub fn set_language(s: &Settings, l: &Look) {
    lang::set(if s.language.is_empty() { &l.language } else { &s.language });
    gpui::set_layout_rtl(lang::now().is_rtl());
}

/// What the edge a line begins at is called in the window's coordinates: a place given with `left` or `right` is not mirrored.
fn at_start(d: Div, v: impl Into<Pixels>) -> Div {
    let v: Pixels = v.into();
    if gpui::layout_rtl() { d.right(v) } else { d.left(v) }
}

fn at_end(d: Div, v: impl Into<Pixels>) -> Div {
    let v: Pixels = v.into();
    if gpui::layout_rtl() { d.left(v) } else { d.right(v) }
}

/// The files with a frame on the map, in words.
fn framed_words() -> String {
    say("Framed: files that take {n}% of the whole or more").replace("{n}", &paint::FRAMED.to_string())
}

/// What is free on a drive.
fn free_words(d: &Drive) -> String {
    format!("{}: {} / {}", say("Free space"), text::size(d.free), text::size(d.all))
}

/// The same colours for rustyfiles' controls (its tooltips and scroll bars).
pub fn set_theme(l: &Look, cx: &mut App) {
    let font_family = l.font.clone().map_or_else(|| rf_ui::theme::system_font(cx), SharedString::from);
    cx.set_global(rf_ui::Theme { dark: l.dark, material: rf_ui::look::Material::Automatic, card: l.card, text: l.ink, text_secondary: l.ink2, border: l.border, accent: l.accent, font_family, animations: || true });
}

/// What is asked over the window.
#[derive(Clone)]
enum Over {
    Drives,
    Settings,
    /// The ready-made filters, under the field.
    Filters,
    /// `alone`: the file itself, where it also stands for numbered ones.
    Menu { node: NodeId, alone: bool, at: Point<Pixels>, in_map: bool },
    /// Of a group in one of the lists of "Clean up".
    Group { group: usize, at: Point<Pixels> },
    /// It is being looked at whether the Recycle Bin takes it; `alone` as above.
    Check(NodeId, bool),
    /// `true`: asked again, because it changed since the first question.
    Delete(NodeId, Rc<Checked>, bool),
    /// Whether all these numbered files go to the bin.
    DeleteNumbered(Rc<Going>),
    /// A folder that is not moved: the filter hides so many files in it, of that size.
    Hidden(NodeId, u64, u64),
    /// Whether the marked copies go to the bin, all or those of one group: how many, and what that frees, and which.
    DeleteCopies(u64, u64, Option<usize>, Rc<Vec<NodeId>>),
    /// It is being looked at whether the bin takes the marked older versions, and then whether they go.
    CheckOlder,
    DeleteOlder(Rc<GoingOlder>),
    Problem(Said),
    /// Whether the preview is fetched, because no rustyfiles is here.
    GetPreview,
    /// It could not be fetched, because of the network or of GitHub: why, with a way to its page.
    NotFetched(&'static str),
    /// RustyTree itself could not be updated: why, with a way to its page.
    NotUpdated(String),
    /// What was collected for the bin, with a way to take it out again.
    Basket,
    /// It is being looked at whether the bin takes all of that, and then whether it goes.
    CheckBasket,
    DeleteBasket(Rc<GoingBasket>),
    /// What is in Windows' bin, and the way to empty it.
    Bin,
    /// Whether the bin of a drive, or of all, is emptied; `true`: asked again, because something else is in it now.
    EmptyBin(Option<PathBuf>, recycle::Held, bool),
    /// The earlier scans of this folder, to choose one.
    Earlier(Point<Pixels>),
    /// Whether the remembered scans are taken away: how many, and how much they take.
    Forget(u64, u64),
    /// What changed in the last versions.
    News,
    /// Asked once, at the first start: whether to add the entry to the menu of folders.
    First,
    /// All that goes to the bin or waits for it.
    Queue,
    /// Where something lay that was to be put back lies something else now.
    Taken(Rc<back::Taken>),
    /// The window is closed while a list goes: whether the rest goes too.
    Closing,
}

impl Over {
    /// Enter closes it: "OK" under a message, and "Cancel" under a question before the bin, never what the question is about.
    fn enter_closes(&self) -> bool {
        matches!(self, Over::Problem(_) | Over::NotFetched(_) | Over::NotUpdated(_) | Over::Check(..) | Over::Delete(..) | Over::DeleteNumbered(_) | Over::Hidden(..) | Over::DeleteCopies(..) | Over::CheckOlder | Over::DeleteOlder(_)
            | Over::CheckBasket | Over::DeleteBasket(_) | Over::EmptyBin(..) | Over::Forget(..) | Over::Closing | Over::Taken(_))
    }

    /// It has a list of its own, whose rows can be looked at and have a menu: the questions, the messages and what was collected.
    fn has_rows(&self) -> bool {
        !matches!(self, Over::Drives | Over::Settings | Over::Filters | Over::Menu { .. } | Over::Group { .. } | Over::Bin | Over::Earlier(_) | Over::News | Over::Queue)
    }

    /// How many rows there are of which one can be left out.
    fn can_leave_out(&self) -> bool {
        match self {
            Over::Basket => true,
            Over::DeleteNumbered(g) => g.rows.len() > 1,
            Over::DeleteOlder(g) => g.rows.len() > 1,
            Over::DeleteBasket(g) => g.rows.len() > 1,
            Over::DeleteCopies(_, _, _, nodes) => nodes.len() > 1,
            _ => false,
        }
    }
}

/// What the Delete key and the button below are about. The line of a group stands for all its versions, not for the newest one, which is
/// only what the map and the preview show for it: nothing is chosen there.
fn target(selected: Option<NodeId>, at_head: bool) -> Option<NodeId> {
    selected.filter(|_| !at_head)
}

/// Numbered files a question is about: exactly these go, whatever is shown by then.
struct Going {
    name: String,
    folder: PathBuf,
    files: Vec<(NodeId, Checked)>,
    rows: Arc<Vec<ask::Row>>,
    size: u64,
    /// So many more of them the filter hides; they stay.
    hidden: u64,
}

/// What was collected and a question is about: exactly this goes.
struct GoingBasket {
    rows: Arc<Vec<ask::Row>>,
    files: Vec<(NodeId, Checked)>,
    /// How many of the files each row stands for.
    each: Vec<usize>,
}

/// Older versions a question is about: exactly these go.
struct GoingOlder {
    files: Vec<(NodeId, Checked)>,
    /// For each of them, the versions beside it that stay.
    stay: Vec<copies::Stays>,
    /// The versions, each once: those of groups where something does not fit first.
    rows: Arc<Vec<ask::Row>>,
    /// How many of the files each row stands for.
    each: Vec<usize>,
}

/// `all` without what the rows that `goes` names stand for, where each row stands for so many of them.
fn without<T: Clone>(all: &[T], each: &[usize], goes: impl Fn(usize) -> bool) -> Vec<T> {
    let mut from = 0;
    each.iter().enumerate().flat_map(|(i, n)| {
        let of = &all[from..from + n];
        from += n;
        if goes(i) { &[] } else { of }
    }).cloned().collect()
}

/// The same with a row for each.
fn without_one<T: Clone>(all: &[T], goes: impl Fn(usize) -> bool) -> Vec<T> {
    all.iter().enumerate().filter(|x| !goes(x.0)).map(|x| x.1.clone()).collect()
}

/// A question with some of its rows left out: those stay where they are.
impl Going {
    fn without(&self, goes: impl Fn(usize) -> bool) -> Going {
        let files = without_one(&self.files, &goes);
        Going { name: self.name.clone(), folder: self.folder.clone(), rows: Arc::new(without_one(&self.rows, &goes)), size: files.iter().map(|f| f.1.size).sum(), files, hidden: self.hidden }
    }
}

impl GoingBasket {
    fn without(&self, goes: impl Fn(usize) -> bool) -> GoingBasket {
        GoingBasket { rows: Arc::new(without_one(&self.rows, &goes)), files: without(&self.files, &self.each, &goes), each: without_one(&self.each, &goes) }
    }
}

impl GoingOlder {
    fn without(&self, goes: impl Fn(usize) -> bool) -> GoingOlder {
        GoingOlder { files: without(&self.files, &self.each, &goes), stay: without(&self.stay, &self.each, &goes), rows: Arc::new(without_one(&self.rows, &goes)), each: without_one(&self.each, &goes) }
    }
}

fn no_program_words() -> &'static str {
    say("The preview needs rustyfiles 1.3.3 or later, and it was not found. Install or update rustyfiles, or start RustyTree from it.")
}

fn away_words() -> &'static str {
    say("This file is only in the cloud. A preview would download it.")
}

pub(crate) fn hwnd(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Puts what the look names behind the window: Windows' material, or HyperGlass. True when the glass was started.
fn lay_material(l: &Look, window: &Window) -> bool {
    if crate::page::embedded() { return false }
    let h = hwnd(window);
    let glass = l.glass.is_some_and(|[frost, tint, refraction, saturation]| {
        // (a value the file does not name is not a number, which the glass takes as its default)
        rf_glass::set_look(rf_glass::LookParams { frost, tint, refraction, saturation }.clamped());
        rf_glass::attach(h, l.dark)
    });
    if !glass {
        rf_glass::detach(h);
    }
    window.set_background_appearance(if glass { WindowBackgroundAppearance::Transparent } else { l.material });
    glass
}

/// What is asked about the tiles in every picture, looked up once for a map.
/// A setting on a slider: the places `0..=max` of its thumb, and what each means.
#[derive(Clone, Copy)]
struct Slider {
    id: &'static str,
    max: u8,
    /// The step of Shift and of Page Up and Down.
    big: u8,
    at: fn(&Settings) -> u8,
    put: fn(&mut Settings, u8),
    /// The value as the row says it.
    words: fn(&Settings) -> String,
    /// The map is laid out anew for it, not only drawn.
    lays: bool,
}

const ROUND: Slider = Slider { id: "round", max: 12, big: 3, at: |s| s.round.round() as u8, put: |s, p| s.round = p as f32, words: |s| format!("{:.0}", s.round), lays: false };
const GAPS: Slider = Slider { id: "gaps", max: 12, big: 4, at: |s| (s.gaps * 4.).round() as u8, put: |s, p| s.gaps = p as f32 / 4., words: |s| format!("{:.0}%", s.gaps * 100.), lays: true };
const DEPTH: Slider = Slider { id: "depth", max: 39, big: 5, at: |s| s.depth.max(1) - 1, put: |s, p| s.depth = p + 1, words: |s| s.depth.to_string(), lays: true };

const THUMB: f32 = 16.;

impl Slider {
    /// The place under a pointer at `x`, on a slider that begins at `left` and is `wide`.
    fn under(&self, x: f32, left: f32, wide: f32) -> u8 {
        let lane = (wide - THUMB).max(1.);
        (((x - left - THUMB / 2.) / lane).clamp(0., 1.) * self.max as f32).round() as u8
    }

    /// Where a press puts the thumb: under the pointer, or for the second press of a double click (and any after it) at the default;
    /// and whether it was that.
    fn press(&self, under: u8, clicks: usize) -> (u8, bool) {
        if clicks >= 2 { ((self.at)(&Settings::default()).min(self.max), true) } else { (under, false) }
    }

    fn key(&self, now: u8, key: &str, shift: bool) -> Option<u8> {
        let step = if shift { self.big } else { 1 };
        Some(match key {
            "left" | "down" => now.saturating_sub(step),
            "right" | "up" => (now + step).min(self.max),
            "pagedown" => now.saturating_sub(self.big),
            "pageup" => (now + self.big).min(self.max),
            "home" => 0,
            "end" => self.max,
            _ => return None,
        })
    }
}

struct SliderDrag(&'static str);

/// What Space looks at beside what is chosen: the thing under the pointer, unless the arrow keys were used last. `None`: what is chosen, if
/// anything is.
fn look_at<T: PartialEq>(pointed: Option<T>, chosen: Option<T>, by_keys: bool) -> Option<T> {
    pointed.filter(|p| if by_keys { chosen.is_none() } else { chosen.as_ref() != Some(p) })
}

/// How the map shows what is marked, and what it was worked out from.
struct Aged {
    model: Rc<Model>,
    marked: Marked,
}

struct About {
    model: Rc<Model>,
    mark: bool,
    /// One of them has a frame for its size.
    framed: bool,
    /// What has a row of its own in the tree.
    rows: HashSet<NodeId>,
    at: HashMap<map::Key, usize>,
}

/// The edges between the parts of the window that can be dragged.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Edge {
    /// Beside the tree.
    Tree,
    /// Between the map and the list beside it.
    List,
    /// Between the map and the list below it.
    Map,
}

/// Where an edge comes to stand: `at` of `whole`, with at least `first` before it and `second` behind it, as a part of the whole. Without
/// room for both each gets its share.
fn edge_at(at: f32, whole: f32, first: f32, second: f32) -> f32 {
    let whole = whole.max(1.);
    if first + second >= whole { first / (first + second) } else { at.clamp(first, whole - second) / whole }
}

/// How far a list scrolls in one step while something is drawn to its edge: more the further the pointer is beyond it.
fn edge_step(y: f32, high: f32, row: f32) -> f32 {
    let beyond = if y < row / 2. { y - row / 2. } else { (y - high + row / 2.).max(0.) };
    (beyond / 4.).clamp(-row, row)
}

/// What the menu of a group does with the marks.
#[derive(Clone, Copy)]
enum GroupDo {
    Only,
    NoneBelow,
    All,
    None,
    /// What is marked in it goes to the bin, after the question.
    Delete,
}

struct Nothing;

/// An entry on its way to what is collected; `in_list`: from a list on the right.
struct Carried {
    node: NodeId,
    alone: bool,
    in_list: bool,
}

/// Let go so near to where it was taken, it was a click with an unsteady hand.
const STEADY: f64 = 8.;

/// What the pointer carries.
struct Ghost {
    what: String,
    /// Where in the line, or on the map, it was taken: this is drawn from there on.
    offset: Point<Pixels>,
    look: Option<Look>,
}
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(l) = &self.look else { return div() };
        div().pl(self.offset.x + px(14.)).pt(self.offset.y + px(10.)).child(h_flex().max_w(px(320.)).px(px(10.)).py(px(5.)).gap(px(8.)).rounded(px(6.)).bg(l.card).border_1().border_color(l.border)
            .text_color(l.ink).text_size(px(13. * l.text)).child(Icon::new(I::Trash).size(px(14.)).text_color(l.accent)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.what.clone())))
    }
}
impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The button is held after a box was pressed: the boxes on the way get the same mark. `last`: the line it came to.
#[derive(Clone, Copy)]
struct Sweep {
    on: bool,
    last: usize,
}

/// A folder on the map, and which small files of it alone.
type Place = (NodeId, Option<(Loose, u32)>);

/// A question that is shown: how it looks, which one it is, and how far its rows are scrolled.
struct Shown {
    card: Card,
    of: std::mem::Discriminant<Over>,
    scroll: UniformListScrollHandle,
}

pub struct View {
    /// This window has administrator rights, for reading the file table. It only shows things: what it deleted, opened or saved would be
    /// done with those rights, and maybe for another account.
    admin: bool,
    /// The entry in the menu of folders is there.
    menu: bool,
    home_usage: Option<bool>,
    look: Look,
    /// HyperGlass lies behind the window.
    glass: bool,
    look_time: Option<std::time::SystemTime>,
    lang: Option<String>,
    settings: Settings,
    /// The settings before each change made in this window, for taking it back.
    before: Vec<Settings>,
    drives: Vec<Drive>,
    first: start::State,
    /// The folder scanned, and by the file table?
    root: Option<PathBuf>,
    fast: bool,
    scan: Option<Scan>,
    tree: Option<Arc<Tree>>,
    outcome: Option<Result<Outcome, String>>,
    /// Counts scans, so that what an older one still sends is not taken.
    number: u32,
    started: std::time::Instant,
    model: Rc<Model>,
    /// The map's size the model was worked out for.
    model_area: (f32, f32),
    /// The tiles are on their way to the model's places.
    flow: Option<Rc<Flow>>,
    /// The map as it was drawn last, while its tiles are on their way.
    on_way: RefCell<Option<Rc<Map>>>,
    /// The folder that `model` shows.
    model_view: NodeId,
    asking: bool,
    again: bool,
    /// How often the model was asked for: whether something was chosen while a refresh was on its way.
    asks: u64,
    /// Says that something changed in the folder since the scan.
    watch: Option<Watch>,
    /// Its count when it was last looked at, and the count that the scan shown has in it.
    changes: (u64, u64),
    /// Since when a change waits for its refresh.
    waits: Option<std::time::Instant>,
    refreshing: bool,
    refreshed: std::time::Instant,
    age: Age,
    /// Something changed, and it is for the user to scan again.
    stale: bool,
    view: NodeId,
    history: Vec<Place>,
    open: HashSet<NodeId>,
    open_files: HashSet<NodeId>,
    /// The scans of this folder that were made before the one shown, the newest first.
    earlier: Vec<Kept>,
    /// The one it is compared with, and which one was asked for by hand.
    compare: Option<Arc<Compare>>,
    chosen_earlier: Option<u64>,
    /// It is being read: that one.
    reading: Option<u64>,
    /// The tree is in the order of what changed: the largest growth first (`true`).
    by_change: Option<bool>,
    changes_list: UniformListScrollHandle,
    /// All remembered scans: how many, and how much they take.
    kept: (u64, u64),
    /// The numbered files found in this scan so far.
    numbered: Arc<std::sync::Mutex<Numbered>>,
    selected: Option<NodeId>,
    /// It was chosen in the list on the right: with the preview open the arrows go through that list, not the tree.
    in_list: bool,
    /// It was the line of a whole group there.
    on_head: bool,
    /// How high the place under the tabs is, about, and how high that of the lines alone in a list of "Clean up", as they were last drawn.
    tidy_high: f32,
    lines_high: f32,
    /// How high "Older versions" and "Duplicates" are, each with all that stands over and under its lines, and what of that is not lines.
    column_high: f32,
    around_lines: [f32; 2],
    /// How high the rows of tabs are, and how high over each of those two when the map is there: without it one row less is.
    tabs_high: f32,
    tabs_over: [f32; 2],
    /// While files go to the bin the map keeps its places for a while: when it was laid out last, whether something has gone from it since,
    /// and whether nothing but that was the reason to work out the window anew.
    map_since: std::time::Instant,
    map_waits: bool,
    only_gone: bool,
    /// What Space showed because the pointer was on it. It is not chosen; whatever is chosen after it takes its place in the preview.
    looked_at: Option<(NodeId, bool)>,
    /// Whether the keys were used last, or the pointer: after an arrow Space means what is chosen, and nothing under the pointer is lit.
    hand: Hand,
    /// Space was the last key: what is under the pointer stays so meanwhile.
    by_space: bool,
    preview: Preview,
    /// The preview is on its way from the network.
    fetching: Option<Arc<Fetch>>,
    /// Where the copy lies that was fetched for it, if there is one.
    fetched: Option<PathBuf>,
    /// What was collected for the bin.
    basket: Basket,
    /// The same while "Scan again" runs.
    basket_before: Option<basket::Noted>,
    /// Where the entry was taken that the pointer carries.
    carrying: Option<Point<Pixels>>,
    /// When the Space was pressed that opened the preview, while it is held.
    space_hold: Option<std::time::Instant>,
    /// The chosen file is meant itself, not the numbered ones it stands for; the same for the one under the pointer.
    alone: bool,
    hover: Option<NodeId>,
    hover_alone: bool,
    /// The one under the pointer is on the map, and not a line of the tree; and it is the tile of the small things in that folder.
    hover_map: bool,
    hover_rest: bool,
    /// The folder whose files' common row in the tree the pointer is on, and the one whose row was clicked last (as long as nothing else is
    /// selected).
    over_files: Option<NodeId>,
    chosen_files: Option<NodeId>,
    pointer: Point<Pixels>,
    /// A row to bring into sight once it is there.
    seek: Option<NodeId>,
    tab: Tab,
    /// Where the filter is written, what stands there, and whether it is being written.
    field: Entity<InputState>,
    wanted: String,
    typing: bool,
    /// The same of the field over the lists of "Clean up", and how often they were looked through.
    seek_field: Entity<InputState>,
    sought: String,
    seeking: bool,
    seek_asked: u64,
    /// Where no button marks anything, and what the user named as synced with a cloud.
    folders: Folders,
    /// What of the scan is in a cloud too, and of the question that is open which rows are ([`View::cloud_rows`]).
    synced: Rc<Here>,
    cloud_asked: RefCell<Option<(Over, Rc<Clouded>)>>,
    /// The word in the empty field.
    named: &'static str,
    /// What it asks for; `None` when that is nothing.
    filter: Option<Arc<Filter>>,
    /// Its words that nobody can make sense of.
    odd: Vec<String>,
    /// The window's width, and where the field is in it.
    wide: f32,
    field_at: Bounds<Pixels>,
    area: Bounds<Pixels>,
    /// Pixels of the screen for each one here: 1.25 at 125%.
    scale: f32,
    over: Option<Over>,
    /// The question in it as it was last drawn, and one that was answered and still fades.
    shown: Option<Shown>,
    leaving: Option<(Shown, std::time::Instant)>,
    /// Which question, message or list lay over the window at the last frame. What follows is about its rows, and goes with it.
    asked: Option<std::mem::Discriminant<Over>>,
    /// The row under the pointer.
    ask_row: Option<usize>,
    /// The menu of a row, and where.
    ask_menu: Option<(usize, Point<Pixels>)>,
    /// Why a row could not be looked at. (A message of its own would take the question's place.)
    ask_note: Option<String>,
    /// The open preview shows one of its rows.
    peek: bool,
    picking: Option<Kind>,
    /// The settings as they were when the slider was taken that is held now: written, and one step to take back, when it is let go.
    sliding: Option<Settings>,
    /// The press that holds the slider was a double click, which put the default back: the hand often moves a little with it, and that
    /// small drag would move the thumb again.
    put_back: bool,
    /// How many changes could be taken back when a slider was last pressed once.
    before_press: usize,
    /// The sliders have the keyboard one by one.
    slider_focus: [FocusHandle; 3],
    /// The list of languages is open in the settings.
    naming: bool,
    /// What was said yes to and is not in the bin yet: the first one goes when `runs`, the others wait. Each has a number.
    jobs: Vec<Arc<Job>>,
    runs: bool,
    job_id: u64,
    /// What came of those before, until somebody has seen it.
    done: Vec<Done>,
    /// Scans that are not shown and that somebody may want to go back to.
    away: Vec<moving::Away>,
    /// For a list chosen in another scan: its entries in the one shown, by their numbers there.
    found_here: HashMap<u64, HashMap<NodeId, NodeId>>,
    /// What of the scan shown is on its way.
    lock: Rc<Lock>,
    /// Lists that ended while the scan shown was made.
    late: Vec<Arc<Job>>,
    /// Where the user was before a look at a list elsewhere.
    visit: Option<PathBuf>,
    /// What the field of the filter has to say from the next picture on.
    refill: Option<String>,
    /// What the bins hold: of each drive that has something, and of all.
    bins: Vec<(PathBuf, recycle::Held)>,
    all_bins: recycle::Held,
    emptying: bool,
    /// What can be put back from the bin.
    returns: back::Returns,
    newer: newer::Newer,
    /// How long the last answer about the scan took.
    answer_took: Duration,
    /// What changed first since the scan.
    stale_by: Option<PathBuf>,
    /// The version before this one, until somebody has looked at what is new.
    updated: bool,
    news_at: ScrollHandle,
    copies: Copies,
    older: Older,
    /// How often older versions were searched for: only the last answer counts.
    older_asked: u64,
    /// What was chosen there when "Scan again" was pressed, and where the list stood.
    older_before: Option<(Arc<OnceLock<older::Noted>>, Point<Pixels>)>,
    /// The same for the copies found.
    copies_before: Option<Arc<OnceLock<copies::Noted>>>,
    /// What of it the new scan still has.
    older_back: Option<older::Back>,
    /// The boxes the pointer is drawn over get this mark, and the one it began at.
    sweep: Option<Sweep>,
    anchor: Option<(usize, bool)>,
    rows: UniformListScrollHandle,
    options_at: ScrollHandle,
    list: UniformListScrollHandle,
    copies_list: UniformListScrollHandle,
    /// Where the copies are on the map now; made when it is asked for.
    spots: RefCell<Option<Rc<Spots>>>,
    /// The map shows only the small files of the folder: which, and how many they were.
    loose: Option<(Loose, u32)>,
    /// The last click opened them: a second one right after it means nothing on what lies there now.
    opened: bool,
    /// The map as it was drawn last, and the screen's scale then.
    still: RefCell<Option<(f32, Entity<paint::Still>)>>,
    about: RefCell<Option<Rc<About>>>,
    aged: RefCell<Option<Rc<Aged>>>,
    shaded: RefCell<Option<crate::shade::Kept>>,
    /// Only what is of this age or older has its colour: a click in the legend.
    age_from: usize,
    /// What was read of ages last, and the colours that the map had before those of the age.
    ages: Arc<crate::shade::Memory>,
    painted: std::cell::Cell<Paint>,
    /// The line the pointer is on, and its group.
    over_group: Option<(usize, usize)>,
    older_list: UniformListScrollHandle,
    focus: FocusHandle,
    keys: Keys,
}

impl View {
    pub fn new(a: Args, settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> View {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |v: &mut View, window, cx| v.keys_lost(window, cx)).detach();
        let look = first_look(&a, cx);
        let glass = lay_material(&look, window);
        let field = cx.new(|cx| {
            let mut f = InputState::new(window, cx);
            f.set_context_menu_enabled(false);
            f
        });
        cx.subscribe_in(&field, window, |v, field, e: &InputEvent, _, cx| {
            match e {
                InputEvent::Change => {
                    let text = field.read(cx).value().to_string();
                    // (written by hand: the list would only lie over what it finds)
                    if text != v.wanted && matches!(v.over, Some(Over::Filters)) {
                        v.over = None;
                    }
                    v.filter_by(text, cx);
                }
                InputEvent::Focus => {
                    v.typing = true;
                    if v.over.is_none() {
                        v.over = Some(Over::Filters);
                    }
                }
                InputEvent::Blur => v.typing = false,
                InputEvent::PressEnter { .. } => {}
            }
            cx.notify();
        }).detach();
        let (preview, mut told) = Preview::new(hwnd(window));
        let mut v = View {
            admin: win::is_admin(),
            menu: false,
            home_usage: None,
            look,
            glass,
            look_time: look::file().and_then(|f| look::changed(&f)),
            lang: a.lang.clone().filter(|c| c != "system"),
            settings,
            before: Vec::new(),
            drives: Vec::new(),
            first: Default::default(),
            root: None,
            fast: a.fast,
            scan: None,
            tree: None,
            outcome: None,
            number: 0,
            started: std::time::Instant::now(),
            model: Rc::default(),
            model_area: (0., 0.),
            flow: None,
            on_way: RefCell::default(),
            model_view: 0,
            asking: false,
            again: false,
            asks: 0,
            watch: None,
            changes: (0, 0),
            waits: None,
            refreshing: false,
            refreshed: std::time::Instant::now(),
            age: Age::default(),
            stale: false,
            view: 0,
            history: Vec::new(),
            open: HashSet::new(),
            open_files: HashSet::new(),
            earlier: Vec::new(),
            compare: None,
            chosen_earlier: None,
            reading: None,
            by_change: None,
            changes_list: UniformListScrollHandle::new(),
            kept: (0, 0),
            numbered: Arc::default(),
            alone: false,
            hover_alone: false,
            hover_map: false,
            hover_rest: false,
            over_files: None,
            chosen_files: None,
            selected: None,
            in_list: false,
            on_head: false,
            tidy_high: 0.,
            lines_high: f32::MAX,
            column_high: 0.,
            around_lines: AROUND_LINES,
            tabs_high: 0.,
            tabs_over: [TABS_HIGH; 2],
            map_since: std::time::Instant::now(),
            map_waits: false,
            only_gone: false,
            looked_at: None,
            hand: Hand::default(),
            by_space: false,
            preview,
            fetching: None,
            fetched: None,
            basket: Basket::default(),
            basket_before: None,
            carrying: None,
            space_hold: None,
            hover: None,
            pointer: Point::default(),
            seek: None,
            tab: Tab::Map,
            field,
            wanted: String::new(),
            seek_field: View::new_seek_field(window, cx),
            sought: String::new(),
            seeking: false,
            seek_asked: 0,
            folders: Folders::default(),
            synced: Rc::default(),
            cloud_asked: RefCell::default(),
            typing: false,
            named: "",
            filter: None,
            odd: Vec::new(),
            wide: 1320.,
            field_at: Bounds::default(),
            area: Bounds::default(),
            scale: window.scale_factor(),
            over: None,
            shown: None,
            leaving: None,
            asked: None,
            ask_row: None,
            ask_menu: None,
            ask_note: None,
            peek: false,
            picking: None,
            sliding: None,
            put_back: false,
            before_press: usize::MAX,
            slider_focus: std::array::from_fn(|_| cx.focus_handle()),
            naming: false,
            jobs: Vec::new(),
            runs: false,
            job_id: 0,
            done: Vec::new(),
            away: Vec::new(),
            found_here: HashMap::new(),
            lock: Rc::default(),
            late: Vec::new(),
            visit: None,
            refill: None,
            bins: Vec::new(),
            all_bins: Default::default(),
            emptying: false,
            returns: Default::default(),
            newer: Default::default(),
            answer_took: Duration::ZERO,
            stale_by: None,
            updated: false,
            news_at: ScrollHandle::new(),
            copies: Copies::default(),
            older: Older::default(),
            older_asked: 0,
            older_before: None,
            copies_before: None,
            older_back: None,
            sweep: None,
            anchor: None,
            rows: UniformListScrollHandle::new(),
            options_at: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            copies_list: UniformListScrollHandle::new(),
            spots: RefCell::default(),
            loose: None,
            opened: false,
            still: RefCell::default(),
            about: RefCell::default(),
            aged: RefCell::default(),
            shaded: RefCell::default(),
            age_from: 0,
            ages: Arc::default(),
            painted: std::cell::Cell::new(Settings::default().paint),
            over_group: None,
            older_list: UniformListScrollHandle::new(),
            focus,
            keys: Keys::new(),
        };
        cx.observe_window_activation(window, |v, window, cx| if window.is_window_active() {
            v.preview.raise();
            // (it can have been emptied in Windows meanwhile)
            v.read_bins(cx);
            v.look_at_lots_again(cx);
        }).detach();
        v.read_drives(cx);
        v.read_menu(cx);
        v.read_folders(cx);
        v.begin_newer(a.folder.is_none() && !a.settings, cx);
        let by = a.updated;
        // (it can show itself, so the version before it is not needed any more)
        window.on_next_frame(move |_, cx| {
            let timer = cx.background_executor().timer(Duration::from_secs(3));
            cx.background_spawn(async move {
                by.into_iter().for_each(crate::swap::shown);
                timer.await;
                crate::swap::tidy();
            }).detach();
        });
        if let Some(f) = a.folder {
            v.start(f, cx);
        }
        if a.settings {
            v.over = Some(Over::Settings);
            v.read_kept(cx);
        }
        if v.settings.version != env!("CARGO_PKG_VERSION") {
            // (before this was written down: whoever was asked about the menu has used it before)
            v.updated = !v.admin && (v.settings.menu_asked || !v.settings.version.is_empty());
            v.settings.version = env!("CARGO_PKG_VERSION").into();
            v.save(cx);
        }
        window.on_window_should_close(cx, {
            let me = cx.weak_entity();
            move |window, cx| me.update(cx, |v, cx| {
                if v.asks_before_close() {
                    v.over = Some(Over::Closing);
                    cx.notify();
                    return false;
                }
                v.before_close(false, window);
                true
            }).unwrap_or(true)
        });
        // (once it is open: the message comes back into the window)
        if std::env::var_os("RUSTYTREE_DPI").is_some() {
            let h = hwnd(window);
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                win::trial_scale(h);
            }).detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Some(t) = futures::StreamExt::next(&mut told).await {
                if this.update_in(cx, |v, window, cx| v.preview_told(t, window, cx)).is_err() {
                    return;
                }
            }
        }).detach();
        // without rustyfiles' look the window is as light or dark as Windows, also when that changes; Windows tells it
        if !matches!(a.theme.as_deref(), Some("light" | "dark" | "black")) {
            cx.observe_window_appearance(window, |v, window, cx| {
                let dark = rf_ui::theme::dark(window.appearance());
                if v.look_time.is_none() && v.look.dark != dark {
                    let l = Look { language: v.look.language.clone(), ..Look::plain(dark) };
                    v.wear(l, window, cx);
                }
            }).detach();
        }
        // rustyfiles writes its look anew when it changes: looked at now and then, off this thread
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = this.update_in(cx, |v, window, cx| {
                    v.look_for_changes(cx);
                    if v.glass && matches!(rf_glass::state(hwnd(window)), rf_glass::GlassState::Failed(_)) {
                        // (no graphics card for it, or it was lost)
                        v.glass = false;
                        rf_glass::detach(hwnd(window));
                        window.set_background_appearance(v.look.material);
                    }
                    v.look_time
                });
                let Ok(old) = now else { return };
                let read = cx.background_spawn(async move {
                    let f = look::file()?;
                    let t = look::changed(&f)?;
                    (Some(t) != old).then(|| std::fs::read_to_string(&f).ok().and_then(|s| Look::parse(&s)).map(|l| (t, l))).flatten()
                }).await;
                let Some((time, mut l)) = read else { continue };
                let done = this.update_in(cx, |v, window, cx| {
                    if let Some(code) = &v.lang {
                        l.language = code.clone();
                    }
                    v.look_time = Some(time);
                    v.wear(l, window, cx);
                });
                if done.is_err() {
                    return;
                }
            }
        }).detach();
        v
    }

    /// The window closes now. `finish`: with all that waits for the bin still to go.
    fn before_close(&mut self, finish: bool, window: &mut Window) {
        rf_glass::detach(hwnd(window));
        self.scan.iter().for_each(|s| s.cancel());
        self.end_jobs(finish);
        if self.admin || crate::page::embedded() {
            return;
        }
        let b = window.window_bounds().get_bounds();
        self.settings.window = Some([b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from));
        // (beside the window's thread: the settings may lie on a busy hard disk)
        let (s, busy) = (self.settings.chosen_now(), recycle::Busy::new());
        std::thread::spawn(move || {
            s.save();
            drop(busy);
        });
    }

    /// Another look, while the window is open.
    fn wear(&mut self, l: Look, window: &mut Window, cx: &mut Context<Self>) {
        set_language(&self.settings, &l);
        set_theme(&l, cx);
        self.glass = lay_material(&l, window);
        self.look = l;
        window.refresh();
    }

    fn read_menu(&self, cx: &mut Context<Self>) {
        let label = say("Scan with RustyTree");
        cx.spawn(async move |this, cx| {
            let on = cx.background_spawn(async move {
                // (the first question about a path asks Windows for its folders: done here, before a menu needs it)
                let _ = recycle::kept(Path::new("C:\\"));
                (win::menu_is_on(label), crate::page::state())
            }).await;
            let _ = this.update(cx, |v, cx| {
                let (on, home_usage) = on;
                v.home_usage = home_usage;
                v.menu = on;
                // (there already: nothing to ask. Something else is open: at the next start)
                if !v.admin && !v.settings.menu_asked && !crate::page::embedded() {
                    if on {
                        v.menu_answered(cx);
                    } else if v.over.is_none() {
                        v.over = Some(Over::First);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn change_menu(&mut self, cx: &mut Context<Self>) {
        let on = !self.menu;
        self.menu_answered(cx);
        self.do_menu(cx, move |label| win::set_menu(on, label));
    }

    fn menu_answered(&mut self, cx: &mut Context<Self>) {
        if !self.settings.menu_asked {
            self.settings.menu_asked = true;
            self.save(cx);
        }
    }

    /// Closes what lies over the window. The first question closed without an answer is "not now": it does not come again.
    fn close_over(&mut self, cx: &mut Context<Self>) {
        match self.over.take() {
            Some(Over::First) => self.menu_answered(cx),
            Some(Over::Taken(t)) => self.answer_taken(&t, false, cx),
            _ => {}
        }
        cx.notify();
    }

    fn do_menu(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&'static str) -> std::io::Result<()> + Send + 'static) {
        let label = say("Scan with RustyTree");
        cx.spawn(async move |this, cx| {
            let (r, now) = cx.background_spawn(async move { (what(label), win::menu_is_on(label)) }).await;
            let _ = this.update(cx, |v, cx| {
                v.menu = now;
                if let Err(e) = r {
                    v.over = Some(Over::Problem(Said::new(Tone::Error, say("Error"), e.to_string())));
                }
                cx.notify();
            });
        }).detach();
    }

    /// The drive the scanned folder is on.
    fn own_drive(&self) -> Option<PathBuf> {
        self.root.as_deref().and_then(Path::components_drive).filter(|d| d.len() == 2).map(|d| format!("{d}\\").into())
    }

    fn read_bins(&self, cx: &mut Context<Self>) {
        let own = self.own_drive();
        cx.spawn(async move |this, cx| {
            let (bins, all) = cx.background_spawn(async move {
                let mut roots: Vec<PathBuf> = win::own_drives().into_iter().map(|d| d.root).collect();
                roots.extend(own.filter(|o| !roots.contains(o)));
                let bins: Vec<_> = roots.into_iter().filter_map(|r| recycle::held(Some(&r)).filter(|h| h.items > 0).map(|h| (r, h))).collect();
                (bins, recycle::held(None).unwrap_or_default())
            }).await;
            let _ = this.update(cx, |v, cx| if (&v.bins, v.all_bins) != (&bins, all) {
                (v.bins, v.all_bins) = (bins, all);
                cx.notify();
            });
        }).detach();
    }

    fn held_on(&self, root: &Path) -> recycle::Held {
        self.bins.iter().find(|b| b.0 == root).map(|b| b.1).unwrap_or_default()
    }

    fn open_bin(&mut self, cx: &mut Context<Self>) {
        self.over = if matches!(self.over, Some(Over::Bin)) { None } else { Some(Over::Bin) };
        self.read_bins(cx);
        self.look_at_lots(cx);
        cx.notify();
    }

    /// Whether the bin can be emptied now: not while something is on its way into it or out of it.
    fn may_empty(&self) -> bool {
        recycle::DELETING && !self.admin && !self.is_moving() && !self.emptying && !self.is_putting_back()
    }

    fn empty_bin(&mut self, root: Option<PathBuf>, asked: recycle::Held, cx: &mut Context<Self>) {
        if !self.may_empty() {
            return;
        }
        (self.over, self.emptying) = (None, true);
        let busy = recycle::Busy::new();
        cx.spawn(async move |this, cx| {
            let (root, r) = cx.background_spawn(async move {
                let _busy = busy;
                let r = recycle::empty(root.as_deref(), asked);
                (root, r)
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.emptying = false;
                match r {
                    Ok(()) => {}
                    Err(recycle::Full::Other(now)) => v.over = Some(Over::EmptyBin(root, now, true)),
                    Err(recycle::Full::Admin) => v.over = Some(Over::Problem(No::Admin.said(None, ""))),
                    Err(recycle::Full::Failed(code)) => v.over = Some(Over::Problem(Said::new(Tone::Error, say("Recycle Bin"), recycle::reason(code)))),
                }
                // (with the free space, which is what it was emptied for)
                v.read_drives(cx);
                v.read_bins(cx);
                v.look_at_lots(cx);
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    // ---- scanning

    /// Scans it, whatever is known of it. (A folder that somebody chooses: [`scan_folder`](Self::scan_folder).)
    fn start(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(&folder) {
            self.put_away();
        }
        // (for a single folder the walk is the quicker one)
        let method = if (self.fast || self.admin) && folder.parent().is_none() { Method::Auto } else { Method::Walk };
        let scan = Scan::start(&folder, Options { method, ..Default::default() });
        // (the duplicates that only came up for want of older versions do not stay for another folder)
        if self.tab == Tab::Copies && self.root.as_ref() != Some(&folder) {
            self.tab = tidy_tab(Tab::Map, self.settings.copies_last, false);
        }
        if self.root.as_ref() != Some(&folder) {
            (self.chosen_earlier, self.by_change) = (None, None);
            if self.tab == Tab::Changes {
                self.tab = Tab::Map;
            }
        }
        (self.compare, self.reading) = (None, None);
        self.earlier.clear();
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.settings.remember(&folder);
        self.save(cx);
        self.tree = Some(scan.tree.clone());
        // (the old scan stops as it is dropped)
        self.scan = Some(scan);
        self.root = Some(folder);
        (self.outcome, self.started) = (None, std::time::Instant::now());
        (self.view, self.selected, self.hover, self.seek, self.over) = (0, None, None, None, None);
        (self.over_files, self.chosen_files) = (None, None);
        self.history.clear();
        (self.basket, self.basket_before) = (Basket::default(), None);
        self.loose = None;
        self.open = HashSet::from([0]);
        self.open_files.clear();
        self.numbered = Arc::default();
        (self.model, self.flow) = (Rc::default(), None);
        // (a search in the old scan stops; copies on their way to the bin go on, as their question said)
        self.copies.reset();
        (self.older, self.anchor) = (Older::default(), None);
        self.synced = Rc::default();
        self.found_here.clear();
        self.late.clear();
        self.relock();
        (self.older_before, self.older_back, self.copies_before) = (None, None, None);
        self.number += 1;
        self.age.place();
        let number = self.number;
        // (from the start on: what changes while the scan runs may have been read already)
        (self.watch, self.changes, self.waits, self.stale, self.refreshing) = (None, (0, 0), None, false, false);
        self.stale_by = None;
        let watched = self.root.clone();
        cx.spawn(async move |this, cx| {
            let w = cx.background_spawn(async move { watched.filter(|r| !win::is_on_a_stick(r)).and_then(|r| Watch::start(&r)) }).await;
            let _ = this.update(cx, |v, _| if v.number == number {
                v.watch = w;
                // (what goes meanwhile is no change from outside)
                v.jobs.iter().take(usize::from(v.runs)).flat_map(|j| &j.items).for_each(|i| v.watch.iter().for_each(|w| w.is_own(&i.path)));
            });
        }).detach();
        self.ask(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let ended = this.update(cx, |v, cx| {
                    if v.number != number {
                        return Some(None);
                    }
                    v.ask(cx);
                    cx.notify();
                    let done = v.scan.as_ref().is_none_or(|s| s.is_done());
                    done.then(|| v.scan.take())
                });
                match ended {
                    Ok(None) => {}
                    Ok(Some(Some(scan))) => {
                        let r = cx.background_spawn(async move { scan.wait() }).await;
                        let _ = this.update(cx, |v, cx| {
                            if v.number == number {
                                v.outcome = Some(r.map(|r| r.1).map_err(|e| e.to_string()));
                                v.look_back(when, cx);
                                v.find_older(cx);
                                v.copies_come_back(cx);
                                if let (Some(noted), Some(t)) = (v.basket_before.take(), &v.tree) {
                                    v.basket = noted.find(t);
                                }
                                v.relock();
                                let late = std::mem::take(&mut v.late);
                                v.look_for_moving(late, cx);
                                v.ask(cx);
                                cx.notify();
                            }
                        });
                        return;
                    }
                    _ => return,
                }
            }
        }).detach();
        cx.notify();
    }

    fn scan_again(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.root.clone() else { return };
        // (pressed again before the list was back: what was chosen before the first time)
        let before = self.older_before.take().or_else(|| {
            let tree = self.tree.clone().filter(|_| self.older.done)?;
            let (chosen, noted) = (self.older.chosen_now(), Arc::new(OnceLock::new()));
            let write = noted.clone();
            cx.background_spawn(async move { _ = write.set(chosen.write_down(&tree)) }).detach();
            Some((noted, self.older_list.0.borrow().base_handle.offset()))
        });
        let copies = self.copies_before.take().or_else(|| {
            let (tree, found) = (self.tree.clone()?, self.copies.found_now()?);
            let noted = Arc::new(OnceLock::new());
            let write = noted.clone();
            cx.background_spawn(async move { _ = write.set(found.write_down(&tree)) }).detach();
            Some(noted)
        });
        let basket = self.basket_before.take().or_else(|| self.tree.as_ref().filter(|_| !self.basket.is_empty()).map(|t| self.basket.write_down(t)));
        self.start(r, cx);
        (self.older_before, self.copies_before, self.basket_before) = (before, copies, basket);
    }

    /// After "Scan again" the copies found before it are listed again with their marks, as far as the files are still the same. Nothing is
    /// read for it: what is new since is found by another search.
    fn copies_come_back(&mut self, cx: &mut Context<Self>) {
        let (Some(noted), Some(tree)) = (self.copies_before.clone(), self.tree.clone()) else { return };
        let number = self.number;
        cx.spawn(async move |this, cx| {
            let t = tree.clone();
            let back = cx.background_spawn(async move { noted.wait().find(&t) }).await;
            let _ = this.update(cx, |v, cx| {
                if v.number != number {
                    return;
                }
                v.copies_before = None;
                if let Some(back) = back.filter(|_| matches!(v.copies.state, copies::State::Before)) {
                    v.copies.take_back(back);
                    v.copies.drop_gone(&tree);
                    v.sift_copies();
                    cx.notify();
                }
            });
        }).detach();
    }

    // ---- earlier scans

    /// After a scan: which earlier ones of the folder there are, and this one is remembered for the next time. (Not one that was made
    /// again by itself because something changed: that would soon push out all that is worth comparing with.)
    fn look_back(&mut self, when: u64, cx: &mut Context<Self>) {
        let whole = matches!(&self.outcome, Some(Ok(o)) if !o.cancelled);
        let Some(tree) = self.tree.clone().filter(|t| whole && !self.admin && !t.is_full()) else { return self.leave_changes(cx) };
        let (number, keep) = (self.number, self.settings.remember && !tree.is_empty());
        cx.spawn(async move |this, cx| {
            let t = tree.clone();
            let list = cx.background_spawn(async move { kept::folder().map(|d| kept::earlier(&d, &Head::of(&t, when))).unwrap_or_default() }).await;
            let _ = this.update(cx, |v, cx| if v.number == number {
                v.earlier = list;
                if v.earlier.is_empty() {
                    v.leave_changes(cx);
                } else if v.tab == Tab::Changes {
                    v.compare_with(None, cx);
                }
                cx.notify();
            });
            if keep {
                // (that it could not be kept is nothing to interrupt anybody for)
                cx.background_spawn(async move { kept::folder().map(|d| kept::keep(&d, &tree, when)) }).await;
                let _ = this.update(cx, |v, cx| v.read_kept(cx));
            }
        }).detach();
    }

    fn read_kept(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let held = cx.background_spawn(async { kept::folder().map(|d| kept::held(&d)).unwrap_or_default() }).await;
            let _ = this.update(cx, |v, cx| if v.kept != held {
                v.kept = held;
                cx.notify();
            });
        }).detach();
    }

    /// Reads an earlier scan and holds this one against it: the one made then, else the one chosen before, else the last.
    fn compare_with(&mut self, when: Option<u64>, cx: &mut Context<Self>) {
        self.chosen_earlier = when.or(self.chosen_earlier);
        let k = self.earlier.iter().find(|k| Some(k.head.when) == self.chosen_earlier).or(self.earlier.first()).cloned();
        let (Some(k), Some(tree)) = (k, self.tree.clone()) else { return };
        let (number, when) = (self.number, k.head.when);
        self.reading = Some(when);
        self.changes_list.scroll_to_item(0, ScrollStrategy::Top);
        cx.spawn(async move |this, cx| {
            let file = k.clone();
            let r = cx.background_spawn(async move { Compare::read(&file, &tree) }).await;
            let _ = this.update(cx, |v, cx| {
                // (another folder, or another one was chosen meanwhile)
                if v.number != number || v.reading != Some(when) {
                    return;
                }
                v.reading = None;
                match r {
                    // (the scan was made anew meanwhile)
                    Ok(c) if !v.tree.as_ref().is_some_and(|t| c.is_of(t)) => v.compare_with(None, cx),
                    Ok(c) => {
                        v.compare = Some(Arc::new(c));
                        v.ask(cx);
                    }
                    Err(_) => {
                        v.earlier.retain(|e| e.head.when != when);
                        v.over = Some(Over::Problem(Said::new(Tone::Error, say("Earlier scans"), say("This saved scan cannot be read."))));
                        // (with nothing held against it there is nothing to show in the tab; a click on it takes the next one)
                        if v.earlier.is_empty() || v.compare.is_none() {
                            v.leave_changes(cx);
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    /// The window shows one scan again.
    fn leave_changes(&mut self, cx: &mut Context<Self>) {
        (self.compare, self.reading, self.chosen_earlier, self.by_change) = (None, None, None, None);
        if self.tab == Tab::Changes {
            self.tab = Tab::Map;
        }
        self.ask(cx);
        cx.notify();
    }

    fn forget_scans(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        self.earlier.clear();
        self.leave_changes(cx);
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async { kept::folder().map_or(Ok(()), |d| kept::forget(&d)).and(crate::putback::folder().map_or(Ok(()), |d| crate::putback::forget(&d))) }).await;
            let _ = this.update(cx, |v, cx| {
                if let Err(e) = r {
                    v.over = Some(Over::Problem(Said::new(Tone::Error, say("Error"), e.to_string())));
                }
                v.read_kept(cx);
                v.look_at_lots(cx);
                cx.notify();
            });
        }).detach();
    }

    /// How much more the scanned folder has than at the last scan, and when that was. Known without reading that scan: from what it says
    /// about itself. (Not where the two could not read the same folders: that would be no growth.)
    fn since_last(&self) -> Option<(i64, u64)> {
        let (k, t) = (self.earlier.first()?, self.model.root);
        if self.filter.is_some() || self.scan.is_some() || k.head.unread != t.unread {
            return None;
        }
        let (now, was) = match self.settings.by {
            By::Size => (t.size, k.head.size),
            By::OnDisk => (t.alloc, k.head.alloc),
            By::Files => (t.files as u64, k.head.files as u64),
        };
        Some((now as i64 - was as i64, k.head.when))
    }

    /// The colour of growth, and that of what became less.
    fn change_ink(&self, v: i64) -> Hsla {
        match v {
            0 => self.look.ink3,
            1.. => gpui::rgb(if self.look.dark { 0xFF8A75 } else { 0xB3261E }).into(),
            _ => gpui::rgb(if self.look.dark { 0x7FD49B } else { 0x1B7A43 }).into(),
        }
    }

    fn changes_tab(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let dot = |more: Option<bool>, s: &'static str| h_flex().gap(px(6.)).child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(paint::change_color(l, more))).child(s);
        let legend = h_flex().flex_shrink_0().flex_wrap().min_h(self.px(34.)).py(px(6.)).px(px(12.)).gap_x(px(16.)).gap_y(px(2.)).whitespace_nowrap().text_color(l.ink2)
            .child(dot(Some(true), say("New or larger"))).child(dot(Some(false), say("Smaller"))).child(dot(None, say("Unchanged")));
        let list = self.changes_of(cx);
        self.beside_map(legend, list, window, cx)
    }

    /// The list of what changed: how much in all and since when, and then the largest changes first.
    fn changes_of(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let files = self.settings.by == By::Files;
        let since = self.reading.or(self.compare.as_ref().map(|c| c.head.when));
        let which = h_flex().gap(px(6.))
            .child(self.button("earlier", None, since.map(text::moment).unwrap_or_default(), true).when(!matches!(self.over, Some(Over::Earlier(_))), |b| b.tooltip(Self::tip(say("Earlier scans")))).min_w_0().border_1().border_color(l.border).child(Icon::new(I::ChevronDown).size(px(13.)).text_color(l.ink3))
                .on_click(cx.listener(|v, e: &ClickEvent, _, cx| {
                    v.over = Some(Over::Earlier(e.position()));
                    cx.notify();
                })))
            .child(div().flex_1()).child(self.button("changes-close", Some(I::X), "", true).tooltip(Self::tip(say("Close"))).on_click(cx.listener(|v, _, _, cx| v.leave_changes(cx))));
        let head = v_flex().flex_shrink_0().px(px(14.)).pt(px(6.)).pb(px(8.)).gap(px(6.)).border_b_1().border_color(l.divider);
        let whole = v_flex().flex_1().min_h_0();
        let Some(m) = self.model.changed.as_ref().filter(|_| self.reading.is_none()) else {
            return whole.child(head.child(which)).child(v_flex().flex_1().min_h_0().items_center().justify_center().text_color(l.ink3).child("…"));
        };
        // (the number has a colour of its own, and where it stands in the sentence depends on the language)
        let words = say("{size} since {date}").replace("{date}", &text::day_or_time(m.since));
        let (before, after) = words.split_once("{size}").unwrap_or(("", &words));
        let part = |s: &str| div().child(s.trim().to_string());
        let title = h_flex().flex_wrap().gap_x(px(5.)).text_size(self.px(15.)).font_weight(FontWeight::SEMIBOLD).when(!before.trim().is_empty(), |d| d.child(part(before)))
            .child(div().text_color(self.change_ink(m.diff)).child(text::change(m.diff, files))).when(!after.trim().is_empty(), |d| d.child(part(after)));
        let note = |s: String| div().text_color(l.ink3).text_size(self.px(12.)).child(s);
        let moved = m.lines.iter().any(|c| c.what.how == How::Gone) && m.lines.iter().any(|c| c.what.how == How::New);
        let head = head.child(title).when(!self.is_low(), |d| d.child(which)
            .when(moved, |d| d.child(note(say("A renamed or moved folder is listed twice: as gone and as new.").into()))))
            .when(m.unread > 0, |d| d.child(note(say("Left out, because only one of the two scans could read them: {n}").replace("{n}", &text::count(m.unread as u64)))));
        if m.lines.is_empty() {
            return whole.child(head).child(v_flex().flex_1().min_h_0().items_center().justify_center().px(px(24.)).text_color(l.ink3).child(say("Nothing here became larger or smaller.")));
        }
        let list = uniform_list("changes", m.lines.len(), cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
            let lit = v.lit_lines();
            range.filter_map(|i| v.change_line(i, &lit, cx)).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.changes_list);
        let more = m.all > m.lines.len();
        whole.child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("changes-bar", &self.changes_list, ScrollbarMode::Scrolling)).children(self.area_frame(Area::List)))
            // (a list that was cut is not called whole)
            .when(more, |d| d.child(div().flex_shrink_0().px(px(14.)).py(px(6.)).border_t_1().border_color(l.divider).text_color(l.ink3).text_size(self.px(12.))
                .child(text::part_of(&text::count(m.lines.len() as u64), &text::count(m.all as u64)))))
    }

    fn change_line(&self, i: usize, lit: &[NodeId], cx: &Context<Self>) -> Option<Stateful<Div>> {
        let (l, m, tree) = (&self.look, self.model.clone(), self.tree.as_ref()?);
        let c = m.changed.as_ref()?.lines.get(i)?;
        let files = self.settings.by == By::Files;
        let gone = c.what.how == How::Gone;
        let (n, around, d) = (c.what.node, c.around, c.what.diff());
        let amount = |v: u64| if files { text::files(v) } else { text::size(v) };
        let how = match c.what.how {
            How::New => say("New").to_string(),
            How::Gone => say("Gone").to_string(),
            How::Grown | How::Shrunk => say("Before: {size}").replace("{size}", &amount(c.what.before)),
        };
        let clean = |s: &str| s.replace(char::is_control, " ");
        let folder = clean(&c.folder);
        let icon = match () { _ if c.what.pile > 0 => I::Files, _ if c.dir => I::Folder, _ => I::File };
        let cut = || div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap();
        let second = [how, if c.what.pile > 0 { text::files(c.what.pile as u64) } else { String::new() }, folder.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let tip = if folder.is_empty() { clean(&c.name) } else { format!("{folder}\\{}", clean(&c.name)) };
        let row = self.lights_up(h_flex().id(("change", i))).w_full().h(self.px(CHANGED_ROW)).px(px(10.)).gap(px(10.)).rounded(px(5.))
            .when(!gone && self.is_lit_line(tree, lit, n), |d| d.bg(l.hover)).when(!gone && self.selected == Some(n), |d| d.bg(l.selection).children(self.line_frame(Area::List)))
            .child(Icon::new(icon).size(self.px(16.)).text_color(if c.dir && !gone { folder_ink(l) } else { l.ink2 }))
            .child(v_flex().flex_1().min_w_0().child(cut().text_color(if gone { l.ink2 } else { l.ink }).child(clean(&c.name))).child(cut().text_size(self.px(12.)).text_color(l.ink3).child(second)))
            .child(div().flex_shrink_0().whitespace_nowrap().text_color(self.change_ink(d)).child(text::change(d, files)));
        let row = self.tells(row, tip);
        if gone {
            // (it is nowhere: a click shows where it was. Nothing can be done with it, and it has no menu.)
            return Some(row.on_click(cx.listener(move |v, _, _, cx| v.pick(around, false, cx))));
        }
        let row = row.hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| v.point_at(n, false, *on, cx))).on_click(cx.listener(move |v, _, _, cx| v.pick(n, false, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(n, false, e.position, true, cx);
                v.in_list = true;
            }));
        Some(self.carries(row, n, false, true, cx))
    }

    /// The earlier scans of this folder, to choose the one to compare with.
    fn earlier_menu(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let now = self.reading.or(self.compare.as_ref().map(|c| c.head.when));
        self.panel().p(px(5.)).w(self.px(300.)).child(div().px(px(10.)).pt(px(5.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Earlier scans")))
            .children(self.earlier.iter().map(|k| {
                let when = k.head.when;
                self.reach(h_flex().id(("scan", when))).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover)).when(now == Some(when), |d| d.bg(l.selection))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(text::moment(when))).child(div().text_color(l.ink3).child(text::size(k.head.size)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.over = None;
                        v.compare_with(Some(when), cx);
                    }))
            }))
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = picked.await && let Some(p) = p.into_iter().next() {
                let _ = this.update(cx, |v, cx| v.scan_folder(p, cx));
            }
        }).detach();
    }

    // ---- what is shown

    /// Works out anew what is shown. One at a time; asked meanwhile, once more after it.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.asks += 1;
        self.only_gone = false;
        if self.asking {
            self.again = true;
            return;
        }
        let Some((ask, area)) = self.question_now() else { return };
        self.asking = true;
        let (number, view) = (self.number, ask.view);
        cx.spawn(async move |this, cx| {
            let (m, took) = cx.background_spawn(async move {
                let begun = std::time::Instant::now();
                (ask.answer(), begun.elapsed())
            }).await;
            let _ = this.update(cx, |v, cx| {
                (v.asking, v.answer_took) = (false, took);
                if v.number == number {
                    let drawn = v.drawn();
                    v.show(m, view, area, drawn);
                    if let Some(i) = v.seek.and_then(|n| v.model.rows.iter().position(|r| v.is_row_of(r, n))) {
                        v.seek = None;
                        v.rows.scroll_to_item(i, ScrollStrategy::Center);
                    }
                }
                if std::mem::take(&mut v.again) {
                    v.ask(cx);
                }
                v.older_comes_back();
                cx.notify();
            });
        }).detach();
    }

    /// The small files of a folder alone are a matter of the map.
    fn loose_now(&self) -> Option<(Loose, u32)> {
        self.loose.filter(|_| self.tab == Tab::Map && !self.settings.files_alone())
    }

    /// What is to be worked out for the window as it is, and the map's size it is for.
    fn question_now(&self) -> Option<(Ask, (f32, f32))> {
        let tree = self.tree.clone()?;
        let s = &self.settings;
        let text = self.look.text;
        let look = map::Look { header: 20. * text, deepest: s.depth, gaps: s.gaps, pixel: 1. / self.scale, join: if self.tab == Tab::Map { s.small_files.join() * text } else { 0. }, ..Default::default() };
        let area = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        let ask = Ask { tree, view: self.view, open: self.open.clone(), open_files: self.open_files.clone(), sort: s.sort, descending: s.descending, metric: s.by.metric(), flat: s.files_alone(), loose: self.loose_now().map(|x| x.0), area, look, tab: self.tab, filter: self.filter.clone(), as_one: s.numbered, numbered: self.numbered.clone(), compare: self.compare.clone(), by_age: s.paint == Paint::Age, ages: self.ages.clone(), by_change: self.by_change };
        Some((ask, area))
    }

    /// The new model, of the folder `view`, takes the place of the one shown; the map's tiles start from `drawn`.
    fn show(&mut self, mut m: Model, view: NodeId, area: (f32, f32), drawn: Vec<Drawn>) {
        // (while many files go to the bin the tiles would be on their way all the time: what is gone goes out where it was, and only now and
        // then the others close up)
        let shown = self.model.clone();
        let stays = self.moves_here() && self.only_gone && (self.model_view, self.model_area) == (view, area) && !shown.tiles.is_empty() && self.map_since.elapsed() < MAP_RESTS;
        if let Some(t) = self.tree.as_ref().filter(|_| stays) {
            let is_gone = |n: NodeId| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| t.is_gone(n));
            m.tiles = shown.tiles.iter().filter(|x| !is_gone(x.node)).copied().collect();
            (m.scale, m.levels) = (shown.scale.clone(), shown.levels);
        } else {
            self.map_since = std::time::Instant::now();
        }
        self.map_waits = stays;
        // (what goes, or stays, keeps the colour it has)
        for (t, _) in &drawn {
            if let Some(&k) = shown.kinds.get(&t.node) {
                m.kinds.entry(t.node).or_insert(k);
            }
        }
        // (a map of another size is there at once, or it would lag behind the window's edge)
        // (nor does it come after a slider that is held)
        let moves = self.settings.motion && self.sliding.is_none() && self.model_area == area && win::animates();
        let now = std::time::Instant::now();
        let into = |drawn: Vec<Drawn>| Flow::zoom(drawn, &m.tiles, (self.model_view, view), self.tree.as_ref()?, (area, 20. * self.look.text), self.model.root.largest, now);
        // (into a folder and out of it that folder grows or shrinks; for anything else the tiles go to their new places)
        self.flow = if moves { into(drawn.clone()).or_else(|| Flow::new(drawn, &m.tiles, now)) } else { None }.map(|f| Rc::new(f.after(self.flow.as_deref(), now)));
        (self.model_area, self.model, self.model_view) = (area, Rc::new(m), view);
        // (tiles move while it scans: under a pointer that rests the frame stays on its tile, or goes; it does not jump from one to the next)
        if self.hover_map && self.hover.is_some() && self.aimed(self.pointer) != self.lit() {
            self.hover = None;
        }
        self.sift_copies();
        self.lay_older();
    }

    // ---- the filter

    /// Takes the text of the field.
    fn filter_by(&mut self, text: String, cx: &mut Context<Self>) {
        if self.wanted == text {
            return;
        }
        let f = Filter::parse(&text, &win::day_start);
        (self.wanted, self.odd) = (text, f.odd.clone());
        let now = (!f.is_empty()).then(|| Arc::new(f));
        if self.filter != now {
            self.filter = now;
            self.hover = None;
            self.rows.scroll_to_item(0, ScrollStrategy::Top);
            self.list.scroll_to_item(0, ScrollStrategy::Top);
            self.copies_list.scroll_to_item(0, ScrollStrategy::Top);
            self.ask(cx);
        }
        cx.notify();
    }

    fn write_filter(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set_value(text.clone(), window, cx));
        self.filter_by(text, cx);
    }

    fn show_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write_filter(String::new(), window, cx);
        window.focus(&self.focus, cx);
    }

    fn sift_copies(&mut self) {
        if let Some(t) = self.tree.clone() {
            let m = self.model.clone();
            let before = self.copies.lines.len();
            self.copies.sift(|n| m.totals.shows(&t, n));
            if self.tab == Tab::Copies && self.copies.lines.len() != before {
                self.anchor = None;
            }
        }
    }

    /// The files in a folder that the filter hides, and their size: they would go to the bin with it, unseen.
    fn hidden_in(&self, n: NodeId) -> Option<(u64, u64)> {
        let t = self.tree.as_ref().filter(|t| t.is_dir(n))?;
        Some(t.hidden_in(n, &self.model.totals)).filter(|h| h.0 > 0)
    }

    fn is_none_found(&self) -> bool {
        self.model.whole.is_some_and(|w| w.files > 0) && self.model.shown.files == 0 && self.scan.is_none()
    }

    // ---- changes from outside

    /// Once a second. A small scan is made anew by itself once the changes pause; of a large one it is only said that it is old.
    fn look_for_changes(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.watch.as_ref().filter(|_| self.scan.is_none()) else { return };
        let (count, over) = (w.changes(), w.has_ended());
        let calm = count == self.changes.0;
        self.changes.0 = count;
        if count == self.changes.1 {
            return;
        }
        let took = match &self.outcome {
            Some(Ok(o)) if !o.cancelled => o.time,
            _ => return,
        };
        let small = took < Duration::from_secs(2) && self.tree.as_ref().is_some_and(|t| t.len() < 300_000);
        // (found copies belong to the scan they were found in, so that one stays; and a window with administrator rights does nothing by itself)
        if !small || over || self.admin || !matches!(self.copies.state, copies::State::Before) || self.is_choosing_older() {
            if !self.stale {
                self.stale_by = w.first();
            }
            if !small || over {
                self.watch = None;
            }
            if !self.stale {
                self.stale = true;
                cx.notify();
            }
            return;
        }
        let since = *self.waits.get_or_insert_with(std::time::Instant::now);
        // (where something is written all the time: not more than a tenth of the time goes into scans)
        let rested = self.refreshed.elapsed() > (took * 10).max(Duration::from_secs(2));
        if (calm || since.elapsed() > Duration::from_secs(5)) && rested && !self.refreshing && self.may_refresh() {
            self.refresh(count, cx);
        }
    }

    /// Scans the folder again out of sight, and puts the new scan in the old one's place with the same folder, rows and choice.
    fn refresh(&mut self, count: u64, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.refreshing = true;
        let (number, begun) = (self.number, self.age.now());
        cx.spawn(async move |this, cx| {
            let scanned = cx.background_spawn(async move { Scan::start(&root, Options { method: Method::Walk, background: true, ..Default::default() }).wait() }).await;
            let Ok((new, outcome)) = scanned else {
                // (the folder is gone, or cannot be read now)
                let _ = this.update(cx, |v, cx| if v.number == number {
                    (v.refreshing, v.stale, v.watch) = (false, true, None);
                    cx.notify();
                });
                return;
            };
            // the window is asked what it shows, and asked again when something was chosen meanwhile
            for _ in 0..20 {
                let new = new.clone();
                let now = this.update(cx, |v, _| {
                    let free = v.number == number && v.may_refresh();
                    let q = v.question_now().filter(|_| free)?;
                    Some((q, v.tree.clone()?, v.history.clone(), v.drawn(), v.asks))
                });
                let Ok(now) = now else { return };
                let Some(((mut ask, area), old, history, drawn, asks)) = now else {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    continue;
                };
                let (ask, m, history, drawn, new, old) = cx.background_spawn(async move {
                    let mut same = Same::new(&old, &new);
                    ask.loose = ask.loose.filter(|_| same.of(ask.view).is_some());
                    ask.view = same.of_or_around(ask.view);
                    ask.open = ask.open.iter().filter_map(|&n| same.of(n)).chain([ask.view]).collect();
                    ask.open_files = ask.open_files.iter().filter_map(|&n| same.of(n)).collect();
                    let history: Vec<Place> = history.into_iter().filter_map(|(n, x)| Some((same.of(n)?, x))).collect();
                    let drawn: Vec<Drawn> = drawn.into_iter().filter_map(|(t, seen)| Some((map::Tile { node: same.of(t.node)?, ..t }, seen))).collect();
                    drop(same);
                    ask.tree = new.clone();
                    ask.numbered = Arc::default();
                    ask.compare = ask.compare.map(|c| Arc::new(c.with(&new)));
                    let mut m = ask.answer();
                    m.read_kinds(&new, drawn.iter().map(|d| &d.0));
                    (ask, m, history, drawn, new, old)
                }).await;
                let done = this.update(cx, |v, cx| {
                    if v.number != number {
                        return true;
                    }
                    if !v.age.takes_scan(begun) {
                        // (something was deleted meanwhile: the next look scans once more)
                        v.refreshing = false;
                        return true;
                    }
                    if v.asks != asks || !v.may_refresh() {
                        return false;
                    }
                    let mut same = Same::new(&old, &new);
                    // (never another item that has its name now: the next key could be the one that deletes)
                    v.selected = v.selected.and_then(|n| same.of_itself(n));
                    v.hover = v.hover.and_then(|n| same.of_itself(n));
                    v.over_files = v.over_files.and_then(|n| same.of_itself(n));
                    v.chosen_files = v.chosen_files.and_then(|n| same.of_itself(n));
                    v.loose = v.loose.filter(|_| same.of(v.view).is_some());
                    v.basket.move_to(|n| same.of_itself(n));
                    drop(same);
                    v.seek = None;
                    (v.view, v.open, v.open_files, v.history, v.numbered) = (ask.view, ask.open, ask.open_files, history, ask.numbered);
                    v.tree = Some(new);
                    v.compare = ask.compare;
                    v.copies.forget_what_was_read();
                    v.older.fold_all();
                    v.age.place();
                    // (the numbers of the folders are other ones now)
                    v.model_view = v.view;
                    v.found_here.clear();
                    v.relock();
                    v.look_for_moving(Vec::new(), cx);
                    v.outcome = Some(Ok(outcome.clone()));
                    v.show(m, v.view, area, drawn);
                    v.find_older(cx);
                    (v.changes.1, v.waits, v.refreshing, v.stale, v.refreshed) = (count, None, false, false, std::time::Instant::now());
                    v.watch.iter().for_each(|w| w.forget_first());
                    v.read_drives(cx);
                    cx.notify();
                    true
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
            // (the window was busy all the time: the next look begins anew)
            let _ = this.update(cx, |v, _| if v.number == number { v.refreshing = false });
        }).detach();
    }

    /// Nothing may move while a question is open, a menu names a file, or something of this scan is on its way to the bin.
    fn may_refresh(&self) -> bool {
        // (the bin's panel shows nothing of this scan, and what it put back is looked for in the tree beside it)
        matches!(self.over, None | Some(Over::Bin)) && self.carrying.is_none() && !self.is_choosing_older() && self.lock.is_empty() && !self.moves_here() && !self.is_putting_back() && !self.asking && self.scan.is_none() && matches!(self.copies.state, copies::State::Before)
    }

    /// The map's tiles as they are drawn at this moment.
    fn drawn(&self) -> Vec<Drawn> {
        let on_way = self.flow.as_ref().and_then(|f| f.at(std::time::Instant::now()).map(|at| f.drawn(&self.model.tiles, at)));
        on_way.unwrap_or_else(|| self.model.tiles.iter().map(|t| (*t, 1.)).collect())
    }

    fn save(&self, cx: &mut Context<Self>) {
        if self.admin {
            return;
        }
        let s = self.settings.chosen_now();
        cx.background_spawn(async move { s.save() }).detach();
    }

    fn set(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.slid(cx);
        let old = self.settings.clone();
        change(&mut self.settings);
        // (chosen what was chosen already: nothing to take back)
        if self.settings != old {
            self.keep_for_undo(old);
        }
        self.settings_changed(cx);
    }

    fn slide(&mut self, s: Slider, to: u8, cx: &mut Context<Self>) {
        if (s.at)(&self.settings) == to {
            return;
        }
        if self.sliding.is_none() {
            self.sliding = Some(self.settings.clone());
        }
        (s.put)(&mut self.settings, to);
        if s.lays {
            self.ask(cx);
        }
        cx.notify();
    }

    /// The slider is pressed: once puts the thumb under the pointer, twice puts the default back.
    fn press_slider(&mut self, s: Slider, under: u8, clicks: usize, cx: &mut Context<Self>) {
        self.slid(cx);
        let (to, put_back) = s.press(under, clicks);
        self.put_back = put_back;
        if !put_back {
            self.before_press = self.before.len();
        } else if self.before.len() == std::mem::replace(&mut self.before_press, usize::MAX).saturating_add(1) {
            // (the first press of the two moved the thumb as well: both are one change to take back)
            self.sliding = self.before.pop();
        }
        self.slide(s, to, cx);
        if put_back {
            // (what the first press wrote to the file may be all that changed)
            self.save(cx);
            cx.notify();
        }
    }

    fn slid(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.sliding.take().filter(|o| *o != self.settings) {
            self.keep_for_undo(old);
            self.save(cx);
            cx.notify();
        }
    }

    fn keep_for_undo(&mut self, old: Settings) {
        if self.before.len() == 100 {
            self.before.remove(0);
        }
        self.before.push(old);
    }

    /// Takes back the last change of the settings, one at a time.
    fn undo(&mut self, cx: &mut Context<Self>) {
        self.slid(cx);
        if let Some(old) = self.before.pop() {
            self.settings.choose_as(old);
            self.settings_changed(cx);
        }
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        set_language(&self.settings, &self.look);
        self.save(cx);
        // (larger files only: the others are hidden. Smaller ones: they are searched for, and what was read is not read again)
        if self.copies.list_from((self.settings.copies_from as u64) << 20) {
            self.find_copies(false, cx);
        }
        self.sift_copies();
        self.ask(cx);
        cx.notify();
    }

    fn within(&self, mut n: NodeId, folder: NodeId) -> bool {
        let Some(t) = &self.tree else { return false };
        while n != folder {
            match t.parent(n) {
                Some(p) => n = p,
                None => return false,
            }
        }
        true
    }

    /// Whether this row is the one of `n`, the entry chosen: the numbered files, or the one of them that stands for all.
    fn is_row_of(&self, r: &Row, n: NodeId) -> bool {
        !r.files && r.node == n && r.pile == self.model.pile(n, self.alone).is_some()
    }

    fn open_menu(&mut self, node: NodeId, alone: bool, at: Point<Pixels>, in_map: bool, cx: &mut Context<Self>) {
        if self.age.takes_clicks() {
            (self.selected, self.alone, self.in_list, self.on_head, self.looked_at, self.over) = (Some(node), alone, false, false, None, Some(Over::Menu { node, alone, at, in_map }));
            cx.notify();
        }
    }

    fn open_group_menu(&mut self, group: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.age.takes_clicks() {
            self.over = Some(Over::Group { group, at });
            cx.notify();
        }
    }

    /// Opens the tree down to an entry and marks it.
    fn reveal(&mut self, node: NodeId, alone: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.age.takes_clicks()) else { return };
        if !self.within(node, self.view) {
            self.view = 0;
        }
        let mut n = node;
        while let Some(p) = t.parent(n) {
            self.open.insert(p);
            n = p;
        }
        if let Some(p) = t.parent(node).filter(|_| !t.is_dir(node)) {
            self.open_files.insert(p);
        }
        // (one of the numbered files is seen once they are opened)
        let piles = self.model.totals.piles();
        if let Some(first) = piles.around(&t, node).or_else(|| piles.of(node).filter(|_| alone).map(|_| node)) {
            self.open.insert(first);
        }
        (self.selected, self.alone, self.in_list, self.on_head, self.seek, self.looked_at) = (Some(node), alone, false, false, Some(node), None);
        self.ask(cx);
        cx.notify();
    }

    /// The same for a line of the list on the right.
    fn pick(&mut self, node: NodeId, alone: bool, cx: &mut Context<Self>) {
        if self.age.takes_clicks() {
            self.reveal(node, alone, cx);
            self.in_list = true;
        }
    }

    // ---- the preview

    /// What the pointer is on, in the tree, in a list or on the map: a line that stands for several files means one of them, that of a group
    /// the newest and any other the largest.
    fn pointed(&self) -> Option<(NodeId, bool)> {
        let t = self.tree.as_ref()?;
        if self.over.as_ref().is_some_and(Over::has_rows) {
            return self.asked_entry(self.ask_row?);
        }
        if let Some(n) = self.hover {
            if self.hover_map && self.hover_rest {
                return self.model.tiles.iter().find_map(|x| match x.what { What::Rest { largest, .. } if x.node == n => Some((largest, true)), _ => None });
            }
            return Some((n, self.hover_alone));
        }
        let files = |f: NodeId| t.children(f).filter(|&c| !t.is_dir(c) && !t.is_link(c) && self.model.totals.shows(t, c));
        self.over_group.and_then(|o| self.entry_at(o.0)).or_else(|| files(self.over_files?).max_by_key(|&c| t.total(c, &self.model.totals).size).map(|c| (c, true)))
    }

    /// What the preview shows for an entry: of an older version that is a folder a picture or film in it, for of a folder it only has a card
    /// with its size.
    fn shown_for(&self, n: NodeId) -> NodeId {
        let there = |p: &NodeId| self.tree.as_ref().is_some_and(|t| !t.is_gone(*p));
        self.older.picture(n).filter(|_| self.tab == Tab::Older || self.peek).filter(there).unwrap_or(n)
    }

    /// Chooses what was only looked at: for a key that goes on from there, or does something with it.
    fn choose_looked_at(&mut self, cx: &mut Context<Self>) {
        let Some((n, alone)) = self.looked_at.take().filter(|_| self.preview.shown().is_some()) else { return };
        if self.listed().iter().any(|x| x.1 == n) { self.pick(n, alone, cx) } else { self.reveal(n, alone, cx) }
    }

    /// Space: a look at what the pointer is on, or else at what is chosen, in rustyfiles' preview; with one open it is closed.
    /// `points`: false from a menu, which is about what is chosen.
    fn look_inside(&mut self, points: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone() else { return };
        let is_there = |n: &NodeId| !t.is_gone(*n);
        let chosen = self.selected.map(|n| (n, self.alone)).filter(|x| is_there(&x.0));
        let pointed = self.pointed().filter(|x| points && is_there(&x.0));
        self.looked_at = look_at(pointed, chosen, self.hand.by_keys());
        let n = match (self.looked_at, chosen) {
            (Some((n, _)), _) | (None, Some((n, _))) => n,
            // (nothing chosen: the first line, else the folder shown; the key never does nothing)
            _ => {
                let (n, alone) = self.first_entry().filter(|x| is_there(&x.0)).unwrap_or((self.view, false));
                self.pick(n, alone, cx);
                // (while a new scan comes nothing can be chosen; what is there can be looked at all the same)
                (self.selected, self.alone) = (Some(n), alone);
                n
            }
        };
        let n = self.shown_for(n);
        match self.why_no_look(&t, n) {
            Some(why) => self.over = Some(Over::Problem(Said::new(Tone::Info, say("Preview (Space)"), why))),
            None => self.preview.space(t.path(n), self.preview_spot()),
        }
        cx.notify();
    }

    /// What the place of the preview depends on.
    fn preview_spot(&self) -> Option<Spot> {
        let map = [self.area.origin.x, self.area.origin.y, self.area.size.width, self.area.size.height].map(f32::from);
        // (in a low window "Clean up" is a list alone, and the map's place is that of the last one)
        let is_list = matches!(self.tab, Tab::Largest | Tab::Types) || matches!(self.tab, Tab::Older | Tab::Copies) && self.is_low();
        beside::spot(self.preview.over(), self.scale, map, is_list)
    }

    fn why_no_look(&self, t: &Tree, n: NodeId) -> Option<String> {
        // (a program started from here would have this one's rights)
        if self.admin {
            Some(say("There is no preview in a window with administrator rights.").to_string())
        } else if recycle::odd_name(&t.path(n)) {
            Some(No::Name.why())
        } else {
            t.is_cloud(n).then(|| away_words().to_string())
        }
    }

    /// The entry that a row of the open question or list is, if it is still there.
    fn asked_entry(&self, i: usize) -> Option<(NodeId, bool)> {
        let entry = match self.over.as_ref()? {
            Over::Basket => self.basket.items.get(i).and_then(|x| Some((x.files.first()?.0, x.files.len() == 1))),
            _ => self.shown.as_ref()?.card.list.as_ref()?.node(i),
        };
        entry.filter(|x| self.tree.as_ref().is_some_and(|t| !t.is_gone(x.0)))
    }

    /// Space over a question: a look at the row whose menu is open, else at the one under the pointer. Without either it does nothing, and it
    /// is never a press on a button. With a preview open it is closed.
    fn look_at_row(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let row = self.ask_menu.take().map(|m| m.0).or(self.ask_row);
        self.ask_note = None;
        if self.peek && self.preview.shown().is_some() {
            return self.preview.close();
        }
        let (Some(x), Some(t)) = (row.and_then(|i| self.asked_entry(i)), self.tree.clone()) else { return };
        self.peek = true;
        let n = self.shown_for(x.0);
        match self.why_no_look(&t, n) {
            Some(why) => (self.peek, self.ask_note) = (false, Some(why)),
            None => {
                self.looked_at = Some(x);
                self.preview.space(t.path(n), self.preview_spot());
            }
        }
    }

    /// One of the rows does not go: it leaves the question, or what was collected, and loses its mark. What is checked before the others
    /// move stays as it is.
    fn leave_out(&mut self, i: usize, cx: &mut Context<Self>) {
        cx.notify();
        self.ask_menu = None;
        let entry = self.asked_entry(i);
        let Some(over) = self.over.clone().filter(Over::can_leave_out) else { return };
        match over {
            Over::Basket => if i < self.basket.items.len() {
                self.basket.items.remove(i);
                if self.basket.is_empty() {
                    self.over = None;
                }
            },
            Over::DeleteNumbered(g) => self.over = Some(Over::DeleteNumbered(Rc::new(g.without(|x| x == i)))),
            Over::DeleteBasket(g) => {
                let n = g.files[g.each[..i].iter().sum::<usize>()].0;
                self.basket.items.retain(|x| x.files.iter().all(|f| f.0 != n));
                self.over = Some(Over::DeleteBasket(Rc::new(g.without(|x| x == i))));
            }
            Over::DeleteOlder(g) => {
                self.older.unmark(g.files[g.each[..i].iter().sum::<usize>()].0);
                self.over = Some(Over::DeleteOlder(Rc::new(g.without(|x| x == i))));
            }
            // (asked anew from the marks, which is also what moves: of a sequence all its files stay)
            Over::DeleteCopies(_, _, only, nodes) => {
                self.copies.unmark(nodes[i]);
                self.over = None;
                self.ask_delete_copies(only, cx);
            }
            _ => {}
        }
        if self.peek && self.looked_at == entry {
            self.preview.close();
        }
    }

    /// Before each frame: with another question, or none, what was about the rows of the last one is over.
    fn follow_rows(&mut self) {
        let now = self.over.as_ref().filter(|o| o.has_rows()).map(std::mem::discriminant);
        if self.asked != now {
            (self.asked, self.ask_row, self.ask_menu, self.ask_note) = (now, None, None, None);
            if std::mem::take(&mut self.peek) {
                self.looked_at = None;
                self.preview.end();
            }
        }
    }

    /// Whether the copy fetched for the preview is there, for the settings.
    fn look_for_fetched(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let p = cx.background_spawn(async { fetch::program(|_| true).and(fetch::folder()) }).await;
            let _ = this.update(cx, |v, cx| {
                v.fetched = p;
                cx.notify();
            });
        }).detach();
    }

    /// They said yes: the preview is fetched, and then shows what was to be looked at.
    fn get_preview(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        if self.admin || self.fetching.is_some() {
            return cx.notify();
        }
        let f = Arc::new(Fetch::default());
        self.fetching = Some(f.clone());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { fetch::fetch(&f, crate::preview::fits) }).await;
            let _ = this.update(cx, |v, cx| {
                v.fetching = None;
                let sorry = |p| Over::Problem(Said::new(Tone::Error, say("Error"), p));
                let problem = match r {
                    Ok(()) => None,
                    Err(Bad::Stopped) => return cx.notify(),
                    Err(Bad::NoServer) => Some(Over::NotFetched(say("RustyTree could not reach GitHub. Check your internet connection and try again later, or download rustyfiles yourself from its page."))),
                    Err(Bad::Refused) => Some(Over::NotFetched(say("GitHub is not giving out the download right now: it has had too many requests, or something is wrong there. Try again in an hour, or download rustyfiles yourself from its page."))),
                    Err(Bad::Damaged(what)) => Some(sorry(say("The archive is damaged or only partly downloaded; try downloading it again. (Detail: {what})").replace("{what}", &what))),
                    Err(Bad::Other(e)) => Some(sorry(e)),
                };
                // (not over a question that came up meanwhile)
                match problem {
                    Some(p) => v.over = Some(p),
                    None if v.over.is_none() && v.preview.shown().is_none() => v.look_inside(false, cx),
                    None => {}
                }
                cx.notify();
            });
        }).detach();
        cx.spawn(async move |this, cx| {
            while this.update(cx, |v, cx| {
                cx.notify();
                v.fetching.is_some()
            }).unwrap_or(false) {
                cx.background_executor().timer(Duration::from_millis(200)).await;
            }
        }).detach();
        cx.notify();
    }

    /// The first line of the list on the right.
    fn first_entry(&self) -> Option<(NodeId, bool)> {
        self.listed().first().map(|x| (x.1, x.2)).or_else(|| self.entry_at(0))
    }

    /// Space let go. After a long press the preview it opened closes, as in rustyfiles; a short one leaves it open.
    fn space_let_go(&mut self, cx: &mut Context<Self>) {
        if self.space_hold.take().is_some_and(|since| since.elapsed() >= Duration::from_millis(400)) && self.preview.closes_after_hold() {
            self.preview.close();
            cx.notify();
        }
    }

    /// The preview can have the keyboard by the time Space is let go, and then nobody tells this window: so the key itself is asked.
    fn wait_for_space(&mut self, window: &Window, cx: &mut Context<Self>) {
        let since = std::time::Instant::now();
        self.space_hold = Some(since);
        let me = hwnd(window);
        let mut aim = Aim::new(self.pointed(), since);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(20)).await;
                let goes_on = this.update(cx, |v, cx| {
                    if v.space_hold == Some(since) && win::is_space_up_elsewhere(me) {
                        v.space_let_go(cx);
                    }
                    // (held, it goes along with the pointer; not to all that is passed over, nor on the way into the preview)
                    match aim.means(std::time::Instant::now(), win::pointer(), v.pointed(), &v.preview.places(), v.scale) {
                        Means::Show(n) if v.space_hold == Some(since) && (v.peek || !v.hand.by_keys()) && v.looked_at != Some(n) => {
                            v.looked_at = Some(n);
                            cx.notify();
                        }
                        _ => {}
                    }
                    v.space_hold == Some(since)
                });
                if !matches!(goes_on, Ok(true)) {
                    return;
                }
            }
        }).detach();
    }

    /// The open preview goes on to what is chosen now, and closes when that has none. It closes for a question too: it would lie over it,
    /// also when it opens a moment later (Space and then Delete at once).
    fn preview_follows(&mut self) {
        if !self.peek && !matches!(self.over, None | Some(Over::Menu { .. } | Over::Group { .. } | Over::Filters | Over::Drives | Over::Settings)) {
            return self.preview.end();
        }
        let Some(shown) = self.preview.shown() else { return self.looked_at = None };
        let now = self.looked_at.map(|x| x.0).or(self.selected).map(|n| self.shown_for(n));
        let now = now.zip(self.tree.as_ref()).filter(|(n, t)| !t.is_gone(*n) && !t.is_cloud(*n)).map(|(n, t)| t.path(n)).filter(|p| !recycle::odd_name(p));
        match now {
            Some(p) if p == shown => {}
            Some(p) => self.preview.follow(p),
            None => self.preview.end(),
        }
    }

    fn preview_told(&mut self, t: Told, window: &mut Window, cx: &mut Context<Self>) {
        // (as if pressed here: the same rows, the same question before the bin, and nothing under a question)
        let press = |v: &mut Self, key: &str, window: &mut Window, cx: &mut Context<Self>| {
            if v.over.is_none() {
                window.focus(&v.focus, cx);
                (v.typing, v.seeking) = (false, false);
                v.key(&KeyDownEvent { keystroke: gpui::Keystroke { key: key.into(), ..Default::default() }, is_held: false, prefer_character_input: false }, window, cx);
            }
        };
        match t {
            Told::Closed => self.preview.end(),
            Told::Used => self.space_hold = None,
            Told::Step(on) => press(self, if on { "down" } else { "up" }, window, cx),
            Told::Delete(p) => {
                // (only what it shows and what is chosen here: a late answer must not mean the next file)
                let chosen = self.looked_at.map(|x| x.0).or(self.selected).zip(self.tree.as_ref()).map(|(n, t)| t.path(n));
                if self.preview.shown() == Some(&p) && chosen == Some(p) {
                    window.activate_window();
                    press(self, "delete", window, cx);
                }
            }
            Told::Open(p) => if self.preview.shown() == Some(&p) {
                cx.background_spawn(async move { win::show(&p) }).detach();
            },
            Told::NoProgram if self.over.is_none() => {
                self.preview.end();
                // (already on its way: the strip says how far)
                if self.fetching.is_none() {
                    self.over = Some(Over::GetPreview);
                }
            }
            Told::NoProgram => {
                self.preview.end();
                if std::mem::take(&mut self.peek) {
                    self.ask_note = Some(no_program_words().into());
                }
            }
            Told::Away => {
                // (the arrows pass over such a file without a word)
                let asked = self.preview.just_opened();
                self.preview.end();
                if self.peek && asked {
                    self.ask_note = Some(away_words().into());
                } else if self.over.is_none() && asked {
                    self.over = Some(Over::Problem(Said::new(Tone::Info, say("Preview (Space)"), away_words())));
                }
            }
        }
        cx.notify();
    }

    /// The entries of the list on the right: the line of each, and whether it is meant alone.
    fn listed(&self) -> Vec<(usize, NodeId, bool)> {
        match self.tab {
            Tab::Largest => self.model.largest.iter().enumerate().map(|(i, x)| (i, x.0, false)).collect(),
            Tab::Copies => {
                let Some(found) = self.copies.found() else { return Vec::new() };
                let node = |l: &Line| match *l { Line::File(g, i) => Some(found.groups.get(g)?.files.get(i)?.node), Line::Head(_) => None };
                self.copies.lines.iter().enumerate().filter_map(|(i, l)| Some((i, node(l)?, true))).collect()
            }
            Tab::Older => self.older.lines.iter().enumerate().filter(|x| matches!(x.1, older::Line::Version(..) | older::Line::Inside(..))).filter_map(|(i, _)| self.entry_at(i).map(|(n, alone)| (i, n, alone))).collect(),
            Tab::Changes => self.model.changed.iter().flat_map(|c| c.lines.iter().enumerate()).filter(|x| x.1.what.how != How::Gone).map(|(i, c)| (i, c.what.node, false)).collect(),
            Tab::Map | Tab::Types => Vec::new(),
        }
    }

    /// The lines an arrow steps on, those of the groups among them (the last value).
    fn steps(&self) -> Vec<(usize, NodeId, bool, bool)> {
        let heads: Vec<usize> = match self.tab {
            Tab::Copies => self.copies.lines.iter().enumerate().filter(|x| matches!(x.1, Line::Head(_))).map(|x| x.0).collect(),
            Tab::Older => self.older.lines.iter().enumerate().filter(|x| matches!(x.1, older::Line::Head(_))).map(|x| x.0).collect(),
            _ => Vec::new(),
        };
        let heads = heads.into_iter().filter_map(|i| self.entry_at(i).map(|(n, alone)| (i, n, alone, true)));
        let mut all: Vec<_> = self.listed().into_iter().map(|(i, n, alone)| (i, n, alone, false)).chain(heads).collect();
        all.sort_unstable_by_key(|x| x.0);
        all
    }

    /// The line of a group is what is chosen, not one of the lines under it.
    fn at_head(&self) -> bool {
        self.in_list && self.on_head
    }

    /// An arrow after something in the list was chosen: its next line. False when the arrow is for the tree.
    fn step_in_list(&mut self, on: bool, cx: &mut Context<Self>) -> bool {
        if !self.in_list {
            return false;
        }
        let all = self.steps();
        let is_it = |x: &(usize, NodeId, bool, bool)| Some(x.1) == self.selected;
        let Some(at) = all.iter().position(|x| is_it(x) && x.3 == self.on_head).or_else(|| all.iter().position(is_it)) else { return false };
        // (a group and its newest have one preview: that is not shown twice)
        let other = |x: &&(usize, NodeId, bool, bool)| self.preview.shown().is_none() || !is_it(x);
        if let Some(&(line, n, alone, head)) = if on { all[at + 1..].iter().find(other) } else { all[..at].iter().rev().find(other) } {
            self.step_to(line, n, alone, head, cx);
        }
        true
    }

    /// Shows one folder alone: the tree, the map and the lists are about it.
    fn enter(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.age.takes_clicks()) else { return };
        let node = if t.is_dir(node) { node } else { t.parent(node).unwrap_or(0) };
        if node == self.view && self.loose.is_none() {
            return;
        }
        self.history.push((self.view, self.loose));
        self.go((node, None), cx);
    }

    /// The small files of a folder, which are one tile, over the whole map.
    fn enter_loose(&mut self, node: NodeId, cx: &mut Context<Self>) -> bool {
        let tile = self.model.tiles.iter().find_map(|t| match t.what { What::Rest { entries, loose, .. } if t.node == node => Some((loose, entries)), _ => None });
        if tile.is_none() || self.tab != Tab::Map || self.settings.files_alone() {
            return false;
        }
        self.history.push((self.view, self.loose));
        self.go((node, tile), cx);
        true
    }

    fn go(&mut self, (node, loose): Place, cx: &mut Context<Self>) {
        self.keep_chosen();
        self.loose = loose;
        (self.view, self.selected, self.hover, self.over) = (node, None, None, None);
        (self.over_files, self.chosen_files) = (None, None);
        self.open.insert(node);
        self.rows.scroll_to_item(0, ScrollStrategy::Top);
        self.ask(cx);
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = self.history.pop() {
            self.go(n, cx);
        }
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        // (the small files alone lie in the folder itself)
        let view = self.view;
        if let Some(p) = self.tree.as_ref().and_then(|t| if self.loose_now().is_some() { Some(view) } else { t.parent(view) }) {
            self.enter(p, cx);
        }
    }

    fn toggle(&mut self, r: &Row, cx: &mut Context<Self>) {
        if !self.age.takes_clicks() {
            return;
        }
        let set = if r.files { &mut self.open_files } else { &mut self.open };
        if !set.remove(&r.node) {
            set.insert(r.node);
        }
        self.ask(cx);
        cx.notify();
    }

    // ---- deleting

    /// Whether this window deletes anything just now.
    fn may_delete(&self) -> bool {
        recycle::DELETING && !self.admin && self.scan.is_none() && !self.emptying
    }

    fn can_delete(&self, n: NodeId) -> bool {
        recycle::DELETING && self.tree.is_some() && self.why_not(n).is_none()
    }

    /// Why nothing at all can go to the bin now, in words.
    fn why_nothing(&self) -> Option<String> {
        if self.admin {
            Some(No::Admin.why())
        } else if self.scan.is_some() {
            Some(say("Scanning files…").into())
        } else if self.emptying {
            // (what came into it now would go with the rest)
            Some(format!("{} …", say("Empty Recycle Bin")))
        } else {
            None
        }
    }

    /// Why this entry cannot go to the bin now. `None`: it can be asked about.
    fn why_not(&self, n: NodeId) -> Option<String> {
        let t = self.tree.as_ref()?;
        if let Some(why) = self.why_nothing() {
            Some(why)
        } else if t.is_gone(n) {
            Some(No::Changed.why())
        } else if let Some(why) = self.why_locked(n) {
            Some(why)
        } else {
            // (the folder that was scanned stays also where nothing needs it: the window is about it)
            recycle::kept(&t.path(n)).map(|no| no.why()).or_else(|| (n == 0).then(|| say("Not available for these items").into()))
        }
    }

    /// From the window with administrator rights, which deletes nothing, to one that can: it takes over with the same folder.
    fn leave_admin(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone().filter(|_| self.admin) else { return };
        self.over = None;
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { win::start_without_admin(&root) }).await;
            let _ = this.update(cx, |v, cx| match r {
                Ok(()) => cx.quit(),
                Err(e) => {
                    v.over = Some(Over::Problem(Said::new(Tone::Error, say("Error"), e.to_string())));
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    /// Looks whether the Recycle Bin takes it, and then asks the user, or says why not.
    fn ask_delete(&mut self, n: NodeId, alone: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.can_delete(n)) else { return };
        if let Some(p) = self.model.pile(n, alone).cloned() {
            return self.ask_delete_numbered(n, p, t, cx);
        }
        if let Some((files, size)) = self.hidden_in(n) {
            self.over = Some(Over::Hidden(n, files, size));
            return cx.notify();
        }
        self.over = Some(Over::Check(n, true));
        let (asked, before) = (self.age.now(), self.before());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let (what, before) = (Asked::of(&t, n), before());
                let c = recycle::check_asked(&what)?;
                // (alone it fits: with what waits for the same bin it may not)
                if !before.is_empty() {
                    recycle::check_all(std::slice::from_ref(&what), &before).map_err(|e| e.1)?;
                }
                Ok(c)
            }).await;
            let _ = this.update(cx, |v, cx| {
                // (closed meanwhile, or something else is looked at, which in a newer scan can have the same number)
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::Check(m, true)) if m == n) {
                    v.over = Some(match r {
                        Ok(c) => Over::Delete(n, Rc::new(c), false),
                        Err(no) => v.refused(n, &no, ""),
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    /// The same for numbered files: every one of them is looked at.
    fn ask_delete_numbered(&mut self, n: NodeId, mut p: Pile, t: Arc<Tree>, cx: &mut Context<Self>) {
        p.files.retain(|&f| !self.lock.goes(f));
        self.over = Some(Over::Check(n, false));
        let (asked, before) = (self.age.now(), self.before());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let files: Vec<_> = p.files.iter().map(|&f| Asked::of(&t, f)).collect();
                let folder = files[0].path.parent().map(PathBuf::from).unwrap_or_default();
                match recycle::check_all(&files, &before()) {
                    Ok(c) => Ok(Going { rows: Arc::new(p.files.iter().zip(&c).map(|(&f, c)| ask::Row { note: text::size(c.size).into(), under: "".into(), ..plain_row(&t, f) }).collect()), size: c.iter().map(|c| c.size).sum(), files: p.files.iter().copied().zip(c).collect(), name: p.name, folder, hidden: p.hidden }),
                    Err((i, no)) => Err((p.files[i], no)),
                }
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::Check(m, false)) if m == n) {
                    v.over = Some(match r {
                        Ok(g) => Over::DeleteNumbered(Rc::new(g)),
                        Err((n, no)) => v.refused(n, &no, ""),
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn delete_numbered(&mut self, g: &Going, cx: &mut Context<Self>) {
        self.send_off(queue::What::Each(g.files.clone()), cx);
    }

    // ---- collected for the bin

    fn name_of(&self, n: NodeId, alone: bool) -> String {
        match &self.tree {
            Some(t) if n != 0 => self.model.name(t, n, alone).replace(char::is_control, " "),
            _ => self.root_name(),
        }
    }

    /// The size of an entry as the window shows it.
    fn seen_size(&self, t: &Tree, n: NodeId, alone: bool) -> u64 {
        self.model.pile(n, alone).map_or_else(|| t.total(n, &self.model.totals), |p| p.total).size
    }

    /// Something that can be carried to the strip.
    fn carries(&self, d: Stateful<Div>, node: NodeId, alone: bool, in_list: bool, cx: &Context<Self>) -> Stateful<Div> {
        let this = cx.entity().downgrade();
        d.on_drag(Carried { node, alone, in_list }, move |c, offset, window, cx| {
            let at = window.mouse_position();
            let ghost = this.update(cx, |v, cx| {
                v.carrying = Some(at);
                cx.notify();
                let size = v.tree.as_ref().map_or(0, |t| v.seen_size(t, c.node, c.alone));
                Ghost { what: format!("{} · {}", v.name_of(c.node, c.alone), text::size(size)), offset, look: Some(v.look.clone()) }
            });
            cx.new(|_| ghost.unwrap_or_else(|_| Ghost { what: String::new(), offset, look: None }))
        })
    }

    /// Why this cannot be collected. (While other things are on their way to the bin it can.)
    fn why_not_collect(&self, n: NodeId) -> Option<String> {
        let t = self.tree.as_ref()?;
        if self.admin {
            Some(No::Admin.why())
        } else if self.scan.is_some() {
            Some(say("Scanning files…").into())
        } else if t.is_gone(n) {
            Some(No::Changed.why())
        } else if let Some(why) = self.why_locked(n) {
            Some(why)
        } else {
            recycle::kept(&t.path(n)).map(|no| no.why()).or_else(|| (n == 0).then(|| say("Not available for these items").into()))
        }
    }

    /// Puts it to what is collected; where that cannot be, it says why.
    fn collect(&mut self, n: NodeId, alone: bool, cx: &mut Context<Self>) {
        self.over = None;
        let Some(t) = self.tree.clone() else { return };
        let name = self.name_of(n, alone);
        if let Some(why) = self.why_not_collect(n) {
            self.over = Some(Over::Problem(Said::new(Tone::Warning, say("Collect for the Recycle Bin"), why).about([self.row_of(&t, n)])));
        } else {
            let files = match self.model.pile(n, alone) {
                Some(p) => p.files.iter().filter(|&&f| !self.lock.goes(f)).map(|&f| (f, t.total(f, &self.model.totals).size)).collect(),
                // (with what the filter hides in it: the question says so before anything goes)
                None => vec![(n, t.total(n, &self.model.totals).size + self.hidden_in(n).map_or(0, |h| h.1))],
            };
            self.basket.add(&t, basket::Item { name, files });
        }
        cx.notify();
    }

    /// It was let go somewhere else than on the strip: nothing, or the click it was meant as.
    fn let_go(&mut self, c: &Carried, at: Point<Pixels>, cx: &mut Context<Self>) {
        let was_click = self.carrying.take().is_some_and(|from| (at - from).magnitude() < STEADY);
        if was_click && self.age.takes_clicks() {
            if c.in_list {
                self.pick(c.node, c.alone, cx);
            } else if !(self.hover_map && (self.show_in_copies(c.node, cx) || self.show_in_older(c.node, cx))) {
                self.reveal(c.node, c.alone, cx);
            }
        }
        cx.notify();
    }

    /// Looks whether the bin takes all that was collected, and then asks once.
    fn ask_delete_basket(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.may_delete()) else { return };
        self.basket.drop_gone(&t);
        if self.basket.is_empty() {
            self.over = None;
            return cx.notify();
        }
        if let Some((n, (files, size))) = self.basket.entries().find_map(|n| Some((n, self.hidden_in(n)?))) {
            self.over = Some(Over::Hidden(n, files, size));
            return cx.notify();
        }
        self.over = Some(Over::CheckBasket);
        let (nodes, asked, before) = (self.basket.entries().collect::<Vec<_>>(), self.age.now(), self.before());
        let items_each: Vec<usize> = self.basket.items.iter().map(|i| i.files.len()).collect();
        let items: Vec<(String, usize)> = self.basket.items.iter().map(|i| (i.name.clone(), i.files.len())).collect();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let files: Vec<_> = nodes.iter().map(|&n| Asked::of(&t, n)).collect();
                match recycle::check_all(&files, &before()) {
                    Ok(c) => {
                        let files: Vec<_> = nodes.into_iter().zip(c).collect();
                        let mut from = 0;
                        let rows = items.into_iter().map(|(name, n)| {
                            let of = &files[from..from + n];
                            from += n;
                            let first = plain_row(&t, of[0].0);
                            ask::Row { icon: if n > 1 { I::Files } else { first.icon }, name: name.into(), note: text::size(of.iter().map(|f| f.1.size).sum()).into(), under: first.under, node: Some((of[0].0, n == 1)) }
                        }).collect();
                        Ok(GoingBasket { rows: Arc::new(rows), files, each: items_each })
                    }
                    Err((i, no)) => Err((nodes[i], no)),
                }
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::CheckBasket)) {
                    v.over = Some(match r {
                        Ok(g) => Over::DeleteBasket(Rc::new(g)),
                        Err((n, no)) => v.refused(n, &no, say("Take out at least {more}.")),
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    /// These went to the bin: they leave the tree, the map and the lists.
    /// `t`: the scan shown.
    fn take_away(&mut self, t: &Tree, gone: &[NodeId], cx: &mut Context<Self>) {
        if gone.is_empty() {
            return;
        }
        let begun = std::time::Instant::now();
        // (what was shown or chosen can have lain in a folder that went; asked before the tree forgets where that was)
        let all: HashSet<NodeId> = gone.iter().copied().collect();
        let is_gone = |n: NodeId| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| all.contains(&n));
        if let Some(up) = std::iter::successors(Some(self.view), |&n| t.parent(n)).filter(|n| all.contains(n)).last() {
            (self.view, self.loose) = (t.parent(up).unwrap_or(0), None);
        }
        self.history.retain(|&h| !is_gone(h.0));
        self.selected = self.selected.filter(|&n| !is_gone(n));
        self.looked_at = self.looked_at.filter(|x| !is_gone(x.0));
        (self.hover, self.over_group) = (None, None);
        gone.iter().for_each(|&n| t.forget(n));
        let place = self.place_in_list();
        self.copies.drop_gone(t);
        self.basket.drop_gone(t);
        self.older.drop_gone(t);
        self.lay_older();
        self.stay_in_list(place);
        self.ask(cx);
        self.only_gone = true;
        crate::flow::note_step(begun, || format!("{} left, last answer {:.0} ms", gone.len(), self.answer_took.as_secs_f64() * 1000.));
        cx.notify();
    }

    /// The list on the right, and from the line under the pointer on (else the first in sight) what each line is about.
    fn place_in_list(&self) -> Option<(usize, Vec<(bool, Vec<NodeId>)>)> {
        let (list, lines) = match self.tab {
            Tab::Older => (&self.older_list, self.older.lines.len()),
            Tab::Copies => (&self.copies_list, self.copies.lines.len()),
            _ => return None,
        };
        let list = list.0.borrow().base_handle.clone();
        let (at, bounds) = (-f32::from(list.offset().y), list.bounds());
        let under = if bounds.contains(&self.hand.at()) { f32::from(self.hand.at().y - bounds.top()) } else { 0. };
        let first = ((at + under) / f32::from(self.px(ROW))).max(0.) as usize;
        Some((first, (first..lines.min(first + 400)).map(|i| self.line_is(i)).collect()))
    }

    /// Whether a line is that of a group, and the entries it is about.
    fn line_is(&self, at: usize) -> (bool, Vec<NodeId>) {
        let of_versions = |g: usize| self.older.group(g).into_iter().flat_map(|g| &g.versions).filter_map(|v| v.ids.first().copied()).collect();
        let of_copies = |g: usize| self.copies.found().and_then(|f| f.groups.get(g)).into_iter().flat_map(|g| &g.files).map(|c| c.node).collect();
        match self.tab {
            Tab::Older => match self.older.lines.get(at) {
                Some(&older::Line::Head(g)) => (true, of_versions(g)),
                Some(older::Line::Version(..)) => (false, self.entry_at(at).map(|x| x.0).into_iter().collect()),
                _ => (false, Vec::new()),
            },
            _ => match self.copies.lines.get(at) {
                Some(&Line::Head(g)) => (true, of_copies(g)),
                Some(Line::File(..)) => (false, self.entry_at(at).map(|x| x.0).into_iter().collect()),
                None => (false, Vec::new()),
            },
        }
    }

    /// Lines went: the first of those from before that is still there stays where it was, so that the list does not run away under the pointer.
    fn stay_in_list(&mut self, before: Option<(usize, Vec<(bool, Vec<NodeId>)>)>) {
        let Some((first, was)) = before else { return };
        let lines = if self.tab == Tab::Older { self.older.lines.len() } else { self.copies.lines.len() };
        let now: HashMap<(bool, NodeId), usize> = (0..lines.min(first + 400)).flat_map(|i| {
            let (head, of) = self.line_is(i);
            of.into_iter().map(move |n| ((head, n), i))
        }).collect();
        let Some((at, i)) = was.iter().enumerate().find_map(|(k, (head, of))| Some((first + k, *of.iter().find_map(|&n| now.get(&(*head, n)))?))) else { return };
        // (lines above it can only have gone)
        let up = at.saturating_sub(i);
        let list = if self.tab == Tab::Older { &self.older_list } else { &self.copies_list }.0.borrow().base_handle.clone();
        let is = list.offset();
        list.set_offset(gpui::point(is.x, (is.y + self.px(ROW) * up as f32).min(px(0.))));
    }

    fn delete(&mut self, n: NodeId, what: &Checked, cx: &mut Context<Self>) {
        if !self.can_delete(n) {
            return;
        }
        // (the filter can have changed under the question)
        if let Some((files, size)) = self.hidden_in(n) {
            self.over = Some(Over::Hidden(n, files, size));
            return cx.notify();
        }
        self.send_off(queue::What::Each(vec![(n, what.clone())]), cx);
    }

    // ---- files with the same content

    /// `afresh`: also what this scan's searches have read already is read again.
    fn find_copies(&mut self, afresh: bool, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none()) else { return };
        self.copies.search(tree, self.copies.folder_or(self.view, afresh), (self.settings.copies_from as u64) << 20, afresh);
        self.copies_list.scroll_to_item(0, ScrollStrategy::Top);
        self.follow_search(cx);
        cx.notify();
    }

    /// Takes what the search finds, once it has ended.
    fn follow_search(&mut self, cx: &mut Context<Self>) {
        let number = self.number;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let ended = this.update(cx, |v, cx| {
                    cx.notify();
                    if v.number != number {
                        return true;
                    }
                    let ended = v.copies.look();
                    if ended {
                        // (what went to the bin while it read)
                        if let Some(t) = v.tree.clone() {
                            v.copies.drop_gone(&t);
                        }
                        v.spare_again();
                        v.seek_again(false, cx);
                        v.sift_copies();
                    }
                    if ended && v.copies.found().is_none_or(|f| f.cancelled) {
                        v.copies.note = Some(say("The search was stopped.").into());
                    }
                    ended
                });
                if ended.unwrap_or(true) {
                    return;
                }
            }
        }).detach();
    }

    /// The searches of a scan that was put away went on: their answers are waited for again.
    fn follow_searches(&mut self, cx: &mut Context<Self>) {
        if matches!(self.copies.state, copies::State::Searching(..)) {
            self.follow_search(cx);
        }
        if matches!(self.copies.parts, copies::Parts::Searching(_)) {
            self.follow_parts(cx);
        }
    }

    /// Lists the parts of programs too, which are read for it the first time, or folds them.
    fn toggle_parts(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none() && self.age.takes_clicks()) else { return };
        self.copies.note = None;
        // (the lines are others from here on, also for a box ticked with Shift)
        (self.anchor, self.over_group) = (None, None);
        cx.notify();
        if self.copies.toggle_parts(tree) { self.follow_parts(cx) } else { self.show_parts() }
    }

    fn follow_parts(&mut self, cx: &mut Context<Self>) {
        let number = self.number;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let ended = this.update(cx, |v, cx| {
                    cx.notify();
                    let ended = v.number != number || v.copies.look_at_parts();
                    if ended && v.number == number {
                        if let Some(t) = v.tree.clone() {
                            v.copies.drop_gone(&t);
                        }
                        v.spare_again();
                        v.seek_again(false, cx);
                        v.sift_copies();
                        v.show_parts();
                    }
                    ended
                });
                if ended.unwrap_or(true) {
                    return;
                }
            }
        }).detach();
    }

    fn show_parts(&mut self) {
        if let Some(line) = self.copies.first_part() {
            self.copies_list.scroll_to_item(line, ScrollStrategy::Top);
        }
    }

    /// The duplicates are in sight, found: the tree says too where they are.
    fn shows_copies(&self) -> bool {
        self.tab == Tab::Copies && self.copies.found().is_some()
    }

    /// How much of the window the tree has, the same in every view: until its edge is dragged room for all its columns, as long as that
    /// leaves the larger part to the rest.
    fn split(&self) -> f32 {
        if self.settings.split > 0. { self.tree_edge(self.settings.split * self.wide) } else { (800. * self.look.text / self.wide.max(1.)).clamp(0.2, 0.44) }
    }

    /// The tree's part of the window when it is dragged to be `at` wide: its names stay readable, and the tabs beside it whole.
    fn tree_edge(&self, at: f32) -> f32 {
        edge_at(at, self.wide, 200. * self.look.text, 420. * self.look.text)
    }

    /// The width of the list beside the map, in the space that both have.
    fn list_wide(&self, room: f32) -> f32 {
        match self.settings.list_part {
            p if p > 0. => room * edge_at(p * room, room, 260. * self.look.text, 260. * self.look.text),
            _ => (room * 0.46).min(430. * self.look.text),
        }
    }

    /// An edge that is dragged; a double click puts it back to where it stands by itself.
    fn edge(&self, edge: Edge, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let l = &self.look;
        let bar = div().id(match edge { Edge::Tree => "edge-tree", Edge::List => "edge-list", Edge::Map => "edge-map" }).flex_shrink_0().hover(|s| s.bg(l.accent.opacity(0.5)));
        let line = div().bg(l.divider);
        let bar = match edge {
            Edge::Map => bar.h(px(5.)).w_full().cursor_row_resize().child(line.h(px(1.)).w_full()),
            _ => bar.w(px(5.)).h_full().cursor_col_resize().child(line.w(px(1.)).h_full()),
        };
        bar.on_drag(edge, |_, _, _, cx| cx.new(|_| Nothing)).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
            if e.click_count() == 2 {
                v.set_edge(edge, 0., cx);
                v.save(cx);
            }
        }))
    }

    fn set_edge(&mut self, edge: Edge, part: f32, cx: &mut Context<Self>) {
        let s = &mut self.settings;
        *match edge { Edge::Tree => &mut s.split, Edge::List => &mut s.list_part, Edge::Map => &mut s.map_part } = part;
        cx.notify();
    }

    fn spots(&self, tree: &Tree) -> Rc<Spots> {
        let mut now = self.spots.borrow_mut();
        now.take_if(|s| !s.is_of(&self.model, &self.copies));
        now.get_or_insert_with(|| Rc::new(Spots::new(tree, &self.model, &self.copies))).clone()
    }

    fn about(&self, tree: &Tree) -> Rc<About> {
        let mark = self.settings.mark;
        let mut now = self.about.borrow_mut();
        now.take_if(|a| !Rc::ptr_eq(&a.model, &self.model) || a.mark != mark);
        now.get_or_insert_with(|| {
            let tiles = &self.model.tiles;
            let framed = tiles.iter().any(|t| paint::is_framed(t, tree, &self.model, &self.settings));
            let rows = self.model.rows.iter().filter(|r| !r.files).map(|r| r.node).collect();
            Rc::new(About { model: self.model.clone(), mark, framed, rows, at: tiles.iter().enumerate().map(|(i, t)| (t.key(), i)).collect() })
        }).clone()
    }

    /// From an entry outwards: itself, the numbered files it is one of, the folder around them, and so on.
    fn outwards<'a>(&'a self, tree: &'a Tree, n: NodeId) -> impl Iterator<Item = NodeId> + 'a {
        std::iter::successors(Some(n), |&n| self.model.totals.piles().around(tree, n).or_else(|| tree.parent(n)))
    }

    /// The row of the tree that stands for what is under the pointer: its own, or that of the nearest folder around it that has one. Nothing
    /// is opened or scrolled for it.
    fn lit_row(&self) -> Option<NodeId> {
        // (after an arrow also that of what it chose, until the tree is open down to it)
        let (tree, n) = (self.tree.as_ref()?, self.hovered().or(self.selected.filter(|_| self.hand.by_keys()))?);
        let about = self.about(tree);
        self.outwards(tree, n).find(|n| about.rows.contains(n))
    }

    /// What is under the pointer, unless the keys were used after it.
    fn hovered(&self) -> Option<NodeId> {
        self.hand.points(self.hover)
    }

    /// A row is lit under the pointer; while the keys are used it is not, wherever that rests.
    fn lights_up<E: InteractiveElement + FluentBuilder>(&self, row: E) -> E {
        let c = self.look.hover;
        row.when(!self.hand.by_keys(), |d| d.hover(|s| s.bg(c)))
    }

    /// The same for the words beside the pointer.
    fn tells(&self, row: Stateful<Div>, words: String) -> Stateful<Div> {
        row.when(!self.hand.by_keys(), |d| d.tooltip(Self::tip(words)))
    }

    /// The tile with the frame of the pointer: with the pointer in the tree or in a list that of the entry, or the nearest one around it.
    fn lit_tile(&self, tree: &Tree) -> Option<map::Key> {
        let n = self.hovered()?;
        if self.hover_map {
            return Some((n, self.hover_rest));
        }
        self.tile_of(tree, n)
    }

    /// The tile of an entry, or the nearest one around it.
    fn tile_of(&self, tree: &Tree, n: NodeId) -> Option<map::Key> {
        let about = self.about(tree);
        let is_there = |k: &map::Key| about.at.contains_key(k);
        // (too small for a tile of its own, it is among the small things of the folder around it)
        self.outwards(tree, n).take_while(|&f| f != self.view).find_map(|f| Some((f, false)).filter(is_there).or_else(|| Some((tree.parent(f)?, true)).filter(is_there)))
    }

    /// The tiles of the files directly in a folder, which have one row in the tree together: their own and the block of the small ones; the
    /// folder's when it is too small to show any.
    fn tiles_of_files(&self, tree: &Tree, folder: NodeId) -> Vec<map::Rect> {
        let is_one = |t: &map::Tile| match t.what {
            What::Folder { .. } => false,
            What::Rest { .. } => t.node == folder,
            _ => tree.parent(t.node) == Some(folder) && !tree.is_dir(t.node),
        };
        let own: Vec<map::Rect> = self.model.tiles.iter().filter(|t| is_one(t)).map(|t| t.rect).collect();
        if !own.is_empty() {
            return own;
        }
        self.tile_of(tree, folder).and_then(|k| self.about(tree).at.get(&k).copied()).and_then(|i| self.model.tiles.get(i)).map(|t| t.rect).into_iter().collect()
    }

    /// How the map shows what is marked, or the copies of the list while none of them is; `None` where nothing stands out.
    fn on_map(&self, tree: &Tree, whole: Option<Rc<HashSet<NodeId>>>) -> Option<Marked> {
        let whole = whole?;
        let mut now = self.aged.borrow_mut();
        now.take_if(|a| !Rc::ptr_eq(&a.model, &self.model) || !Rc::ptr_eq(&a.marked.whole, &whole));
        // (one that holds something marked is shown as marked: nothing that is may be missing on the map)
        let held = || Rc::new(whole.iter().filter_map(|&n| self.tile_of(tree, n)).collect());
        let framed = self.has_marks_here();
        let marked = now.get_or_insert_with(|| Rc::new(Aged { model: self.model.clone(), marked: Marked { held: held(), whole: whole.clone(), framed } })).marked.clone();
        Some(Marked { framed, ..marked })
    }

    /// What is under the pointer and all around it: a line of the list that is one of these is lit.
    fn lit_lines(&self) -> Vec<NodeId> {
        self.tree.as_ref().zip(self.hovered()).map_or_else(Vec::new, |(tree, n)| self.outwards(tree, n).collect())
    }

    fn is_lit_line(&self, tree: &Tree, lit: &[NodeId], n: NodeId) -> bool {
        !lit.is_empty() && (lit.contains(&n) || self.model.totals.piles().around(tree, n).is_some_and(|n| lit.contains(&n)))
    }

    /// After a key nothing counts as pointed at until the pointer moves, and a held key is pressed again and again: with Space held
    /// the preview would lose what the pointer rests on. So for Space it still counts.
    fn hover_mode(&self) -> HoverListenerMode {
        if self.by_space && !self.hand.by_keys() { HoverListenerMode::InputModalityIndependent } else { HoverListenerMode::InputModalityAware }
    }

    /// The pointer comes to a row of the tree or a line of the list, or leaves it.
    fn point_at(&mut self, n: NodeId, alone: bool, on: bool, cx: &mut Context<Self>) {
        // (the next one may say so before this one is left)
        let is_here = !self.hover_map && self.hover == Some(n);
        if if on { is_here && self.hover_alone == alone } else { !is_here } {
            return;
        }
        (self.hover, self.hover_alone, self.hover_map, self.hover_rest) = (on.then_some(n), alone, false, false);
        cx.notify();
    }

    /// The group that stands out on the map: of the tile, the row or the line under the pointer, else of what is chosen.
    fn lit_group(&self) -> Option<usize> {
        let pointed = self.hovered().filter(|_| !(self.hover_map && self.hover_rest)).and_then(|n| self.copies.group_of(n));
        pointed.or(self.hand.points(self.over_group).map(|o| o.1)).or_else(|| self.copies.group_of(self.selected?))
    }

    /// The group of versions that what is under the pointer on the map or in the tree lies in.
    fn pointed_versions(&self) -> Option<usize> {
        let n = self.hovered().filter(|_| self.tab == Tab::Older && !(self.hover_map && self.hover_rest))?;
        self.outwards(self.tree.as_ref()?, n).find_map(|n| self.older.group_of(n))
    }

    /// The same for the older versions: the group of the tile is unfolded and chosen.
    fn show_in_older(&mut self, n: NodeId, cx: &mut Context<Self>) -> bool {
        let group = |v: &Self| v.outwards(v.tree.as_ref()?, n).find_map(|n| v.older.group_of(n));
        let Some(line) = (self.tab == Tab::Older && self.age.takes_clicks()).then(|| group(self)).flatten().and_then(|g| self.older.show(g)) else { return false };
        self.anchor = None;
        self.pick(n, true, cx);
        self.older_list.scroll_to_item(line, ScrollStrategy::Center);
        true
    }

    /// A tile chosen on the map beside the list of copies: the list goes there. False when it is none of them.
    fn show_in_copies(&mut self, n: NodeId, cx: &mut Context<Self>) -> bool {
        let Some(line) = (self.tab == Tab::Copies && self.age.takes_clicks()).then(|| self.copies.show(n)).flatten() else { return false };
        self.anchor = None;
        self.pick(n, true, cx);
        self.copies_list.scroll_to_item(line, ScrollStrategy::Center);
        true
    }

    /// The box in a line of the list shown; `None` where there is none.
    fn tick_at(&self, at: usize) -> Option<Ticked> {
        match self.tab {
            Tab::Older => match *self.older.lines.get(at)? {
                older::Line::Version(g, v) if !self.older.is_kept(g, v) && !self.older.is_going(g, v) => Some(self.older.is_marked(g, v).into()),
                older::Line::Head(g) => self.older.ticked(g, self.settings.keep_newest as usize),
                _ => None,
            },
            Tab::Copies => match *self.copies.lines.get(at)? {
                Line::File(g, i) => self.copies.found()?.groups.get(g)?.files.get(i).filter(|c| !c.stays() && !self.copies.is_going(c)).map(|c| self.copies.is_marked(c).into()),
                Line::Head(g) => self.copies.ticked(g),
            },
            _ => None,
        }
    }

    fn set_tick(&mut self, at: usize, on: bool) {
        if self.tick_at(at).is_none_or(|is| is == on.into()) {
            return;
        }
        if self.tab == Tab::Older {
            self.older.note = None;
            match self.older.lines.get(at) {
                Some(&older::Line::Version(g, v)) => if !self.older.set(g, v, on) {
                    self.older.note = Some(say("One version of each stays: the last one can't be ticked.").into());
                },
                Some(&older::Line::Head(g)) => self.older.set_group(g, self.settings.keep_newest as usize, on),
                _ => {}
            }
        } else {
            self.copies.note = None;
            match self.copies.lines.get(at) {
                Some(&Line::File(g, i)) => if !self.copies.set(g, i, on) {
                    self.copies.note = Some(say("One copy of each file stays: the last one can't be ticked.").into());
                },
                Some(&Line::Head(g)) => self.copies.set_group(g, on),
                None => {}
            }
        }
    }

    fn is_newest_version(&self, at: usize) -> bool {
        self.tab == Tab::Older && matches!(self.older.lines.get(at), Some(&older::Line::Version(g, v)) if self.older.is_newest(g, v))
    }

    /// The group of a line, whether it is the group's own line, and whether its files are listed below it.
    fn group_at(&self, at: usize) -> Option<(usize, bool, bool)> {
        match self.tab {
            Tab::Older => match *self.older.lines.get(at)? {
                older::Line::Head(g) => Some((g, true, self.older.is_open(g))),
                older::Line::Version(g, _) => Some((g, false, true)),
                _ => None,
            },
            Tab::Copies => match *self.copies.lines.get(at)? {
                Line::Head(g) => Some((g, true, self.copies.is_open(g))),
                Line::File(g, _) => Some((g, false, true)),
            },
            _ => None,
        }
    }

    /// Whether a box between others that are marked is passed over. Those of an unfolded group are meant one by one, or by the group's own
    /// box when it began at such a one; and nothing is marked on the way where something does not fit.
    fn is_passed_over(&self, from: usize, at: usize) -> bool {
        let (Some((start, by_groups, _)), Some((g, head, open))) = (self.group_at(from), self.group_at(at)) else { return true };
        let doubtful = self.tab == Tab::Older && self.older.group(g).is_some_and(|g| g.is_doubtful());
        head != by_groups && open || doubtful && g != start
    }

    /// The same for a box that was drawn over, or lies between two pressed with Shift; `from`: the box it began at. More than one box is
    /// meant now, so a newest version that it began at loses its mark again.
    fn sweep_over(&mut self, from: usize, at: usize, on: bool) {
        if on && from != at && self.is_newest_version(from) {
            self.set_tick(from, false);
        }
        if !(on && (self.is_newest_version(at) || self.is_passed_over(from, at))) {
            self.set_tick(at, on);
        }
    }

    /// A box is pressed. With Shift all from the one pressed before get its mark; drawn on over others, they get this one's.
    fn press_tick(&mut self, at: usize, range: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(is) = self.tick_at(at).filter(|_| self.age.takes_clicks()) else { return };
        // (what is only marked in part is marked whole first)
        let on = is != Ticked::All;
        match self.anchor.filter(|_| range) {
            Some((from, on)) => (from.min(at)..=from.max(at)).for_each(|i| self.sweep_over(from, i, on)),
            None => {
                self.tick_line(at, is);
                self.sweep = Some(Sweep { on, last: at });
                self.sweep_on(window, cx);
            }
        }
        // (so that Space shows it)
        if let Some((n, alone)) = self.entry_at(at) {
            self.pick(n, alone, cx);
        }
        cx.notify();
    }

    /// The box of one line alone, which is `is` now.
    fn tick_line(&mut self, at: usize, is: Ticked) {
        let on = is != Ticked::All;
        // (only a box pressed by itself changes places with another one, and only among copies: of versions it would let the newest go)
        if let Some(&Line::File(g, i)) = self.copies.lines.get(at).filter(|_| on && self.tab == Tab::Copies) {
            self.copies.note = None;
            self.copies.press(g, i);
        }
        self.set_tick(at, on);
        self.anchor = Some((at, on));
    }

    /// A line of the list is clicked, `at` its place. With Shift all from the one clicked before get a mark, those that may have one.
    fn press_line(&mut self, at: usize, n: NodeId, alone: bool, e: &ClickEvent, cx: &mut Context<Self>) {
        match self.anchor.filter(|_| e.modifiers().shift && !self.admin && self.age.takes_clicks()) {
            Some((from, _)) => {
                (from.min(at)..=from.max(at)).for_each(|i| self.sweep_over(from, i, true));
                cx.notify();
            }
            None => {
                self.anchor = Some((at, true));
                self.pick(n, alone, cx);
            }
        }
    }

    /// What a line of the list shown stands for: its file or version, and a group's own line for the first one in it, the newest.
    fn entry_at(&self, at: usize) -> Option<(NodeId, bool)> {
        match self.tab {
            Tab::Older => {
                let (g, v) = match *self.older.lines.get(at)? {
                    older::Line::Head(g) => (g, 0),
                    older::Line::Version(g, v) => (g, v),
                    older::Line::Inside(g, v, k) => {
                        let ids = &self.older.contents(g, v)?.largest.get(k)?.ids;
                        return Some((*ids.first()?, ids.len() == 1));
                    }
                    _ => return None,
                };
                let ids = &self.older.group(g)?.versions.get(v)?.ids;
                Some((*ids.first()?, ids.len() == 1))
            }
            Tab::Copies => {
                let files = |g: usize| Some(&self.copies.found()?.groups.get(g)?.files);
                Some((match *self.copies.lines.get(at)? { Line::Head(g) => files(g)?.iter().max_by_key(|c| c.written)?.node, Line::File(g, i) => files(g)?.get(i)?.node }, true))
            }
            _ => None,
        }
    }

    /// While the button is held: the boxes of all lines up to the one at the pointer, wherever beside the box it is and however fast it
    /// came there; at the list's edge the list goes on by itself.
    fn sweep_on(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let goes_on = this.update_in(cx, |v, window, cx| {
                    v.sweep_to(window.mouse_position().y, true, cx);
                    v.sweep.is_some()
                });
                if !matches!(goes_on, Ok(true)) {
                    return;
                }
            }
        }).detach();
    }

    fn sweep_to(&mut self, y: Pixels, scrolls: bool, cx: &mut Context<Self>) {
        let (Some(Sweep { on, last }), Some((from, _))) = (self.sweep, self.anchor) else { return };
        let (list, lines) = if self.tab == Tab::Older { (&self.older_list, self.older.lines.len()) } else { (&self.copies_list, self.copies.lines.len()) };
        let list = list.0.borrow().base_handle.clone();
        let (bounds, row) = (list.bounds(), f32::from(self.px(ROW)));
        let (y, high) = (f32::from(y - bounds.top()), f32::from(bounds.size.height));
        // (a press on the last line in sight is no wish to go on)
        let step = if last == from && y >= 0. && y <= high { 0. } else { edge_step(y, high, row) };
        if scrolls && step != 0. {
            let now = list.offset();
            list.set_offset(gpui::point(now.x, (now.y - px(step)).clamp(-list.max_offset().y, px(0.))));
            cx.notify();
        }
        let at = ((y.clamp(0., (high - 1.).max(0.)) - f32::from(list.offset().y)) / row).max(0.) as usize;
        let at = at.min(lines.saturating_sub(1));
        if at != last {
            (last.min(at)..=last.max(at)).for_each(|i| self.sweep_over(from, i, on));
            self.sweep = Some(Sweep { on, last: at });
            cx.notify();
        }
    }

    /// The button is let go, wherever that is.
    fn sweep_ends(&mut self, y: Pixels, cx: &mut Context<Self>) {
        self.sweep_to(y, false, cx);
        self.sweep = None;
    }

    /// The box of a group; an empty place where the group has to be looked at first.
    fn group_tick(&self, id: &'static str, at: usize, needed: bool, cx: &Context<Self>) -> Stateful<Div> {
        match self.tick_at(at) {
            Some(is) => self.tick(id, at, None, is, cx),
            None if self.group_at(at).is_some_and(|(g, ..)| if self.tab == Tab::Older { self.older.some_go(g) } else { self.copies.some_go(g) }) => self.going_sign(id, at),
            None if needed => self.tick(id, at, Some(self::needed), Ticked::No, cx),
            None => div().id((id, at)).size(self.px(17.)).flex_shrink_0(),
        }
    }

    /// How far in the lines of an unfolded group begin: under the icon of its own line, not under its box.
    fn inset(&self) -> Pixels {
        if self.admin { px(14.) } else { px(22.) + self.px(17.) }
    }

    /// The same for what is in a version that is a folder: under that version's name.
    fn inset_inside(&self) -> Pixels {
        if self.admin { self.inset() + px(8.) } else { self.inset() + px(8.) + self.px(17.) }
    }

    /// Lists the largest files of a version that is a folder, or folds it; its group is unfolded for it.
    fn unfold_version(&mut self, g: usize, i: usize, on: bool, cx: &mut Context<Self>) {
        if !self.age.takes_clicks() {
            return;
        }
        if !self.older.is_open(g) {
            self.older.open(g, true);
        }
        self.older.unfold(g, i, on);
        // (the lines below have other places now)
        (self.anchor, self.over_group) = (None, None);
        if let Some(at) = self.older.lines.iter().position(|l| *l == older::Line::Version(g, i)) {
            let last = self.older.lines[at + 1..].iter().take_while(|l| matches!(l, older::Line::Inside(..) | older::Line::More(..))).count();
            // (the last of its lines first, then its own: both are seen where there is room for them)
            self.older_list.scroll_to_item(if on { at + last } else { at }, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// The box at the start of a line.
    fn tick(&self, id: &'static str, at: usize, stays: Option<fn() -> &'static str>, is: Ticked, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let tick = div().id((id, at)).size(self.px(17.)).flex_shrink_0().flex().items_center().justify_center();
        if let Some(why) = stays {
            return tick.child(Icon::new(I::Lock).size(self.px(14.)).text_color(l.ink3)).tooltip(Self::tip(why()));
        }
        let on = is != Ticked::No;
        let sign = if is == Ticked::Part { I::Minus } else { I::Check };
        tick.rounded(px(4.)).border_1().border_color(if on { l.accent } else { l.ink3 }).when(on, |d| d.bg(l.accent).child(Icon::new(sign).size(self.px(12.)).text_color(l.on_accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                // (that press would have given the window the keyboard: Space is not to end up in the filter)
                window.focus(&v.focus, cx);
                (v.typing, v.seeking) = (false, false);
                v.press_tick(at, e.modifiers.shift, window, cx);
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    // ---- older versions

    /// Something is being chosen in the list of older versions: it must not change by itself meanwhile.
    fn is_choosing_older(&self) -> bool {
        self.tab == Tab::Older || self.older.has_marks()
    }

    /// Searches the scan for them, off the interface thread. What was marked stays so where it is still there.
    fn find_older(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none()) else { return };
        self.older_asked += 1;
        let before = self.older_before.as_ref().map(|b| b.0.clone());
        let (number, asked, sought, named) = (self.older_asked, self.age.now(), self.sought.clone(), self.folders.synced.clone());
        let words = crate::folders::Words::of(&sought);
        cx.spawn(async move |this, cx| {
            let (here, found, hits, back) = cx.background_spawn(async move {
                let here = Here::of(&tree, cloud::folders(&named));
                let found = older::search(&tree, &here);
                let hits = words.map(|w| w.find(&tree, &older::things(&found)));
                let back = before.map(|b| b.wait().find(&tree, &found));
                (here, found, hits, back)
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.older_asked == number && v.age.takes_answer(asked) {
                    (v.synced, v.cloud_asked) = (Rc::new(here), RefCell::default());
                    v.older.take(found);
                    v.spare_again();
                    // (it was looked through at once: the list does not show all of it for a moment. With other words in the field meanwhile, anew)
                    if v.sought == sought { v.older.aim(hits.map(Rc::new)) } else { v.seek_again(false, cx) }
                    v.lay_older();
                    v.older_back = back;
                    v.older_comes_back();
                    cx.notify();
                }
            });
        }).detach();
    }

    /// After "Scan again" the marks, the unfolded groups and the place in the list are there again. (Once the numbers of the whole scan are
    /// worked out: with a filter what is not listed loses its mark.)
    fn older_comes_back(&mut self) {
        if self.asking || self.again || self.scan.is_some() {
            return;
        }
        let Some(back) = self.older_back.take() else { return };
        let (before, now) = (self.older.take_back(back), self.settings.keep_newest as usize);
        self.lay_older();
        if before != now {
            self.older.mark_again(now);
        }
        if let Some((_, at)) = self.older_before.take() {
            self.older_list.0.borrow().base_handle.set_offset(at);
        }
    }

    /// Lists those in the folder shown; with a filter the groups with something that passes, whole.
    fn lay_older(&mut self) {
        let Some(t) = self.tree.clone() else { return };
        let (m, view) = (self.model.clone(), self.view);
        let within = |n: NodeId| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| n == view);
        let lines = std::mem::take(&mut self.older.lines);
        self.older.lay(self.settings.keep_newest as usize, |g| within(g.folder) && g.versions.iter().flat_map(|v| &v.ids).any(|&n| m.totals.shows(&t, n)));
        if self.older.lines != lines {
            // (the line it stands for is another one now)
            (self.anchor, self.sweep) = (None, None);
        }
    }

    /// The marks follow the number ([`Older::mark_again`]); with none it only changes what is listed.
    fn keep_newest(&mut self, n: u32, cx: &mut Context<Self>) {
        self.set(|s| s.keep_newest = n, cx);
        self.lay_older();
        self.older.mark_again(n as usize);
        self.older.note = None;
        cx.notify();
    }

    /// Something from the menu of a group.
    fn group_do(&mut self, what: GroupDo, group: usize, cx: &mut Context<Self>) {
        self.over = None;
        let keep = self.settings.keep_newest as usize;
        match (self.tab == Tab::Older, what) {
            (true, GroupDo::Only) => self.older.mark_only(group, keep),
            (true, GroupDo::NoneBelow) => self.older.unmark_from(group),
            (true, GroupDo::All) => self.mark_older(cx),
            (true, GroupDo::None) => self.older.clear(),
            (true, GroupDo::Delete) => self.ask_delete_older(Some(group), cx),
            (false, GroupDo::Only) => self.copies.mark_only(group),
            (false, GroupDo::NoneBelow) => self.copies.unmark_from(group),
            (false, GroupDo::All) => self.mark_copies(self.copies.stay, cx),
            (false, GroupDo::None) => self.copies.clear(),
            (false, GroupDo::Delete) => self.ask_delete_copies(Some(group), cx),
        }
        cx.notify();
    }

    fn group_menu(&self, group: usize, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let (ticked, marked) = if self.tab == Tab::Older { (self.older.ticked(group, self.settings.keep_newest as usize), self.older.has_marks()) } else { (self.copies.ticked(group), self.copies.marked().0 > 0) };
        let line = |id: &'static str, icon: I, name: &'static str, what: GroupDo| self.reach(h_flex().id(id)).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
            .child(Icon::new(icon).size(self.px(16.)).text_color(l.ink2)).child(name).on_click(cx.listener(move |v, _, _, cx| v.group_do(what, group, cx)));
        self.panel().p(px(5.)).w(self.px(270.))
            .when(ticked.is_some(), |d| d.child(line("g-only", I::Check, say("Mark only this one"), GroupDo::Only)))
            .when(marked, |d| d.child(line("g-below", I::ArrowDown, say("Unmark this and all below"), GroupDo::NoneBelow)))
            .child(line("g-all", I::Check, say("Mark all"), GroupDo::All))
            .when(marked, |d| d.child(line("g-none", I::CircleX, say("Unmark all"), GroupDo::None)))
            .children(self.never_lines(&self.folders_of(group), cx))
            // (what is marked in this group, and nothing else: it marks nothing by itself)
            .when(recycle::DELETING, |d| d.child(div().my(px(4.)).h(px(1.)).bg(l.divider)).map(|d| {
                let of = if self.tab == Tab::Older { self.older.marked_in(group) } else { self.copies.marked_in(group) };
                match self.why_nothing().or_else(|| (of == 0).then(|| say("Select files first.").into())) {
                    None => d.child(line("g-del", I::Trash, say("Move to the Recycle Bin"), GroupDo::Delete)),
                    Some(why) => d.child(self.no_delete(why)),
                }
            }))
    }

    fn mark_older(&mut self, cx: &mut Context<Self>) {
        self.older.mark_all(self.settings.keep_newest as usize);
        self.older.note = None;
        cx.notify();
    }

    fn ask_delete_older(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.may_delete() && self.older.has_marks()) else { return };
        let mut going = self.older.to_move(&t, only);
        // (what is to be checked first; the versions of one group stay together)
        going.sort_by_key(|g| g.doubt.is_empty());
        if going.is_empty() {
            return;
        }
        // (a list shows them whole, but what the filter hides was not seen)
        for g in &going {
            let hidden = if g.is_dir { self.hidden_in(g.ids[0]) } else {
                let left: Vec<NodeId> = g.ids.iter().copied().filter(|&n| !self.model.totals.shows(&t, n)).collect();
                (!left.is_empty()).then(|| (left.len() as u64, left.iter().map(|&n| t.total(n, &self.model.totals).size).sum()))
            };
            if let Some((files, size)) = hidden {
                self.over = Some(Over::Hidden(g.ids[0], files, size));
                return cx.notify();
            }
        }
        self.over = Some(Over::CheckOlder);
        let (asked, before) = (self.age.now(), self.before());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let (mut ids, mut files, mut stay) = (Vec::new(), Vec::new(), Vec::new());
                // (the versions of one group stand together, and the same ones stay for all of them)
                for of in going.chunk_by(|a, b| Arc::ptr_eq(&a.stay, &b.stay)) {
                    let left: Vec<_> = of[0].stay.iter().map(|v| Arc::new(v.iter().map(|&n| Asked::of(&t, n)).collect::<Vec<_>>())).collect();
                    for g in of {
                        let s: copies::Stays = Arc::new(left.clone());
                        for &n in &g.ids {
                            ids.push(n);
                            files.push(Asked::of(&t, n));
                            stay.push(s.clone());
                        }
                    }
                }
                match recycle::check_all(&files, &before()) {
                    Ok(c) => {
                        let mut from = 0;
                        let rows: Vec<_> = going.iter().map(|g| {
                            let size = c[from..from + g.ids.len()].iter().map(|c| c.size).sum();
                            from += g.ids.len();
                            let icon = if g.ids.len() > 1 { I::Files } else { plain_row(&t, g.ids[0]).icon };
                            ask::Row { icon, name: g.name.replace(char::is_control, " ").into(), note: text::size(size).into(), under: g.doubt.replace(char::is_control, " ").into(), node: Some((g.ids[0], true)) }
                        }).collect();
                        Ok(GoingOlder { files: ids.into_iter().zip(c).collect(), stay, rows: Arc::new(rows), each: going.iter().map(|g| g.ids.len()).collect() })
                    }
                    Err((i, no)) => Err((ids[i], no)),
                }
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::CheckOlder)) {
                    v.over = Some(match r {
                        Ok(g) => Over::DeleteOlder(Rc::new(g)),
                        Err((n, no)) => {
                            // (the others can go without it; a full bin is none of its own fault, and neither is what all come to)
                            if no.is_its_own() {
                                v.older.unmark(n);
                            }
                            v.refused(n, &no, say("Unmark at least {more}."))
                        }
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn mark_copies(&mut self, stay: Stay, cx: &mut Context<Self>) {
        // (what is not marked needs a word, or the button seems to do nothing)
        let parts = self.copies.mark_all(stay);
        self.copies.note = (parts > 0).then(|| say("Not marked, because programs need them: {n}").replace("{n}", &text::count(parts)));
        cx.notify();
    }

    fn ask_delete_copies(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let (n, frees) = self.copies.marked_for(only);
        if n > 0 && self.may_delete() {
            // (in the list's order, and those of one group by their place in the scan)
            let nodes = self.copies.to_move(only).into_iter().flat_map(|(_, of)| {
                let mut of: Vec<_> = of.into_iter().collect();
                of.sort_unstable();
                of
            }).collect();
            self.over = Some(Over::DeleteCopies(n, frees, only, Rc::new(nodes)));
            cx.notify();
        }
    }

    fn move_copies(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        self.copies.note = None;
        self.send_off(queue::What::Copies(self.copies.to_move(only)), cx);
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        self.by_space = k.key == "space";
        // (what is carried goes nowhere)
        if k.key == "escape" && self.carrying.take().is_some() {
            cx.stop_active_drag(window);
            return cx.notify();
        }
        if k.key == "escape" && self.ask_menu.take().is_some() {
            return cx.notify();
        }
        // (Esc closes the preview first, also when this window has the keyboard)
        if k.key == "escape" && (self.over.is_none() || self.peek) && self.preview.shown().is_some() {
            self.preview.close();
            return cx.notify();
        }
        if k.key == "f" && k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && self.tree.is_some() && matches!(self.over, None | Some(Over::Filters)) {
            // (in "Clean up" first the field over the list that one looks at, and pressed again the one that is about everything)
            if self.has_seek_field() && !self.seeking {
                return self.go_to_seek_field(window, cx);
            }
            return self.field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all(window, cx);
            });
        }
        if k.key == "escape" && self.over.is_none() && self.leave_seek_field(window, cx) {
            return;
        }
        // (on the first screen it goes through the drives)
        if k.key == "tab" && !(gpui::Modifiers { shift: false, ..k.modifiers }).modified() && (self.over.is_some() || !self.is_first()) {
            return self.tab_key(k.modifiers.shift, window, cx);
        }
        // (what is typed in the field is none of the window's keys)
        if self.typing || self.seeking {
            match k.key.as_str() {
                "escape" | "f5" => {}
                "enter" | "down" => {
                    if matches!(self.over, Some(Over::Filters)) {
                        self.over = None;
                    }
                    window.focus(&self.focus, cx);
                    if k.key == "enter" {
                        return cx.notify();
                    }
                }
                _ => return,
            }
        }
        // (also while the settings are open, where most of them are changed; not under a question)
        if k.key == "z" && k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && matches!(self.over, None | Some(Over::Settings)) {
            return self.undo(cx);
        }
        if self.over.is_some() {
            if self.key_over(k, window, cx) {
                return;
            }
            match (k.key.as_str(), self.over.clone()) {
                ("escape", _) => return self.close_over(cx),
                (key, _) if !k.modifiers.modified() && self.scroll_question(key) => {
                    self.ask_menu = None;
                    return cx.notify();
                }
                ("space", Some(over)) if over.has_rows() && !e.is_held && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform => {
                    let was_closed = self.preview.shown().is_none();
                    self.look_at_row(cx);
                    if was_closed && self.preview.shown().is_some() {
                        self.wait_for_space(window, cx);
                    }
                    return;
                }
                // (not the Enter still held down from before it was asked)
                ("enter", Some(over)) if over.enter_closes() && !e.is_held => return self.close_over(cx),
                _ => return,
            }
        }
        if self.is_first() && self.first_key(e, cx) || self.key_on_button(k, window, cx) {
            return;
        }
        if matches!(k.key.as_str(), "up" | "down" | "left" | "right" | "enter" | "delete") {
            self.choose_looked_at(cx);
        }
        let at = self.selected.and_then(|n| self.model.rows.iter().position(|r| self.is_row_of(r, n)));
        let row = at.map(|i| self.model.rows[i]);
        let dir = |v: &Self, n| v.tree.as_ref().is_some_and(|t| t.is_dir(n));
        // (the arrow that opens a folder points the way the window is read)
        let key = match k.key.as_str() {
            "left" if gpui::layout_rtl() && !k.modifiers.alt => "right",
            "right" if gpui::layout_rtl() && !k.modifiers.alt => "left",
            key => key,
        };
        if matches!(key, "up" | "down" | "left" | "right") {
            self.keys_used();
        }
        // (a map is never turned around)
        if self.is_on_map() && matches!(key, "up" | "down" | "left" | "right") && !k.modifiers.modified() {
            return self.step_on_map(&k.key, cx);
        }
        match key {
            "f5" => return self.scan_again(cx),
            "escape" if self.typing || !self.wanted.is_empty() => return self.show_everything(window, cx),
            "backspace" => return self.leave_folder(false, cx),
            "left" if k.modifiers.alt => return self.leave_folder(false, cx),
            "up" if k.modifiers.alt => return self.leave_folder(true, cx),
            "space" if !e.is_held && k.modifiers.shift && k.modifiers.number_of_modifiers() == 1 => return self.mark_line(cx),
            // (with Ctrl too: that is how some have learnt it)
            "space" if !e.is_held && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform => {
                let was_closed = self.preview.shown().is_none();
                self.look_inside(true, cx);
                if was_closed && self.preview.shown().is_some() {
                    self.wait_for_space(window, cx);
                }
                return;
            }
            "down" | "up" if self.step_in_list(k.key == "down", cx) => return,
            "right" | "left" if self.fold_in_list(key == "right", cx) => return,
            "down" | "up" => {
                let first = (-f32::from(self.rows.0.borrow().base_handle.offset().y) / f32::from(self.px(ROW))).ceil().max(0.) as usize;
                // (what is marked can lie in a folder that is closed: then it goes on from that folder)
                let around = || {
                    let mut n = self.selected.filter(|_| at.is_none());
                    while let Some(id) = n {
                        if let Some(i) = self.model.rows.iter().position(|r| r.node == id && !r.files) {
                            return Some(i);
                        }
                        n = self.tree.as_ref().and_then(|t| self.model.totals.piles().around(t, id).or_else(|| t.parent(id)));
                    }
                    None
                };
                let Some(i) = around().or_else(|| model::step(&self.model.rows, at, k.key == "down", first)) else { return };
                let Some(r) = self.model.rows.get(i) else { return };
                let n = r.node;
                (self.selected, self.alone, self.in_list) = (Some(n), !r.pile, false);
                self.leave_group(n);
                self.rows.scroll_to_item(i, ScrollStrategy::Nearest);
            }
            "right" if row.is_some_and(|r| (r.pile || dir(self, r.node)) && !self.open.contains(&r.node)) => return row.iter().for_each(|r| self.toggle(r, cx)),
            "left" => match row {
                Some(r) if self.open.contains(&r.node) && (r.pile || dir(self, r.node)) => return self.toggle(&r, cx),
                Some(r) if r.node != self.view => {
                    let piles = self.model.totals.piles();
                    let first = self.tree.as_ref().and_then(|t| piles.around(t, r.node)).or_else(|| piles.of(r.node).filter(|_| !r.pile).map(|_| r.node));
                    return first.or_else(|| self.tree.as_ref()?.parent(r.node)).into_iter().for_each(|p| {
                        self.leave_group(p);
                        self.reveal(p, false, cx);
                    });
                }
                _ => return,
            },
            "enter" => return self.selected.into_iter().for_each(|n| self.enter(n, cx)),
            "delete" => match target(self.selected, self.at_head()) {
                Some(n) if recycle::DELETING => match self.why_not(n) {
                    None => return self.ask_delete(n, self.alone, cx),
                    Some(why) => {
                        let row = self.tree.as_ref().map(|t| self.row_of(t, n));
                        self.over = Some(Over::Problem(Said::new(Tone::Warning, say("Nothing was deleted."), why).about(row)));
                    }
                },
                _ => return,
            },
            _ => return,
        }
        cx.notify();
    }

    // ---- small parts

    fn px(&self, v: f32) -> Pixels {
        px(v * self.look.text)
    }

    /// A choice of a few, side by side.
    fn choice<T: Copy + PartialEq + 'static>(&self, id: &'static str, items: &[(T, impl Into<SharedString> + Clone)], now: T, set: fn(&mut Self, T, &mut Context<Self>), cx: &Context<Self>) -> Div {
        self.choice_but(id, items, now, None, set, cx)
    }

    /// The same, with one of them that cannot be chosen now, and why.
    fn choice_but<T: Copy + PartialEq + 'static>(&self, id: &'static str, items: &[(T, impl Into<SharedString> + Clone)], now: T, off: Option<(T, &'static str)>, set: fn(&mut Self, T, &mut Context<Self>), cx: &Context<Self>) -> Div {
        let l = &self.look;
        h_flex().flex_shrink_0().p(px(2.)).gap(px(2.)).rounded(px(7.)).bg(l.hover).border_1().border_color(l.divider).children(items.iter().enumerate().map(|(i, (v, name))| {
            let (v, on) = (*v, *v == now);
            let item = div().id((id, i)).px(px(10.)).h(self.px(24.)).flex().items_center().rounded(px(5.)).whitespace_nowrap().child(name.clone().into());
            if let Some((_, why)) = off.filter(|o| o.0 == v) {
                return item.text_color(l.ink3).tooltip(Self::tip(why));
            }
            self.reach(item).text_color(if on { l.ink } else { l.ink2 }).when(on, |d| d.bg(l.pressed)).when(!on, |d| d.hover(|s| s.bg(l.hover)))
                .on_click(cx.listener(move |v2, _, _, cx| set(v2, v, cx)))
        }))
    }

    fn button(&self, id: impl Into<gpui::ElementId>, icon: Option<I>, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
        let (l, name) = (&self.look, name.into());
        let ink = if on { l.ink } else { l.ink3 };
        h_flex().id(id).flex_shrink_0().h(self.px(30.)).px(px(if name.is_empty() { 7. } else { 10. })).gap(px(7.)).rounded(px(6.)).whitespace_nowrap().text_color(ink)
            .when(on, |d| d.hover(|s| s.bg(l.hover)).active(|s| s.bg(l.pressed)))
            .when_some(icon, |d, i| d.child(Icon::new(i).size(self.px(16.)).text_color(ink)))
            .when(!name.is_empty(), |d| d.child(name)).when(on, |d| self.reach(d))
    }

    fn strong_button(&self, id: &'static str, name: impl Into<SharedString>) -> Stateful<Div> {
        let l = &self.look;
        self.reach_in(h_flex().id(id).h(self.px(32.)).px(px(16.)).rounded(px(6.)).bg(l.accent).text_color(l.on_accent).hover(|s| s.opacity(0.9)).whitespace_nowrap().child(name.into()), l.ink)
    }

    fn bar(&self, part: f32, color: Hsla) -> Div {
        div().h(px(4.)).flex_1().rounded_full().bg(self.look.pressed).child(div().h_full().rounded_full().bg(color).w(relative(part.clamp(0., 1.))))
    }

    fn tip(name: impl Into<SharedString> + 'static) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
        let name = name.into();
        move |_, cx| rf_ui::tooltip::text(name.clone(), cx)
    }

    // ---- the bar

    fn settings_button(&self, labelled: bool, cx: &Context<Self>) -> Stateful<Div> {
        let label = say("Settings");
        self.button("settings", Some(I::Settings), if labelled { label } else { "" }, true)
            .when(labelled, |d| d.bg(self.look.card).border_1().border_color(self.look.border))
            .when(!labelled, |d| d.tooltip(Self::tip(label)))
            .on_click(cx.listener(|v, _, _, cx| v.settings_or_not(cx)))
    }

    fn settings_or_not(&mut self, cx: &mut Context<Self>) {
        self.over = if matches!(self.over, Some(Over::Settings)) { None } else { Some(Over::Settings) };
        self.read_kept(cx);
        self.look_at_lots(cx);
        self.look_for_fetched(cx);
        cx.notify();
    }

    fn top(&self, cx: &Context<Self>) -> Div {
        self.keys.draws(Area::Top);
        let l = &self.look;
        let s = &self.settings;
        let Some(tree) = &self.tree else { return div() };
        let mut path = Vec::new();
        let mut n = Some(self.view);
        while let Some(i) = n {
            path.insert(0, i);
            n = tree.parent(i);
        }
        let drive = self.root.as_deref().and_then(Path::components_drive).unwrap_or_default();
        let deep = path.len();
        let loose = self.loose_now();
        // (the first and the last ones say where this is; what lies between them has room only in a short path)
        let skip = deep.saturating_sub(5);
        let crumbs = path.into_iter().enumerate().filter(|(i, _)| *i == 0 || *i > skip).map(|(i, n)| {
            let last = i + 1 == deep && loose.is_none();
            let name: SharedString = if n == 0 { self.root_name().into() } else { tree.name(n).into_owned().into() };
            h_flex().min_w_0().when(last, |d| d.flex_shrink_0()).when(i > 0, |d| d.child(Icon::new(I::ChevronRight.along_reading(gpui::layout_rtl())).size(px(13.)).text_color(l.ink3)))
                .when(i == skip + 1 && skip > 0, |d| d.child(div().px(px(4.)).text_color(l.ink3).child("…")))
                .child(self.reach(div().id(("crumb", i))).min_w_0().px(px(5.)).py(px(2.)).rounded(px(5.)).whitespace_nowrap().text_ellipsis().overflow_hidden().max_w(px(320.)).text_color(if last { l.ink } else { l.ink2 })
                    .when(last, |d| d.font_weight(FontWeight::SEMIBOLD))
                    // (at the top there is nowhere to go up to: its name offers the other drives, as the button before it)
                    .when(last && n == 0, |d| d.hover(|s| s.bg(l.hover)).on_click(cx.listener(|v, _, _, cx| v.open_drives(cx))))
                    .when(!last, |d| d.hover(|s| s.bg(l.hover)).on_click(cx.listener(move |v, _, _, cx| v.enter(n, cx)))).child(name))
        }).chain(loose.map(|(_, files)| h_flex().flex_shrink_0().child(Icon::new(I::ChevronRight.along_reading(gpui::layout_rtl())).size(px(13.)).text_color(l.ink3))
            .child(div().px(px(5.)).whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(text::files(files as u64)))));
        let (shown, whole, room) = (&self.model.shown, &self.model.whole, self.wide / l.text);
        let part = |s: String| div().when(whole.is_some(), |d| d.text_color(l.accent)).child(s);
        let sums = h_flex().gap(px(4.))
            .when(room >= 860., |d| d.child(part(whole.map_or_else(|| text::size(shown.size), |w| text::part_of(&text::size(shown.size), &text::size(w.size))))))
            .when(room >= 1100., |d| d.child("·").child(whole.map_or_else(|| text::files(shown.files as u64), |w| text::files_of(shown.files as u64, w.files as u64))));
        h_flex().flex_shrink_0().h(self.px(46.)).px(px(10.)).gap(px(4.))
            .child(self.button("back", Some(I::ArrowLeft.along_reading(gpui::layout_rtl())), "", !self.history.is_empty()).tooltip(Self::tip(say("Back"))).on_click(cx.listener(|v, _, _, cx| v.back(cx))))
            .child(self.button("up", Some(I::ArrowUp), "", self.view != 0 || loose.is_some()).tooltip(Self::tip(say("Up to the parent folder"))).on_click(cx.listener(|v, _, _, cx| v.up(cx))))
            .child(self.button("drives", Some(I::HardDrive), "", true).child(SharedString::from(drive)).child(Icon::new(I::ChevronDown).size(px(13.)).text_color(l.ink3))
                .tooltip(Self::tip(say("What to scan")))
                .on_click(cx.listener(|v, _, _, cx| v.open_drives(cx))))
            .child(h_flex().flex_1().min_w_0().h(self.px(32.)).px(px(8.)).rounded(px(7.)).bg(l.hover).border_1().border_color(l.divider).overflow_hidden()
                .child(h_flex().flex_1().min_w_0().overflow_hidden().children(crumbs))
                .child(div().flex_shrink_0().pl(px(10.)).pr(px(4.)).text_color(l.ink3).whitespace_nowrap().child(sums)))
            .child(self.filter_field(cx))
            .child(if self.scan.is_some() {
                self.button("stop", Some(I::CircleX), say("Stop"), true).on_click(cx.listener(|v, _, _, cx| {
                    v.scan.iter().for_each(|s| s.cancel());
                    cx.notify();
                }))
            } else {
                // (in a narrow window the word goes first)
                self.button("again", Some(I::RefreshCw), if room >= 1000. { say("Scan again") } else { "" }, true).when(room < 1000., |d| d.tooltip(Self::tip(say("Scan again")))).on_click(cx.listener(|v, _, _, cx| v.scan_again(cx)))
            })
            .child(self.settings_button(false, cx))
            .child(self.choice("by", &[(By::Size, say("Size")), (By::OnDisk, say("On disk")), (By::Files, say("Files"))], s.by, |v, x, cx| {
                // (what is small by its size is not small by its number of files)
                v.loose = v.loose.filter(|_| v.settings.by == x);
                v.set(|s| s.by = x, cx)
            }, cx))
    }

    fn open_drives(&mut self, cx: &mut Context<Self>) {
        self.over = if matches!(self.over, Some(Over::Drives)) { None } else { Some(Over::Drives) };
        self.read_drives(cx);
        cx.notify();
    }

    fn filter_field(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let room = self.wide / l.text;
        let ink = if self.filter.is_some() { l.accent } else { l.ink3 };
        let wide = if room >= 1150. { 270. } else if room >= 900. { 200. } else { 140. };
        let this = cx.entity();
        let probe = canvas(move |b, _, cx| this.update(cx, |v, _| v.field_at = b), |_, _, _, _| {}).absolute().size_full();
        h_flex().relative().flex_shrink_0().w(self.px(wide)).h(self.px(32.)).rounded(px(7.)).bg(l.hover).border_1().border_color(if self.typing || self.filter.is_some() { l.accent } else { l.divider }).overflow_hidden().child(probe)
            .child(self.reach(h_flex().id("filters")).flex_shrink_0().h_full().pl(px(8.)).pr(px(2.)).gap(px(2.)).hover(|s| s.bg(l.hover)).tooltip(Self::tip(say("Ready-made filters")))
                .child(Icon::new(I::ListFilter).size(self.px(15.)).text_color(ink)).child(Icon::new(I::ChevronDown).size(px(11.)).text_color(l.ink3))
                // (the caret stays in the field)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(|v, _, _, cx| {
                    v.over = if matches!(v.over, Some(Over::Filters)) { None } else { Some(Over::Filters) };
                    cx.notify();
                })))
            .child(div().flex_1().min_w_0().child(Input::new(&self.field, |_, _, _, _| {}).appearance(false).clear_button(say("Clear")).px(px(4.)).text_size(self.px(13.))))
    }

    /// The ready-made filters: several can be on, and the list stays open.
    fn filters(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.panel().w(self.px(300.)).p(px(5.)).child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Ready-made filters")))
            .children(ready::list(win::today()).into_iter().enumerate().map(|(i, (name, word))| {
                let on = ready::is_on(&self.wanted, &word);
                self.reach(h_flex().id(("ready", i))).w_full().h(self.px(30.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
                    .child(div().size(self.px(17.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(4.)).border_1().border_color(if on { l.accent } else { l.ink3 })
                        .when(on, |d| d.bg(l.accent).child(Icon::new(I::Check).size(self.px(12.)).text_color(l.on_accent))))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name))
                    .child(div().flex_shrink_0().text_color(l.ink3).text_size(self.px(11.5)).child(word.clone()))
                    .on_click(cx.listener(move |v, _, window, cx| v.write_filter(ready::switch(&v.wanted, &word), window, cx)))
            }))
    }

    /// Under the tree while a filter is on: that this is not all, and the way back.
    fn filter_note(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let odd = (!self.odd.is_empty()).then(|| say("Not understood: {words}").replace("{words}", &self.odd.join(" ")));
        if odd.is_none() && self.filter.is_none() {
            return None;
        }
        let what = if self.is_none_found() { say("No items match the filter.") } else { say("Only what matches the filter is shown.") };
        Some(h_flex().flex_shrink_0().flex_wrap().px(px(12.)).py(px(6.)).gap_x(px(8.)).border_t_1().border_color(l.divider).text_color(l.ink2)
            .children(odd.map(|s| div().text_color(l.ink).child(s)))
            .when(self.filter.is_some(), |d| d.child(what)
                .child(self.reach(div().id("all-note")).text_color(l.accent).hover(|s| s.opacity(0.8)).child(format!("{} (Esc)", say("Show everything"))).on_click(cx.listener(|v, _, window, cx| v.show_everything(window, cx))))))
    }

    fn root_name(&self) -> String {
        let Some(r) = &self.root else { return String::new() };
        match self.drives.iter().find(|d| d.root == *r) {
            Some(d) if !d.label.is_empty() => format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\')),
            _ => r.file_name().unwrap_or(r.as_os_str()).to_string_lossy().trim_end_matches('\\').to_string(),
        }
    }

    // ---- the tree

    /// The column of what changed is there. (Not where the names would have no room beside it: the list of the tab says it too.)
    fn has_change(&self, width: f32) -> bool {
        self.compare.is_some() && width >= (CHANGE + 250.) * self.look.text
    }

    /// The columns there is room for beside a name that can be read, and whether that of the duplicates is one of them.
    fn columns(&self, width: f32) -> (Vec<(Column, f32)>, bool) {
        let s = &self.settings;
        let wanted = |c: Column| match c {
            Column::Name => true,
            Column::Share => s.share,
            Column::Size => s.size,
            Column::Disk => s.disk,
            Column::Files => s.files,
            Column::Folders => s.folders,
            Column::Date => s.date,
        };
        // (written out, as in Arabic, a unit takes twice the room)
        let more = if text::size(888 << 30).chars().count() > 8 { 32. } else { 0. };
        let wide = |c: Column, w: f32| if matches!(c, Column::Size | Column::Disk) { w + more } else { w };
        // (beside the duplicates the tree is narrow; 180 is some 90 for the name of what lies in a folder of the first line)
        let name = if self.tab == Tab::Copies { 180. } else { 290. };
        let name = name + if self.has_change(width) { CHANGE } else { 0. };
        let left = width - name * self.look.text;
        // (the size stays, then come the duplicates where they are in sight, and the share; the rest goes from the right)
        let mut order = COLUMNS;
        order.swap(0, 1);
        let mut order: Vec<_> = order.into_iter().filter(|c| wanted(c.0)).map(|c| (Some(c.0), wide(c.0, c.1) * self.look.text)).collect();
        if self.shows_copies() {
            order.insert(s.size as usize, (None, COPIES * self.look.text));
        }
        let kept = fitting(left, order.into_iter());
        (COLUMNS.into_iter().filter(|c| kept.contains(&Some(c.0))).map(|c| (c.0, wide(c.0, c.1) * self.look.text)).collect(), kept.contains(&None))
    }

    fn heads(&self, columns: &[(Column, f32)], (change, copies): (bool, bool), cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.keys.draws(Area::Top);
        let head = |c: Column, name: &'static str| {
            let on = self.settings.sort == c && self.by_change.is_none();
            self.reach(h_flex().id(("head", c as usize))).h_full().gap(px(3.)).whitespace_nowrap().text_color(if on { l.ink } else { l.ink2 }).hover(|s| s.text_color(l.ink)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(name))
                .when(on, |d| d.child(Icon::new(if self.settings.descending { I::ArrowDown } else { I::ArrowUp }).size(px(12.)).text_color(l.ink)))
                .on_click(cx.listener(move |v, _, _, cx| if v.by_change.take().is_some() && v.settings.sort == c { v.ask(cx) } else { v.set(|s| {
                    // (a new column starts with the largest, the names with A)
                    s.descending = if s.sort == c { !s.descending } else { c != Column::Name };
                    s.sort = c;
                }, cx) }))
        };
        let name = |c: Column| match c {
            Column::Name => say("Name"),
            Column::Share => say("Share"),
            Column::Size => say("Size"),
            Column::Disk => say("On disk"),
            Column::Files => say("Files"),
            Column::Folders => say("Folders"),
            Column::Date => say("Modified"),
        };
        h_flex().flex_shrink_0().h(self.px(32.)).pl(px(34.)).pr(px(16.)).border_b_1().border_color(l.divider)
            .child(head(Column::Name, name(Column::Name)).flex_1().min_w_0())
            .children(columns.iter().map(|&(c, w)| head(c, name(c)).w(px(w)).pl(px(10.)).flex_shrink_0().justify_end()))
            .when(change, |d| d.child(self.reach(h_flex().id("head-change")).h_full().w(self.px(CHANGE)).pl(px(10.)).gap(px(3.)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(if self.by_change.is_some() { l.ink } else { l.ink2 }).hover(|s| s.text_color(l.ink))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(say("Changes")))
                .when_some(self.by_change, |d, down| d.child(Icon::new(if down { I::ArrowDown } else { I::ArrowUp }).size(px(12.)).text_color(l.ink)))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.by_change = Some(v.by_change != Some(true));
                    v.ask(cx);
                }))))
            .when(copies, |d| d.child(h_flex().w(self.px(COPIES)).pl(px(10.)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(l.ink2).child(div().min_w_0().overflow_hidden().text_ellipsis().child(say("Duplicates")))))
    }

    fn row(&self, i: usize, r: Row, columns: &[(Column, f32)], (change, copies): (bool, bool), lit: Option<NodeId>, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let Some(tree) = &self.tree else { return div().id(i) };
        let dir = !r.files && tree.is_dir(r.node);
        // (a whole drive, or one folder of it)
        let whole = self.root.as_ref().is_some_and(|p| p.parent().is_none());
        let open = if r.files { self.open_files.contains(&r.node) } else { self.open.contains(&r.node) };
        let selected = self.selected.is_some_and(|n| self.is_row_of(&r, n)) || r.files && self.selected.is_none() && self.chosen_files == Some(r.node);
        // the row of what is under the pointer on the map, or of the folder around it that can be seen
        let pile = self.model.totals.pile(r.node);
        let lit = !r.files && lit == Some(r.node) && (r.pile || pile.is_none());
        let pile = pile.filter(|_| r.pile);
        // (the same file elsewhere: a sign of its own, for these are not chosen)
        let twin = Some(r.node).filter(|_| self.shows_copies() && !dir).and_then(|n| self.copies.group_of(n)).filter(|&g| self.lit_group() == Some(g));
        let state = tree.state(r.node).filter(|_| dir);
        let denied = matches!(state, Some(State::Denied | State::Failed | State::Offline));
        let name: SharedString = if r.files { text::files_and_links(r.total.files as u64, r.links as u64).into() } else if r.node == 0 { self.root_name().into() } else { self.model.name(tree, r.node, !r.pile).replace(char::is_control, " ").into() };
        let icon = if r.files && r.total.files == 0 && r.links > 0 { I::Link } else if r.files || r.pile { I::Files } else if r.node == 0 && whole { I::HardDrive } else if tree.is_link(r.node) { I::Link } else if dir { I::Folder } else { I::File };
        let cell = |c: Column, w: f32| {
            let d = h_flex().w(px(w)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(l.ink2);
            let t = &r.total;
            match c {
                Column::Name => d,
                Column::Share => d.pl(px(14.)).gap(px(8.)).child(self.bar(if r.of > 0 { r.weight as f32 / r.of as f32 } else { 0. }, l.accent)).child(div().w(self.px(44.)).text_right().child(text::percent(r.weight, r.of))),
                Column::Size => d.text_color(l.ink).child(text::size(t.size)),
                Column::Disk => d.child(text::size(t.alloc)),
                Column::Files => d.when(dir || r.files || r.pile, |d| d.child(text::count(t.files as u64))),
                Column::Folders => d.when(dir, |d| d.child(text::count(t.dirs as u64))),
                Column::Date => d.text_color(l.ink3).child(text::date(t.mtime)),
            }
        };
        let row = h_flex().id(("row", i)).relative().w_full().h(self.px(ROW)).pl(px(8. + 18. * (r.depth.min(24)) as f32)).pr(px(12.)).rounded(px(5.))
            .when(selected, |d| d.bg(l.selection).child(at_start(div().absolute(), px(0.)).top(self.px(7.)).bottom(self.px(7.)).w(px(3.)).rounded_full().bg(l.accent)))
            .when(lit && !selected, |d| d.bg(l.hover)).map(|d| self.lights_up(d)).children(self.line_frame(Area::Tree).filter(|_| selected))
            .child(div().id(("twist", i)).w(px(20.)).h_full().flex().items_center().justify_center().flex_shrink_0().when(dir || r.files || r.pile, |d| {
                d.child(Icon::new(if open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) }).size(px(14.)).text_color(l.ink3)).on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.toggle(&r, cx);
                }))
            }))
            .child(Icon::new(icon).size(self.px(16.)).text_color(if dir && !(r.node == 0 && whole) { folder_ink(l) } else { l.ink2 }))
            .child(div().when(pile.is_none(), |d| d.flex_1()).min_w_0().pl(px(8.)).pr(px(6.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(if denied || r.files { l.ink3 } else { l.ink }).child(name))
            .children(pile.map(|p| self.numbered_words(p).flex_1().min_w(px(0.)).pr(px(6.)).overflow_hidden().text_ellipsis()))
            .children(twin.and_then(|g| self.same_words(tree, g)).map(|(n, words)| {
                h_flex().id(("same", i)).flex_shrink_0().gap(px(3.)).pr(px(6.)).text_color(l.accent).tooltip(Self::tip(words)).child(Icon::new(I::Copy).size(px(13.))).child(format!("× {n}"))
            }))
            .when(denied, |d| d.child(Icon::new(I::Lock).size(px(13.)).text_color(l.ink3)))
            .children(columns.iter().map(|&(c, w)| cell(c, w)))
            .when(change, |d| d.child(h_flex().w(self.px(CHANGE)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(self.change_ink(r.change))
                .when(r.change != 0, |d| d.child(text::change(r.change, self.settings.by == By::Files)))))
            .when(copies, |d| {
                let size = Some(self.spots(tree)).filter(|_| !r.files).and_then(|s| s.size.get(&r.node).copied());
                d.child(h_flex().w(self.px(COPIES)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(l.ink2)
                    .children(size.map(|s| h_flex().gap(px(6.)).child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(l.accent)).child(text::size(s)))))
            })
            .hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| {
                if !r.files {
                    return v.point_at(r.node, !r.pile, *on, cx);
                }
                // (the next row may say so before this one is left)
                let now = if *on { Some(r.node) } else { v.over_files.filter(|&n| n != r.node) };
                if now != v.over_files {
                    v.over_files = now;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                if r.files {
                    if v.age.takes_clicks() {
                        (v.selected, v.chosen_files) = (None, Some(r.node));
                    }
                    return v.toggle(&r, cx);
                }
                if !v.age.takes_clicks() {
                    return;
                }
                (v.selected, v.alone, v.in_list, v.looked_at) = (Some(r.node), !r.pile, false, None);
                if e.click_count() == 2 { v.enter(r.node, cx) }
                cx.notify();
            }))
            .when(!r.files, |d| d.on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(r.node, !r.pile, e.position, false, cx);
            })));
        if r.files { row } else { self.carries(row, r.node, !r.pile, false, cx) }
    }

    fn tree(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let (columns, copies) = self.columns(width);
        let (columns, more) = (Rc::new(columns), (self.has_change(width), copies));
        let list = uniform_list("rows", self.model.rows.len(), cx.processor({
            let columns = columns.clone();
            move |v, range: std::ops::Range<usize>, _, cx| {
                let (m, lit) = (v.model.clone(), v.lit_row());
                range.filter_map(|i| m.rows.get(i).map(|r| v.row(i, *r, &columns, more, lit, cx))).collect::<Vec<_>>()
            }
        })).size_full().px(px(4.)).track_scroll(&self.rows);
        v_flex().relative().size_full().child(self.heads(&columns, more, cx))
            .child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("rows-bar", &self.rows, ScrollbarMode::Scrolling)))
            .children(self.filter_note(cx)).children(self.area_frame(Area::Tree))
    }

    // ---- the right side

    fn right(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let s = &self.settings;
        let tidy = tidy_tab(self.tab, s.copies_last, self.older.is_empty());
        let mut tabs = vec![(Tab::Map, say("Map")), (Tab::Largest, say("Largest")), (Tab::Types, say("File types")), (tidy, say("Clean up"))];
        // (only where there is something to compare with)
        if self.tab == Tab::Changes || !self.earlier.is_empty() {
            tabs.push((Tab::Changes, say("Changes")));
        }
        self.keys.draws(Area::Tabs);
        let head = h_flex().relative().flex_shrink_0().flex_wrap().min_h(self.px(42.)).py(px(6.)).px(px(10.)).gap(px(8.))
            .child(self.height(|v| &mut v.tabs_high, Self::note_tabs, cx))
            .child(self.choice("tab", &tabs, self.tab, Self::go_to, cx))
            .when(self.tab == tidy, |d| {
                let none = self.older.is_empty().then(|| (Tab::Older, say("No older versions.")));
                d.child(self.choice_but("tidy", &[(Tab::Older, say("Older versions")), (Tab::Copies, say("Duplicates"))], self.tab, none, Self::go_to_tidy, cx))
            })
            // (in a narrow window it has room here, and no line of its own that the list below would miss)
            .children(self.shade_choice(cx).filter(|_| self.tab == tidy && !self.is_low() && self.room_beside().is_none()))
            .child(div().flex_1())
            .when(self.tab == Tab::Map || self.tab == tidy && !self.is_low(), |d| {
                let equal = (s.by == By::Files).then(|| (true, say("When files are counted, every tile here would have the same size.")));
                d.when(self.tab == Tab::Map, |d| d.child(self.choice_but("flat", &[(false, say("Folders")), (true, say("Files only"))], s.files_alone(), equal, |v, x, cx| v.set(|s| s.flat = x, cx), cx)))
                    // ("Size" stands in the bar above too, for what is measured: the word, or in a narrow window the hint, tells them apart)
                    .child(h_flex().id("paint-by").gap(px(8.)).tooltip(Self::tip(say("Colours")))
                        .when(f32::from(self.area.size.width) >= 620. * l.text, |d| d.child(div().text_color(l.ink3).whitespace_nowrap().child(say("Colours"))))
                        .child(self.paint_choice(cx)))
                    .children(self.shade_choice(cx).filter(|_| self.tab == Tab::Map || self.room_beside().is_some()))
            });
        self.keys.draws(Area::Tools);
        let body = match self.tab {
            t if t != Tab::Copies && self.is_none_found() => v_flex().flex_1().min_h_0().items_center().justify_center().gap(px(10.)).px(px(24.)).child(say("No items match the filter."))
                .child(self.button("all-none", None, say("Show everything"), true).border_1().border_color(l.border).on_click(cx.listener(|v, _, window, cx| v.show_everything(window, cx)))),
            t if t != Tab::Changes && self.scan.is_none() && self.tree.as_ref().is_some_and(|t| has_nothing(t, self.view)) => v_flex().flex_1().min_h_0().items_center().justify_center().px(px(24.)).text_color(l.ink3).child(say("This folder is empty")),
            Tab::Map => v_flex().flex_1().min_h_0().child(self.map(window, cx)).when(!self.is_bare(), |d| d.child(self.legend(cx))),
            Tab::Largest => self.largest(cx),
            Tab::Types => self.types(cx),
            Tab::Copies => self.copies_tab(window, cx),
            Tab::Older => self.older_versions(window, cx),
            Tab::Changes => self.changes_tab(window, cx),
        };
        v_flex().size_full().bg(l.content).child(head).child(body)
    }

    /// One of the two lists of "Clean up" was chosen by name: that one comes up from now on. ("Clean up" itself also leads to the
    /// duplicates where a folder has no older versions, and that is nobody's choice.)
    fn go_to_tidy(&mut self, t: Tab, cx: &mut Context<Self>) {
        if self.settings.copies_last != (t == Tab::Copies) {
            self.settings.copies_last = t == Tab::Copies;
            self.save(cx);
        }
        self.go_to(t, cx);
    }

    fn go_to(&mut self, t: Tab, cx: &mut Context<Self>) {
        (self.tab, self.hover, self.over_group, self.anchor, self.sweep) = (t, None, None, None, None);
        if t == Tab::Changes && self.compare.is_none() {
            self.compare_with(None, cx);
        }
        self.ask(cx);
        cx.notify();
    }

    /// The usual colours to draw. Those of the age come from [`shade`](Self::shade): until the ages are read, and beside a search, the map
    /// keeps the ones it had.
    fn usual_paint(&self) -> Paint {
        if self.settings.paint != Paint::Age {
            self.painted.set(self.settings.paint);
        }
        self.painted.get()
    }

    /// Whether the map of "Clean up" is to say what could go.
    fn shows_spare(&self) -> bool {
        !self.settings.tidy_as_map || self.settings.paint == Paint::Age
    }

    /// And whether there is a list to say it of.
    fn has_spare(&self) -> bool {
        self.shows_spare() && match self.tab { Tab::Older => self.older.done && !self.older.is_empty(), Tab::Copies => self.copies.groups().next().is_some(), _ => false }
    }

    /// The colours that say what could go, or `None` for the usual ones.
    fn shade(&self, tree: &Tree) -> Option<Rc<Shade>> {
        let s = &self.settings;
        let way = match self.tab {
            Tab::Older if self.has_spare() => Way::Older(s.older_colors, s.keep_newest as usize, self.older.stamp()),
            Tab::Copies if self.has_spare() => Way::Copies(s.copy_colors),
            Tab::Map if s.paint == Paint::Age && self.model.ages.is_some() => Way::Ages(s.age_colors, if s.age_colors == AgeColors::Scale { self.age_from } else { 0 }),
            _ => return None,
        };
        Some(shade::Kept::shade(&mut self.shaded.borrow_mut(), tree, &self.model, &self.look, way, &self.older, &self.copies))
    }

    /// The colour a line of "Clean up" has on the map.
    fn line_dot(&self, tree: &Tree, n: NodeId) -> Option<Div> {
        self.shade(tree)?.line(n).map(|c| div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(c))
    }

    /// The number of a group of copies, on its colour, as on the map.
    fn number_chip(&self, k: usize) -> Div {
        let c = shade::group_color(&self.look, k);
        div().size(self.px(18.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(4.)).bg(c).text_color(paint::ink_from(c, 0.19)).text_size(self.px(12.)).font_weight(FontWeight::SEMIBOLD).child((k + 1).to_string())
    }

    fn group_number(&self, tree: &Tree, group: usize) -> Option<Div> {
        self.shade(tree)?.said.numbers.iter().position(|&g| g == group).map(|k| self.number_chip(k))
    }

    /// Which colours the map has. In "Clean up" the first ones are those of what could go, and the age is none of them.
    fn paint_choice(&self, cx: &Context<Self>) -> Div {
        let s = &self.settings;
        if self.tab == Tab::Map {
            return self.choice("paint", &self.paints(), s.paint, |v, x, cx| v.set(|s| s.paint = x, cx), cx);
        }
        let usual = self.paints().into_iter().filter(|p| p.0 != Paint::Age).map(|(p, w)| (Some(p), w));
        let all: Vec<_> = std::iter::once((None, say("Spare"))).chain(usual).collect();
        self.choice("paint", &all, Some(s.paint).filter(|_| !self.shows_spare()), |v, x: Option<Paint>, cx| v.set(|s| {
            s.tidy_as_map = x.is_some();
            if let Some(p) = x {
                s.paint = p;
            }
        }, cx), cx)
    }

    /// The ways to look at an age, and at what is spare, beside that choice.
    fn shade_choice(&self, cx: &Context<Self>) -> Option<Div> {
        let s = &self.settings;
        Some(match self.tab {
            Tab::Map if s.paint == Paint::Age => self.choice("age-colours", &[(AgeColors::Scale, say("Age scale")), (AgeColors::Both, say("Old and large")), (AgeColors::Asleep, say("Sleeping folders"))], s.age_colors, |v, x, cx| v.set(|s| s.age_colors = x, cx), cx),
            Tab::Older if self.has_spare() => self.choice("older-colours", &[(OlderColors::Spare, say("Only spare ones")), (OlderColors::Scale, say("Age scale"))], s.older_colors, |v, x, cx| v.set(|s| s.older_colors = x, cx), cx),
            Tab::Copies if self.has_spare() => self.choice("copy-colours", &[(CopyColors::Spare, say("Stays and spare")), (CopyColors::Each, say("A colour for each file"))], s.copy_colors, |v, x, cx| v.set(|s| s.copy_colors = x, cx), cx),
            _ => return None,
        })
    }

    /// What those colours say, with what each comes to; and what stands in a line of its own under it.
    fn shade_legend(&self, cx: &Context<Self>) -> Option<(Div, Option<Div>)> {
        let l = &self.look;
        let s = self.shade(self.tree.as_ref()?)?;
        let row = h_flex().flex_wrap().gap_x(px(14.)).gap_y(px(2.));
        let dot = |c: Hsla| div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(c);
        let one = |c: Hsla, name: String| h_flex().gap(px(6.)).child(dot(c)).child(name);
        let ramp = |c: Vec<Hsla>| h_flex().gap(px(4.)).children(c.into_iter().map(|c| div().w(px(24.)).h(px(9.)).rounded(px(3.)).bg(c)));
        let amount = |v: u64| if self.settings.by == By::Files { text::files(v) } else { text::size(v) };
        let names = || [say("up to a month"), say("up to half a year"), say("up to a year"), say("up to 2 years"), say("older"), say("no date")].into_iter().enumerate();
        let to_check = |c: Hsla| (s.said.check > 0).then(|| one(c, say("{size} to check").replace("{size}", &text::size(s.said.check))));
        let frees = |c: Hsla| {
            let spare = (s.said.spare > 0 || s.said.going == 0).then(|| say("{size} could be freed").replace("{size}", &text::size(s.said.spare)));
            let going = (s.said.going > 0).then(|| format!("{} {}", say("Moving to Recycle Bin:"), text::size(s.said.going)));
            one(c, spare.into_iter().chain(going).collect::<Vec<_>>().join(" · "))
        };
        Some((match (self.tab, self.settings.age_colors, self.settings.older_colors, self.settings.copy_colors) {
            (Tab::Map, AgeColors::Scale, ..) => {
                let (sums, from) = (self.model.ages.as_ref()?.sums, self.age_from);
                let row = row.gap_x(px(2.)).children(names().filter(|&(i, _)| sums[i] > 0 || i < 5).map(|(i, name)| {
                    let on = i < 5 && from > 0 && i >= from;
                    let c = if from == 0 || on { shade::age_color(l, i) } else { s.calm };
                    h_flex().id(("age", i)).gap(px(6.)).px(px(6.)).py(px(2.)).rounded(px(5.)).hover(|s| s.bg(l.hover)).when(on, |d| d.bg(l.selection)).when(from > 0 && !on, |d| d.text_color(l.ink3))
                        .child(dot(c)).child(name).child(div().text_color(l.ink3).child(amount(sums[i])))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.age_from = if i == 5 || v.age_from == i { 0 } else { i };
                            cx.notify();
                        }))
                }));
                // (in the line below, beside the words about the frame: the map keeps its height)
                let sum = (from > 0).then(|| div().pl(px(6.)).text_color(l.ink).font_weight(FontWeight::SEMIBOLD).child(text::part_of(&amount(sums[from..5].iter().sum()), &amount(sums.iter().sum()))));
                return Some((row, sum));
            }
            (Tab::Map, AgeColors::Both, ..) => row.child(h_flex().gap(px(8.)).child(say("New or small")).child(ramp((0..6).map(|i| shade::both_color(l, i as f32 / 5.)).collect())).child(say("Old and large"))),
            (Tab::Map, AgeColors::Asleep, ..) => {
                let sums = self.model.ages.as_ref()?.sleeping;
                row.child(say("No file changed for half a year:")).children(names().filter(|&(i, _)| (2..5).contains(&i)).map(|(i, name)| one(shade::age_color(l, i), name.into()).child(div().text_color(l.ink3).child(amount(sums[i])))))
            }
            (Tab::Older, _, OlderColors::Spare, _) => row.child(frees(shade::older(l))).children(to_check(shade::check(l, true))).child(one(s.calm, say("stays").into())),
            (Tab::Older, _, OlderColors::Scale, _) => row.child(one(shade::stays(l), say("stays").into())).child(h_flex().gap(px(6.)).child(ramp((0..3).map(|i| shade::version(l, i)).collect())).child(say("older"))).children(to_check(shade::check(l, false))),
            (.., CopyColors::Spare) => row.child(one(shade::stays(l), say("stays").into())).child(frees(shade::spare_copy(l))),
            (.., CopyColors::Each) => row.child(h_flex().gap(px(4.)).children((0..s.said.numbers.len()).map(|k| self.number_chip(k))).child(div().pl(px(4.)).child(say("The same file")))),
        }, None))
    }

    fn paints(&self) -> [(Paint, &'static str); 5] {
        [(Paint::Kind, say("Type")), (Paint::Size, say("Size")), (Paint::Age, say("Age")), (Paint::Share, say("In its folder")), (Paint::Level, say("Depth"))]
    }

    fn map(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let this = cx.entity();
        let probe = canvas(move |b, window, cx| {
            let scale = window.scale_factor();
            this.update(cx, |v, cx| {
                let resized = v.area.size != b.size || v.scale != scale;
                (v.area, v.scale) = (b, scale);
                if resized {
                    v.ask(cx);
                }
            });
        }, |_, _, _, _| {}).absolute().size_full();
        let holder = div().relative().flex_1().min_h_0().px(px(10.)).children(self.area_frame(Area::Map));
        let Some(tree) = self.tree.clone() else { return holder };
        let mut lit = HashSet::new();
        let marked = match self.tab {
            Tab::Older => self.on_map(&tree, self.older.sums(self.settings.keep_newest as usize).on_map.clone()),
            Tab::Copies => {
                let group = self.lit_group().and_then(|g| self.copies.found()?.groups.get(g));
                if let Some(g) = group {
                    let spots = self.spots(&tree);
                    lit = g.files.iter().flat_map(|c| c.nodes()).filter_map(|n| spots.tile(&tree, n)).collect();
                }
                self.on_map(&tree, self.copies.on_map())
            }
            _ => None,
        };
        let shade = self.shade(&tree);
        let is_shaded = shade.is_some();
        let mut map = Map { shade, model: self.model.clone(), tree: tree.clone(), settings: Settings { paint: self.usual_paint(), ..self.settings.clone() }, look: self.look.clone(), font: window.text_style().font(), flow: self.flow.clone(), marked, changes: self.tab == Tab::Changes, colors: Rc::default() };
        // (the frame before, while the tiles are on their way: this one has its colours)
        let mut on_way = self.on_way.borrow_mut();
        if let Some(last) = on_way.as_ref().filter(|l| l.is_same(&map)) {
            map.colors = last.colors.clone();
        }
        let map = Rc::new(map);
        *on_way = self.flow.is_some().then(|| map.clone());
        let tiles = if self.flow.is_some() {
            let map = map.clone();
            canvas(|_, _, _| {}, move |b, _, window, cx| map.paint(b, window, cx)).absolute().size_full().into_any_element()
        } else {
            let (scale, mut still) = (window.scale_factor(), self.still.borrow_mut());
            still.take_if(|(s, v)| *s != scale || !v.read(cx).0.is_same(&map));
            let view = still.get_or_insert_with(|| (scale, cx.new(|_| paint::Still(map.clone())))).1.clone();
            view.cached(StyleRefinement::default().absolute().size_full()).into_any_element()
        };
        let about = self.about(&tree);
        let way = self.flow.as_ref().and_then(|f| f.at(std::time::Instant::now()).map(|at| (f, at)));
        let pointed = self.lit_tile(&tree);
        // (too small for a tile of its own, it is in the one of the small things around it)
        let selected = self.selected.and_then(|n| self.tile_of(&tree, n));
        let spot = |n: Option<NodeId>, rest: bool| {
            // (one of the numbered files has no tile of its own)
            let n = n.map(|n| self.model.totals.piles().around(&tree, n).unwrap_or(n));
            let i = *about.at.get(&(n?, rest))?;
            let t = self.model.tiles.get(i)?;
            let (rect, seen) = way.map_or((t.rect, 1.), |(f, at)| f.tile(i, t, at));
            (seen >= 0.5).then_some((t, rect))
        };
        let frame = |n: Option<NodeId>, rest: bool, calm: bool, c: Hsla| {
            let (t, rect) = spot(n, rest)?;
            // (one that is hardly to be seen gets a frame that is)
            let rect = at_least(rect, 14., self.area.size);
            let d = div().absolute().left(px(rect.x)).top(px(rect.y)).w(px(rect.w)).h(px(rect.h)).rounded(px(self.settings.round.min(rect.w * 0.13).min(rect.h * 0.13)));
            // (a folder is large: a fine line is enough)
            if calm && matches!(t.what, What::Folder { .. }) {
                return Some(d.border_1().border_color(c.opacity(0.6)));
            }
            Some(d.border_2().border_color(c)
                // (a dark line inside it: the frame is seen on a tile of its own colour too)
                .child(div().size_full().border_1().border_color(gpui::hsla(0., 0., 0., 0.75))))
        };
        let white = gpui::hsla(0., 0., if l.dark { 1. } else { 0. }, 0.95);
        // (the pointer is on the line of a group of versions: they all are lit)
        let versions = |g: Option<usize>| -> HashSet<map::Key> {
            g.filter(|_| self.tab == Tab::Older).and_then(|g| self.older.group(g)).into_iter().flat_map(|g| g.versions.iter().take(200)).filter_map(|v| self.tile_of(&tree, *v.ids.first()?)).collect()
        };
        let (above, chosen_ones) = (versions(self.hand.points(self.over_group).map(|o| o.1)), versions(self.older.chosen()));
        // (with marks on the map a white frame is that of a marked one)
        let marks = self.has_marks_here();
        // (among the changes nothing is marked, and the accent colour can be as red as what grew)
        let plain = self.tab == Tab::Changes;
        let chosen = if !plain && (marks || self.usual_paint() == Paint::Kind && !is_shaded) { l.accent } else { white };
        let of_group = if marks { l.accent } else { white };
        // around what is too small for a frame of its own size to catch the eye a larger one
        let rings = {
            let all = [(selected, chosen), (pointed, white)].into_iter()
                .chain(lit.iter().take(200).chain(&chosen_ones).map(|k| (Some(*k), of_group))).chain(above.iter().map(|k| (Some(*k), of_group)));
            let mut at: Vec<map::Rect> = Vec::new();
            all.filter_map(|(k, c)| {
                let r = around_tiny(spot(k.map(|k| k.0), k?.1)?.1, self.area.size)?;
                // (tiny ones lie side by side: one for them together)
                let is_new = !at.iter().any(|o| (o.x - r.x).abs() < r.w && (o.y - r.y).abs() < r.h);
                is_new.then(|| {
                    at.push(r);
                    let line = gpui::hsla(0., 0., if l.dark { 0. } else { 1. }, 0.75);
                    div().absolute().left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h)).rounded(px(7.)).border_1().border_color(line)
                        .child(div().size_full().rounded(px(6.)).border_2().border_color(c).child(div().size_full().rounded(px(4.)).border_1().border_color(line)))
                })
            }).collect::<Vec<_>>()
        };
        // (drawn in one go and not as a frame each: there can be thousands of them)
        let together = |folder: Option<NodeId>, c: Hsla, wash: f32| folder.filter(|_| self.flow.is_none()).map(|f| {
            let (all, area) = (self.tiles_of_files(&tree, f), self.area.size);
            canvas(|_, _, _| {}, move |b, _, window, _| {
                for r in &all {
                    let r = if all.len() <= 200 { at_least(*r, 14., area) } else { *r };
                    let at = Bounds::new(b.origin + gpui::point(px(r.x), px(r.y)), gpui::size(px(r.w), px(r.h)));
                    let wide = if r.w.min(r.h) < 12. { 1. } else { 2. };
                    window.paint_quad(gpui::quad(at, px(0.), c.opacity(wash), px(wide), c, gpui::BorderStyle::Solid));
                }
            }).absolute().size_full()
        });
        let map = div().id("map").relative().size_full().overflow_hidden().child(probe)
            .child(tiles)
            .when(self.is_bare(), |d| d.child(div().absolute().size_full().flex().items_center().justify_center().child(div().max_w(self.px(360.)).text_center().text_color(l.ink2)
                .child(say("Nothing here takes up space on the disk. Choose “{name}” to see the map.").replace("{name}", say("Size"))))))
            // (as many as anybody can look at)
            .children(lit.iter().take(200).filter_map(|k| frame(Some(k.0), k.1, false, of_group)).map(|d| d.bg(white.opacity(0.14))).collect::<Vec<_>>())
            .children(selected.and_then(|k| frame(Some(k.0), k.1, false, if self.lights_tile() { white } else { chosen })).map(|d| if self.lights_tile() { d.border_3() } else { d }))
            // (from beside the map a fine line around a folder is looked for in vain: it is lit as a whole)
            .children(pointed.and_then(|k| frame(Some(k.0), k.1, self.hover_map, white)).map(|d| d.when(!self.hover_map, |d| d.bg(white.opacity(0.14)))))
            // (the ones of the chosen group too: they can be too small for tiles of their own, and then nothing else shows where they are)
            .children(chosen_ones.iter().filter_map(|k| frame(Some(k.0), k.1, false, of_group)).collect::<Vec<_>>())
            .children(above.iter().filter(|k| Some(**k) != pointed).filter_map(|k| frame(Some(k.0), k.1, false, of_group)).map(|d| d.bg(white.opacity(0.14))).collect::<Vec<_>>())
            .children(together(self.chosen_files.filter(|_| self.selected.is_none()), chosen, 0.))
            .children(together(self.hand.points(self.over_files), white, 0.14))
            .children(rings)
            .children(self.map_tip(&tree).filter(|_| self.carrying.is_none()))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                // (Windows sends one also when nothing moved)
                if v.carrying.is_none() && (!v.hover_map || v.pointer != e.position) {
                    v.point(e.position);
                    cx.notify();
                }
            }))
            .hover_listener_mode(self.hover_mode()).on_hover(cx.listener(|v, on: &bool, _, cx| {
                // (the row beside it may have said so before)
                if !on && v.hover_map {
                    (v.hover, v.hover_map) = (None, false);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|v, e: &ClickEvent, _, cx| {
                let Some(n) = v.taken(e.position()) else { return };
                match e.click_count() {
                    2 if !std::mem::take(&mut v.opened) => v.enter(n, cx),
                    2 => {}
                    _ if v.hover_rest && v.enter_loose(n, cx) => v.opened = true,
                    _ if v.show_in_copies(n, cx) || v.show_in_older(n, cx) => {}
                    _ => v.reveal(n, false, cx),
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|v, e: &MouseDownEvent, _, cx| {
                let Some(n) = v.taken(e.position) else { return };
                v.open_menu(n, false, e.position, true, cx);
            }));
        // (what is lit; the block of small files stands for no entry of its own)
        holder.child(match self.lit().filter(|k| !k.1) {
            Some((n, _)) => self.carries(map, n, false, false, cx),
            None => map,
        })
    }

    /// For what somebody should look at.
    fn warning_ink(&self) -> Hsla {
        gpui::rgb(if self.look.dark { 0xE9C46A } else { 0x8A5A00 }).into()
    }

    /// How many numbered files there are; in another colour when some are missing.
    fn numbered_words(&self, p: &Pile) -> Div {
        let l = &self.look;
        let n = p.files.len() as u64;
        let words = if p.missing > 0 { text::part_of(&text::count(n), &text::count(n.saturating_add(p.missing + p.hidden))) } else { text::numbered(p) };
        div().whitespace_nowrap().text_color(if p.missing > 0 { self.warning_ink() } else { l.ink3 }).child(words)
    }

    /// The tile with the frame of the pointer.
    fn lit(&self) -> Option<map::Key> {
        self.hovered().filter(|_| self.hover_map).map(|n| (n, self.hover_rest))
    }

    /// The tile the pointer means at `p`, coming from the one that is lit.
    fn aimed(&self, p: Point<Pixels>) -> Option<map::Key> {
        let (x, y) = (f32::from(p.x - self.area.origin.x), f32::from(p.y - self.area.origin.y));
        map::aim(&self.model.tiles, x, y, 20. * self.look.text, self.lit()).map(map::Tile::key)
    }

    fn point(&mut self, p: Point<Pixels>) {
        // (until a new scan is on the screen, what was lit stays)
        if self.age.takes_clicks() {
            let now = self.aimed(p);
            (self.hover, self.hover_rest, self.hover_alone) = (now.map(|k| k.0), now.is_some_and(|k| k.1), false);
        }
        (self.hover_map, self.pointer) = (true, p);
    }

    /// What a click there means: exactly what is lit. (With nothing lit, what the pointer would light there.)
    fn taken(&mut self, p: Point<Pixels>) -> Option<NodeId> {
        if self.lit().is_none() || self.pointer != p {
            self.point(p);
        }
        self.hover.filter(|_| self.age.takes_clicks())
    }

    /// Files kept in the cloud, or empty inside, take nothing on the disk: an empty map alone looks like a mistake.
    fn is_bare(&self) -> bool {
        self.settings.by == By::OnDisk && self.scan.is_none() && self.model.tiles.is_empty() && self.model.shown.files > 0
    }

    /// What is under the pointer, beside it.
    fn map_tip(&self, tree: &Tree) -> Option<Div> {
        let l = &self.look;
        let (n, rest) = self.lit().filter(|_| self.over.is_none())?;
        let (x, y) = (f32::from(self.pointer.x - self.area.origin.x), f32::from(self.pointer.y - self.area.origin.y));
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        if x < 0. || y < 0. || x > w || y > h {
            return None;
        }
        let (t, pile) = (self.model.totals.seen(tree, n), self.model.pile(n, false));
        let up = tree.parent(n).map(|p| (tree.name(p).into_owned(), tree.total(p, &self.model.totals)));
        let m = self.settings.by.metric();
        let second = [Some(text::size(t.size)), up.map(|(_, u)| text::percent(m.of(&t), m.of(&u))), tree.is_dir(n).then(|| text::files(t.files as u64)).or_else(|| pile.map(text::numbered)), Some(text::date(t.mtime))];
        let second = second.into_iter().flatten().filter(|s| !s.is_empty()).enumerate().map(|(i, s)| h_flex().gap(px(4.)).when(i > 0, |d| d.child("·")).child(s));
        let small = self.model.tiles.iter().find_map(|t| match t.what { What::Rest { entries, weight, largest, .. } if rest && t.node == n => Some((entries, weight, largest)), _ => None });
        // (with something to show the map frames nothing for its size)
        let framed = small.is_none() && !self.has_marks_here() && self.shade(tree).is_none_or(|s| s.framed) && self.model.tiles.iter().any(|t| t.node == n && paint::is_framed(t, tree, &self.model, &self.settings));
        let wide = 300. * l.text;
        let d = v_flex().absolute().max_w(px(wide)).px(px(10.)).py(px(6.)).rounded(px(7.)).bg(opaque(l)).border_1().border_color(l.border).shadow_lg()
            // (the small things in a folder: how many, and in which)
            .children(small.map(|(k, weight, _)| div().font_weight(FontWeight::SEMIBOLD).children(paint::rest_words(&self.settings, k, weight).into_iter().next())))
            .child(div().when(small.is_none(), |d| d.font_weight(FontWeight::SEMIBOLD)).overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.model.name(tree, n, false).replace(char::is_control, " ")))
            .children(small.map(|(.., n)| div().text_color(l.ink2).overflow_hidden().text_ellipsis().whitespace_nowrap()
                .child(format!("{}: {} · {}", say("Largest"), text::size(self.model.totals.seen(tree, n).size), self.model.name(tree, n, false).replace(char::is_control, " ")))))
            .when(small.is_none(), |d| d.child(h_flex().gap(px(4.)).text_color(l.ink2).whitespace_nowrap().children(second)))
            .when(framed, |d| d.child(div().text_color(l.ink3).child(framed_words())));
        let d = if x + 16. + wide > w { d.right(px(w - x + 10.)) } else { d.left(px(x + 16.)) };
        Some(if y + if framed || small.is_some() { 105. } else { 70. } > h { d.bottom(px(h - y + 8.)) } else { d.top(px(y + 18.)) })
    }

    /// Whether something is marked in the list beside the map.
    fn has_marks_here(&self) -> bool {
        match self.tab { Tab::Older => self.older.has_marks(), Tab::Copies => self.copies.marked().0 > 0, Tab::Changes => true, _ => false }
    }

    fn legend(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let dot = |c: Hsla| div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(c);
        let row = h_flex().flex_shrink_0().flex_wrap().min_h(self.px(34.)).py(px(6.)).px(px(12.)).gap_x(px(16.)).gap_y(px(2.)).whitespace_nowrap().text_color(l.ink2);
        let ramp = |row: Div, from: String, to: String, colors: Vec<Hsla>| row.child(h_flex().gap(px(4.)).child(div().pr(px(4.)).child(from)).children(colors.into_iter().map(|c| div().w(px(24.)).h(px(9.)).rounded(px(3.)).bg(c))).child(div().pl(px(4.)).child(to)));
        let shade = self.shade_legend(cx);
        let shaded = shade.is_some();
        let row = match self.usual_paint() {
            _ if let Some((d, sum)) = shade => row.gap_x(px(12.)).child(d).children(sum),
            Paint::Age => row,
            Paint::Kind => row.children(Kind::ALL.map(|k| h_flex().gap(px(6.)).child(dot(self.settings.color(k))).child(kind_name(k)))),
            // (each colour with the size it stands for)
            Paint::Size => row.child(say("Small")).children(self.model.scale.0.iter().enumerate().map(|(i, &size)| h_flex().gap(px(5.)).child(dot(paint::heat_on(l, i as f32 / 4.))).child(text::size(size)))).child(say("Large")),
            Paint::Share => ramp(row, say("A small part of its folder").into(), say("Nearly all of it").into(), (0..5).map(|i| paint::heat_on(l, i as f32 / 4.)).collect()),
            // (as many as the map has, from the folder that is open on it)
            Paint::Level => row.child(h_flex().gap(px(8.)).child(say("Depth")).children((1..=self.model.levels).map(|i| h_flex().gap(px(4.)).child(dot(paint::level(l, i))).child(i.to_string())))),
        };
        let framed = self.tree.as_ref().is_some_and(|tree| self.about(tree).framed);
        let (wide, line, inside) = paint::framed_square(l);
        let marked = self.has_marks_here();
        let row = row.when(marked, |d| d.child(h_flex().gap(px(6.)).child(div().size(px(12.)).flex_shrink_0().rounded(px(3.)).border_1().border_color(gpui::hsla(0., 0., 0., 0.6)).child(div().size_full().rounded(px(2.)).border_2().border_color(gpui::white()))).child(say("Marked"))));
        // (while no copy is marked, the ones of the list have the full colours)
        let listed = !marked && !shaded && self.tab == Tab::Copies && self.copies.on_map().is_some();
        let row = row.when(listed, |d| {
            let c = paint::heat_on(l, 0.5);
            let half = |c: Hsla| div().w(px(6.)).h_full().bg(c);
            d.child(h_flex().gap(px(6.)).child(h_flex().h(px(12.)).flex_shrink_0().child(half(c)).child(half(paint::faded(l, c)))).child(say("Duplicates")))
        });
        row.when(framed && !marked && !listed && !(shaded && self.tab != Tab::Map), |d| d.child(h_flex().gap(px(6.)).child(div().size(px(11.)).flex_shrink_0().rounded(px(3.)).map(|d| if wide > 1. { d.border_2() } else { d.border_1() }).border_color(line).bg(inside))
            .child(framed_words())))
    }

    fn largest(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let (size, date) = (self.px(84.), self.px(96.));
        let head = h_flex().flex_shrink_0().h(self.px(30.)).px(px(16.)).gap(px(10.)).text_color(l.ink2).border_b_1().border_color(l.divider)
            .child(div().w(px(10.))).child(div().flex_1().min_w_0().child(say("Name"))).child(div().flex_1().min_w_0().child(say("Folder")))
            .child(div().w(size).text_right().child(say("Size"))).child(div().w(date).text_right().child(say("Modified")));
        let list = uniform_list("largest", self.model.largest.len(), cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
            let (l, m) = (v.look.clone(), v.model.clone());
            let Some(tree) = v.tree.clone() else { return Vec::new() };
            let lit = v.lit_lines();
            range.filter_map(|i| {
                let &(n, w) = m.largest.get(i)?;
                // (from the scanned folder on: what lies before it is the same in every row)
                let folder = tree.parent(n).map(|p| tree.path(p)).map(|p| p.strip_prefix(tree.root()).unwrap_or(&p).to_string_lossy().into_owned()).unwrap_or_default();
                let cut = |d: Div| d.flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap();
                let row = v.lights_up(h_flex().id(("big", i))).w_full().h(v.px(ROW)).px(px(12.)).gap(px(10.)).rounded(px(5.)).when(v.is_lit_line(&tree, &lit, n), |d| d.bg(l.hover)).when(v.selected == Some(n), |d| d.bg(l.selection).children(v.line_frame(Area::List)))
                    .hover_listener_mode(v.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| v.point_at(n, false, *on, cx)))
                    .child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(v.settings.color(tree.kind(n))))
                    .child(match m.pile(n, false) {
                        None => cut(div()).child(tree.name(n).into_owned().replace(char::is_control, " ")),
                        Some(p) => h_flex().flex_1().min_w_0().gap(px(8.)).child(div().flex_shrink_0().max_w_full().overflow_hidden().text_ellipsis().whitespace_nowrap().child(p.name.replace(char::is_control, " "))).child(v.numbered_words(p).flex_1().min_w(px(0.)).overflow_hidden().text_ellipsis()),
                    })
                    .child(cut(div()).text_color(l.ink3).child(folder))
                    .child(div().w(size).flex_shrink_0().text_right().whitespace_nowrap().child(text::size(w)))
                    .child(div().w(date).flex_shrink_0().text_right().whitespace_nowrap().text_color(l.ink3).child(text::date(m.totals.seen(&tree, n).mtime)))
                    .on_click(cx.listener(move |v, _, _, cx| v.pick(n, false, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                        v.open_menu(n, false, e.position, true, cx);
                        v.in_list = true;
                    }));
                Some(v.carries(row, n, false, true, cx))
            }).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.list);
        v_flex().flex_1().min_h_0().child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("list-bar", &self.list, ScrollbarMode::Scrolling)).children(self.area_frame(Area::List)))
    }

    /// What takes the room, by type. A line pressed asks the filter for its files, and pressed again no more.
    fn types(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.keys.draws(Area::List);
        self.keys.scrolls(&self.keys.types_at);
        let whole = self.model.shown.size.max(1);
        let most = self.model.types.first().map_or(1, |t| t.1.size).max(1);
        let line = |name: AnyElement, s: &rustytree_scan::stats::Sum, c: Hsla, sub: bool, word: Option<String>| {
            let ink = if sub { l.ink2 } else { l.ink };
            let on = word.as_ref().is_some_and(|w| ready::is_on(&self.wanted, w));
            let id = SharedString::from(word.clone().unwrap_or_else(|| format!("type {sub} {}", s.size)));
            h_flex().id(id).h(self.px(if sub { 24. } else { ROW })).mx(px(6.)).px(px(10.)).gap(px(10.)).rounded(px(5.)).text_color(ink)
                .when(on, |d| d.bg(l.selection))
                .when_some(word, |d, w| self.reach(d).when(!on, |d| d.hover(|s| s.bg(l.hover))).on_click(cx.listener(move |v, _, window, cx| {
                    let text = ready::only(&v.wanted, &w);
                    v.write_filter(text, window, cx);
                })))
                .child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).when(!sub, |d| d.bg(c))).child(div().w(self.px(150.)).flex_shrink_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name))
                .child(self.bar(s.size as f32 / most as f32, if sub { c.opacity(0.55) } else { c }))
                .child(div().w(self.px(76.)).text_right().whitespace_nowrap().child(text::size(s.size)))
                .child(div().w(self.px(54.)).text_right().text_color(l.ink3).child(text::percent(s.size, whole)))
                .child(div().w(self.px(76.)).text_right().text_color(l.ink3).whitespace_nowrap().child(text::count(s.files)))
        };
        v_flex().flex_1().min_h_0().child(div().id("types").size_full().overflow_y_scroll().track_scroll(&self.keys.types_at).child(v_flex().py(px(4.)).children(self.model.types.iter().flat_map(|(k, sum, ext)| {
            let c = self.settings.color(*k);
            let subs = ext.iter().take(5).map(move |(e, s)| (e.clone(), *s));
            let mut rows = vec![line(kind_name(*k).into_any_element(), sum, c, false, ready::of_kind(*k).map(String::from))];
            rows.extend(subs.map(|(e, s)| line(if e.is_empty() { say("no extension").to_string() } else { format!(".{e}") }.into_any_element(), &s, c, true, ready::of_ending(&e))));
            rows
        }))))
    }

    /// The list of files with the same content: before the search, while it runs, what it found, and while copies are moved.
    fn copies(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let whole = v_flex().flex_1().min_h_0();
        let Some(tree) = &self.tree else { return whole };
        let small = |s: String| div().text_center().text_color(l.ink3).child(s);
        let middle = || v_flex().flex_1().min_h_0().items_center().justify_center().gap(px(10.)).px(px(24.));
        let place = |n: NodeId| tree.path(n).to_string_lossy().replace(char::is_control, " ");
        let line = |part: f32| h_flex().w(self.px(320.)).max_w_full().child(self.bar(part, l.accent));
        let note = self.copies.note.clone();
        let found = match &self.copies.state {
            copies::State::Before => {
                let find = if self.scan.is_none() {
                    self.strong_button("copies-find", say("Find duplicates")).on_click(cx.listener(|v, _, _, cx| v.find_copies(false, cx)))
                } else {
                    div().id("copies-wait").max_w_full().child(self.scanning())
                };
                return whole.child(middle().child(div().text_size(self.px(16.)).font_weight(FontWeight::SEMIBOLD).text_center().child(say("Find files with the same content")))
                    .child(small(place(self.view)))
                    .child(small(say("The files are read to compare them: on a big drive this takes a while.").into()))
                    .child(self.copies_from(cx)).children(note.map(small)).child(find));
            }
            copies::State::Searching(r, since) => {
                let ((files, all), (bytes, all_bytes)) = (r.progress.files(), r.progress.bytes());
                // (the files are read twice, first a little of each: said, or the second time looks like a mistake)
                let step = |n: u32, what: &str| format!("{} · {what}", say("Step {n} of {all}").replace("{n}", &n.to_string()).replace("{all}", "2"));
                let what = match r.progress.step() {
                    Step::Sizes => say("Comparing sizes…").to_string(),
                    Step::Edges => step(1, say("Reading the start of {n} files…")),
                    Step::Whole => step(2, say("Reading {n} files whole…")),
                };
                let how = format!("{} / {} · {} / {} · {} s", text::count(files), text::count(all), text::size(bytes), text::size(all_bytes), since.elapsed().as_secs());
                return whole.child(middle().child(what.replace("{n}", &text::count(all))).child(small(place(self.copies.folder))).child(line(bytes as f32 / all_bytes.max(1) as f32)).child(small(how))
                    .child(self.button("copies-stop", Some(I::CircleX), say("Stop"), true).on_click(cx.listener(|v, _, _, _| if let copies::State::Searching(r, _) = &v.copies.state { r.stop() }))));
            }
            copies::State::Done(f) => f,
        };
        let sums = self.copies.sums();
        let (listed, wasted) = (sums.groups, sums.wasted);
        // (also when none of it fits what stands in the field)
        let has = self.copies.groups().next().is_some();
        let (marked, frees) = self.copies.marked();
        let title = match listed {
            0 if self.copies.has_own() => say("No items match the filter."),
            0 if self.copies.moved => say("The copies were moved to the Recycle Bin."),
            0 => say("No duplicates found."),
            1 => say("1 file with copies · {size} could be freed"),
            _ => say("{groups} files with copies · {size} could be freed"),
        };
        let title = title.replace("{groups}", &text::count(listed)).replace("{size}", &text::size(wasted));
        let skipped = match found.skipped {
            0 => None,
            1 => Some(say("1 file could not be read (in use, no access, online only, or changed)")),
            _ => Some(say("{n} files could not be read (in use, no access, online only, or changed)")),
        };
        let skipped = skipped.map(|s| s.replace("{n}", &text::count(found.skipped as u64)));
        let tight = self.is_tight();
        let mut seeks = self.seek_buttons(cx);
        let head = v_flex().flex_shrink_0().px(px(14.)).pt(px(6.)).pb(px(8.)).gap(px(6.)).border_b_1().border_color(l.divider)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when(!tight || note.is_some(), |d| d.child(self.place_or_note("copies-note", place(self.copies.folder), note)))
            .children(skipped.map(|s| div().text_color(l.ink2).child(s)))
            .child(seeks.take_if(|_| tight).unwrap_or_else(|| h_flex().flex_wrap().gap(px(6.)).child(self.copies_from(cx))
                .child(self.button("copies-again", Some(I::RefreshCw), "", true).tooltip(Self::tip(say("Search again"))).on_click(cx.listener(|v, _, _, cx| v.find_copies(true, cx))))))
            .when(has && recycle::DELETING && !self.admin, |d| d.child(self.copies_marks(cx)))
            .when(self.has_seek_field(), |d| d.child(self.seek_row())).children(seeks);
        let list = uniform_list("copies", self.copies.lines.len(), cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
            let lit = v.lit_lines();
            range.filter_map(|i| v.copies_line(i, &lit, cx)).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.copies_list);
        whole.relative().child(self.height(|v| &mut v.column_high, |_| {}, cx)).child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(self.height(|v| &mut v.lines_high, Self::note_around, cx)).child(list).children(self.nothing_sought()).child(Scrollbar::list("copies-bar", &self.copies_list, ScrollbarMode::Scrolling)).children(self.area_frame(Area::List)))
            .children(self.copies_parts(cx))
            .when((has || self.moves_here()) && recycle::DELETING && !self.admin, |d| d.child(self.go_row("copies-go", marked, frees, cx, |v, cx| v.ask_delete_copies(None, cx))))
    }

    /// Lies over what it is put in and notes how high that is. When it is another height than before, the window is drawn once more.
    fn height(&self, of: fn(&mut Self) -> &mut f32, then: fn(&mut Self), cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(move |b, _, cx| this.update(cx, |v, cx| {
            let (was, now) = (of(v), f32::from(b.size.height));
            let differs = (*was - now).abs() > 0.5;
            *was = now;
            then(v);
            if differs {
                // (what is asked for while it is drawn is not heard)
                cx.spawn(async move |this, cx| _ = this.update(cx, |_, cx| cx.notify())).detach();
            }
        }), |_, _, _, _| {}).absolute().size_full()
    }

    /// After both heights of a list of "Clean up": what in it is not lines. (What is said of a click goes again: nothing else moves for it.)
    fn note_around(&mut self) {
        let older = self.tab == Tab::Older;
        if (if older { &self.older.note } else { &self.copies.note }).is_none() {
            self.around_lines[usize::from(!older)] = (self.column_high - self.lines_high).max(0.);
        }
    }

    fn note_tabs(&mut self) {
        if matches!(self.tab, Tab::Older | Tab::Copies) && !self.is_low() {
            self.tabs_over[usize::from(self.tab == Tab::Copies)] = self.tabs_high;
        }
    }

    /// How high the map over the list is, `None` where it is not there.
    fn map_high(&self) -> Option<f32> {
        let part = if self.settings.map_part > 0. { self.settings.map_part } else { 0.42 };
        // (in a narrow window there are more rows of tabs; and the few lines between the bars)
        let whole = self.tidy_high + TABS_HIGH * self.look.text - self.tabs_over[usize::from(self.tab == Tab::Copies)] - 6.;
        map_over_list(whole, part, self.list_least(), self.look.text)
    }

    /// The width of the right side where it has room for the list beside the map. (In a low window what stands over the lines, in a column
    /// that narrow, would leave no room for them. What goes to the bin meanwhile changes nothing of it.)
    fn room_beside(&self) -> Option<f32> {
        let l = &self.look;
        Some(self.wide * (1. - self.split())).filter(|r| *r >= 740. * l.text && self.tidy_high + self.lines_over() >= BESIDE_LEAST * l.text)
    }

    /// Over the lines of "Clean up" only what is needed there: else a window that is not large shows two or three of them.
    fn is_tight(&self) -> bool {
        self.room_beside().is_none() || self.tidy_high + self.lines_over() < 540. * self.look.text
    }

    /// How high a list of "Clean up" is at least, with what stands over and under its lines.
    fn list_least(&self) -> f32 {
        let around = self.around_lines[usize::from(self.tab == Tab::Copies)];
        list_least(around, self.look.text)
    }

    /// The window is so low that a list of "Clean up" is there without the map, and with as little as can be over its lines.
    fn is_low(&self) -> bool {
        self.room_beside().is_none() && self.map_high().is_none()
    }

    /// Whether at least one line of the list beside the map can be read: nothing marks all of what nobody sees.
    fn sees_lines(&self) -> bool {
        self.lines_high >= ROW * self.look.text
    }

    /// A tab of "Clean up": the map shows where the files are, the list beside it which they are. In a narrow window the map is above.
    /// (The order of the two is here and nowhere else.)
    fn beside_map(&self, legend: Div, list: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let map = v_flex().min_w_0().min_h_0().child(self.map(window, cx)).when(!self.is_bare(), |d| d.child(legend));
        if let Some(room) = self.room_beside() {
            h_flex().flex_1().min_h_0().items_stretch().child(map.flex_1())
                .child(self.edge(Edge::List, cx))
                .child(v_flex().w(px(self.list_wide(room))).flex_shrink_0().min_h_0().child(list))
                .on_drag_move(cx.listener(|v, e: &DragMoveEvent<Edge>, _, cx| if *e.drag(cx) == Edge::List {
                    let (whole, least) = (f32::from(e.bounds.size.width), 260. * v.look.text);
                    let x = f32::from(e.event.position.x - e.bounds.left());
                    let part = edge_at(if gpui::layout_rtl() { x } else { whole - x }, whole, least, least);
                    v.set_edge(Edge::List, part, cx);
                }))
                .on_drop(cx.listener(|v, _: &Edge, _, cx| v.save(cx)))
        } else {
            // (in a low window the list is what one came for)
            let Some(high) = self.map_high() else { return v_flex().flex_1().min_h_0().child(list) };
            v_flex().flex_1().min_h_0().child(map.flex_shrink_0().h(px(high))).child(self.edge(Edge::Map, cx)).child(list)
                .on_drag_move(cx.listener(|v, e: &DragMoveEvent<Edge>, _, cx| if *e.drag(cx) == Edge::Map {
                    let part = edge_at(f32::from(e.event.position.y - e.bounds.top()), f32::from(e.bounds.size.height), MAP_LEAST * v.look.text, v.list_least());
                    v.set_edge(Edge::Map, part, cx);
                }))
                .on_drop(cx.listener(|v, _: &Edge, _, cx| v.save(cx)))
        }
    }

    fn copies_tab(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let list = self.copies(cx);
        self.beside_map(self.copies_legend(cx), list, window, cx)
    }

    /// Over a list the folder it is about; what there is to say of the last click stands in its place, so that nothing below moves.
    fn place_or_note(&self, id: &'static str, place: String, note: Option<String>) -> Stateful<Div> {
        let line = div().id(id).overflow_hidden().text_ellipsis().whitespace_nowrap();
        let (line, words) = match note {
            Some(s) => (line.text_color(self.look.accent), s),
            None => (line.text_color(self.look.ink3), place),
        };
        line.child(words.clone()).tooltip(Self::tip(words))
    }

    /// The button that moves what is marked: always in this place under the list, so that it never comes to where something else was a
    /// moment before. With nothing marked it is grey.
    fn go_row(&self, id: &'static str, n: u64, size: u64, cx: &Context<Self>, go: fn(&mut Self, &mut Context<Self>)) -> Div {
        // (while something goes this waits for it, and the button says so)
        let words = if n > 0 && self.is_moving() { format!("{} ({} · {})", say("Add to the queue"), text::count(n), text::size(size)) } else { go_words(n, size) };
        self.keys.draws(Area::Go);
        let row = v_flex().flex_shrink_0().px(px(14.)).py(px(8.)).border_t_1().border_color(self.look.divider).children(self.hidden_marks());
        if n == 0 {
            return row.child(self.button(id, None, words, false).h(self.px(32.)).w_full().justify_center().border_1().border_color(self.look.divider).tooltip(Self::tip(say("Select files first."))));
        }
        row.child(self.strong_button(id, words).w_full().justify_center().on_click(cx.listener(move |v, _, _, cx| go(v, cx))))
    }

    /// How often a file is there, and that in words.
    fn same_words(&self, tree: &Tree, g: usize) -> Option<(usize, SharedString)> {
        let files = &self.copies.found()?.groups.get(g)?.files;
        let around: HashSet<_> = files.iter().map(|c| tree.parent(c.node)).collect();
        let words = format!("{} × {} · {}: {}", say("The same file"), text::count(files.len() as u64), say("Folders"), text::count(around.len() as u64));
        Some((files.len(), words.into()))
    }

    /// Of the group pointed at, how often its file is there; else the usual legend.
    fn copies_legend(&self, cx: &Context<Self>) -> Div {
        let words = self.lit_group().zip(self.tree.as_ref()).and_then(|(g, tree)| self.same_words(tree, g));
        self.legend(cx).children(words.map(|(_, words)| div().text_color(self.look.ink).child(words)))
    }

    /// Under the list: the parts of programs, in one line until somebody asks for them.
    fn copies_parts(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let (n, size) = self.copies.of_programs()?;
        let arrow = if self.copies.parts_open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) };
        let name = say("Parts of programs: {items} ({size})").replace("{items}", &text::files(n)).replace("{size}", &text::size(size));
        self.keys.draws(Area::Go);
        let row = self.reach(h_flex().id("copies-parts")).min_h(self.px(ROW)).px(px(8.)).gap(px(8.)).rounded(px(5.)).hover(|s| s.bg(l.hover))
            .child(Icon::new(arrow).size(px(14.)).text_color(l.ink3)).child(Icon::new(I::AppWindow).size(self.px(15.)).text_color(l.ink2))
            .child(div().flex_1().min_w_0().child(name))
            .when(matches!(self.copies.parts, copies::Parts::Unread), |d| d.child(div().flex_shrink_0().text_color(l.ink3).child(say("not read"))))
            .on_click(cx.listener(|v, _, _, cx| v.toggle_parts(cx)));
        let below = v_flex().px(px(30.)).pb(px(4.)).gap(px(6.)).text_color(l.ink3);
        let below = match &self.copies.parts {
            copies::Parts::Searching(r) => {
                let ((files, all), (bytes, all_bytes)) = (r.progress.files(), r.progress.bytes());
                below.child(h_flex().child(self.bar(bytes as f32 / all_bytes.max(1) as f32, l.accent))).child(format!("{} / {} · {} / {}", text::count(files), text::count(all), text::size(bytes), text::size(all_bytes)))
            }
            _ => below.child(say("Every program needs its own copy, so they are left alone.")),
        };
        Some(v_flex().flex_shrink_0().px(px(4.)).py(px(4.)).border_t_1().border_color(l.divider).child(row).child(below))
    }

    /// The smallest file the search looks at.
    fn copies_from(&self, cx: &Context<Self>) -> Div {
        self.choice("copies-from", &[(0, say("Any size")), (1, "1 MB+"), (10, "10 MB+"), (100, "100 MB+")], self.settings.copies_from, |v, x, cx| v.set(|s| s.copies_from = x, cx), cx)
    }

    /// The buttons that mark copies, and the one that moves the marked ones.
    fn copies_marks(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let marked = self.copies.marked().0;
        let mark = |id: &'static str, name: &'static str, stay: Stay| {
            let on = self.sees_lines();
            self.button(id, None, name, on).border_1().border_color(if on { l.border } else { l.divider }).when(on, |d| d.on_click(cx.listener(move |v, _, _, cx| v.mark_copies(stay, cx))))
        };
        h_flex().flex_wrap().gap(px(6.))
            .child(mark("copies-original", say("Mark all but the original"), Stay::Original).tooltip(Self::tip(say("The original is the copy that was created first. One in Downloads stays only when there is no other."))))
            .child(mark("copies-newest", say("Mark all but the newest"), Stay::Newest)).child(mark("copies-oldest", say("Mark all but the oldest"), Stay::Oldest))
            .map(|d| d
                .child(self.button("copies-clear", None, say("Clear selection"), marked > 0).on_click(cx.listener(|v, _, _, cx| {
                    v.copies.clear();
                    v.copies.note = None;
                    cx.notify();
                }))))
    }

    fn copies_line(&self, at: usize, lit: &[NodeId], cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let (tree, found) = (self.tree.as_ref()?, self.copies.found()?);
        let line = self.copies.lines.get(at)?;
        let (Line::Head(group) | Line::File(group, _)) = *line;
        let row = h_flex().id(self.line_id("copy", at, Some(group), u64::from(matches!(line, Line::File(..))))).w_full().h(self.px(ROW)).px(px(8.)).gap(px(8.)).whitespace_nowrap();
        let clean = |s: String| s.replace(char::is_control, " ");
        // (its copies stand out on the map meanwhile)
        let file = match *line { Line::File(_, i) => Some(found.groups.get(group)?.files.get(i)?.node), Line::Head(_) => None };
        let row = self.lights_up(row).rounded(px(5.)).hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| {
            if let Some(n) = file {
                v.point_at(n, true, *on, cx);
            }
            // (the next line of the group may say so before this one is left)
            let now = if *on { Some((at, group)) } else { v.over_group.filter(|o| o.0 != at) };
            if now != v.over_group {
                v.over_group = now;
                cx.notify();
            }
        }));
        let file = match *line {
            Line::Head(_) => {
                let g = found.groups.get(group)?;
                let (open, marked) = (self.copies.is_open(group), self.copies.marked_in(group));
                let arrow = if open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) };
                let first = self.entry_at(at);
                let names = self.copies.names_in(tree, group);
                let row = self.tells(row, say("{size} could be freed").replace("{size}", &text::size(g.wasted())));
                return Some(row.child(Icon::new(arrow).size(px(14.)).text_color(l.ink3))
                    .when(!self.admin, |d| d.child(self.group_tick("tick-all", at, g.files.iter().all(|c| c.kept || c.in_run), cx)))
                    .children(self.group_number(tree, group))
                    .child(Icon::new(if g.files.first()?.frames.is_empty() { kind_icon(tree.kind(g.files.first()?.node)) } else { I::Files }).size(self.px(15.)).text_color(l.ink2))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(clean(self.copies.name(tree, group))))
                    .child(div().flex_shrink_0().text_color(l.ink3).child(format!("× {}", text::count(g.files.len() as u64))))
                    .when(names > 1, |d| d.child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(l.ink3).child(say("{n} different names").replace("{n}", &text::count(names as u64)))))
                    .child(div().flex_1())
                    .when(marked > 0, |d| d.child(div().flex_shrink_0().text_color(l.accent).child(text::part_of(&text::count(marked as u64), &text::count(g.files.len() as u64)))))
                    .child(div().flex_shrink_0().child(text::size(g.wasted())))
                    .when(self.lit_group() == Some(group), |d| d.bg(l.hover))
                    .when((!open || self.at_head()) && first.is_some_and(|f| self.selected == Some(f.0)), |d| d.bg(l.selection).children(self.line_frame(Area::List)))
                    .when(!self.admin, |d| d.on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| v.open_group_menu(group, e.position, cx))))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        let on = !v.copies.is_open(group);
                        v.copies.open(group, on);
                        if let Some((n, alone)) = first {
                            v.pick(n, alone, cx);
                            v.on_head = v.in_list;
                        }
                        // (the lines below have other places now)
                        v.anchor = None;
                        cx.notify();
                    })));
            }
            Line::File(_, i) => i,
        };
        let c = found.groups.get(group)?.files.get(file)?;
        let (n, on) = (c.node, self.copies.is_marked(c));
        let name = copies::name_of(tree, c);
        // (first what it is called, as everywhere, and then where it lies: a folder alone was read as a name)
        let place = match c.frames.len() {
            0 => say("in {folder}").to_string(),
            n => say("the same {n} frames in {folder}").replace("{n}", &text::count(n as u64)),
        }.replace("{folder}", &self.copies.place(tree, group, file));
        let whole = tree.parent(n).map_or_else(|| tree.path(n), |p| tree.path(p).join(&name)).to_string_lossy().into_owned();
        let cut = |d: Div| d.min_w_0().overflow_hidden().text_ellipsis();
        let links = match c.names {
            0 | 1 => None,
            2 => Some(say("+1 hard link").to_string()),
            n => Some(say("+{n} hard links").replace("{n}", &text::count(n as u64 - 1))),
        };
        let why: Option<fn() -> &'static str> = if c.kept { Some(needed) } else { c.in_run.then_some(|| say("A frame of a numbered sequence: it stays, or the sequence would have a gap.")) };
        let tick = if self.copies.is_going(c) { self.going_sign("tick", at) } else { self.tick("tick", at, why, on.into(), cx) };
        let row = self.carries(self.tells(row, clean(whole)), n, true, true, cx);
        Some(row.child(div().w(self.inset()).flex_shrink_0()).when(self.is_lit_line(tree, lit, n), |d| d.bg(l.hover)).when(self.selected == Some(n) && !self.at_head(), |d| d.bg(l.selection).children(self.line_frame(Area::List)))
            .when(!self.admin, |d| d.child(tick))
            .children(self.line_dot(tree, n))
            .child(cut(div()).child(clean(name)))
            .child(cut(div()).flex_1().text_color(l.ink3).child(clean(place)))
            .children(self.cloud_sign("cloud", at, n).or_else(|| self.copies.is_spared(c).then(|| self.spared_sign("spared", at))))
            .children(links.map(|s| div().flex_shrink_0().text_color(l.ink3).child(s)))
            .when(!on && self.copies.marked_in(group) > 0, |d| d.child(div().flex_shrink_0().text_color(l.ink2).child(say("stays"))))
            .child(div().w(self.px(76.)).flex_shrink_0().text_right().text_color(l.ink3).child(text::date(tree.total(n, &self.model.totals).mtime)))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| v.press_line(at, n, true, e, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(n, true, e.position, true, cx);
                v.in_list = true;
            })))
    }

    fn older_versions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let list = self.older_list(cx);
        self.beside_map(self.legend(cx), list, window, cx)
    }

    /// The list of what was saved again under a higher number: a line for each, unfolded its versions.
    fn older_list(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let whole = v_flex().flex_1().min_h_0();
        let Some(tree) = &self.tree else { return whole };
        if !self.older.done {
            return whole.child(v_flex().flex_1().min_h_0().items_center().justify_center().px(px(24.)).child(self.scanning()));
        }
        let sums = self.older.sums(self.settings.keep_newest as usize);
        let (marked, _, size) = sums.marked;
        let (sure, doubtful, checking) = (self.older.sure(), self.older.doubtful(), self.older.is_checking());
        let title = match self.older.groups() {
            0 => say("No older versions.").to_string(),
            _ if checking => say("{size} to check").replace("{size}", &text::size(sums.frees.1)),
            _ => say("{size} could be freed").replace("{size}", &text::size(sums.frees.0)),
        };
        // (a side with nothing on it cannot be chosen; both are there all the same, or what is below would move with the number to keep)
        let tight = self.is_tight();
        let mut seeks = self.seek_buttons(cx);
        let mut sides = (!self.older.is_empty()).then(|| {
            let n = |s: &str, n: usize| s.replace("{n}", &text::count(n as u64));
            let sides = [(false, n(say("Safe to mark ({n})"), sure)), (true, n(say("Check first ({n})"), doubtful))];
            let none = match (sure, doubtful) {
                (_, 0) => Some((true, say("No older versions."))),
                (0, _) => Some((false, say("Something does not fit here. Open a group, then mark what may go."))),
                _ => None,
            };
            self.choice_but("older-side", &sides, checking, none, |v, on, cx| {
                v.older.check(on);
                (v.anchor, v.over_group) = (None, None);
                v.older_list.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }, cx).flex_shrink(1.).max_w_full().flex_wrap()
        });
        // (the number stands in the middle of a sentence, and where in it depends on the language)
        let keep = say("Keep the newest {n} of every file");
        let (before, after) = keep.split_once("{n}").unwrap_or((keep, ""));
        let part = |s: &str| div().text_color(l.ink2).whitespace_nowrap().child(s.trim().to_string());
        let head = v_flex().flex_shrink_0().px(px(14.)).pt(px(6.)).pb(px(8.)).gap(px(6.)).border_b_1().border_color(l.divider)
            .child(h_flex().flex_wrap().gap_x(px(14.)).gap_y(px(6.)).child(div().font_weight(FontWeight::SEMIBOLD).child(title)).children(sides.take_if(|_| tight)))
            .when(!tight || self.older.note.is_some(), |d| d.child(self.place_or_note("older-note", tree.path(self.view).to_string_lossy().replace(char::is_control, " "), self.older.note.clone())))
            .children(sides.map(|s| h_flex().child(s)))
            .when(checking && !self.admin && !tight, |d| d.child(div().text_color(l.ink2).child(say("Something does not fit here. Open a group, then mark what may go."))))
            .child(seeks.take_if(|_| tight).map(|s| s.id("seek-row")).unwrap_or_else(|| h_flex().id("keep-row").min_h(self.px(32.)).flex_wrap().gap(px(6.)).tooltip(Self::tip(keep_example(self.settings.keep_newest)))
                .when(!before.trim().is_empty(), |d| d.child(part(before)))
                .child(self.choice("keep", &[(1, "1"), (2, "2"), (3, "3")], self.settings.keep_newest, |v, n, cx| v.keep_newest(n, cx), cx))
                .when(!after.trim().is_empty(), |d| d.child(part(after)))))
            // (both are there also when there is nothing for them to do: else the list would move under the pointer with the first mark, and
            // one button would come to where the other one was pressed)
            .when(!self.admin && !self.older.is_empty(), |d| d.child(h_flex().flex_wrap().gap(px(6.))
                .children(sums.to_mark.map(|m| (m, true)).or((marked > 0).then_some(((marked, size), false))).filter(|_| !checking).map(|((n, size), on)| {
                    let on = on && self.sees_lines();
                    let words = if n == 1 { say("Mark the older one ({size})") } else { say("Mark the {n} older ones ({size})") };
                    self.button("older-mark", None, words.replace("{n}", &text::count(n)).replace("{size}", &text::size(size)), on).border_1().border_color(if on { l.border } else { l.divider })
                        .tooltip(Self::tip(keep_example(self.settings.keep_newest))).when(on, |d| d.on_click(cx.listener(|v, _, _, cx| v.mark_older(cx))))
                }))
                .child(self.button("older-clear", None, say("Clear selection"), marked > 0).on_click(cx.listener(|v, _, _, cx| {
                    v.older.clear();
                    v.older.note = None;
                    cx.notify();
                })))))
            .when(self.has_seek_field(), |d| d.child(self.seek_row())).children(seeks);
        let list = uniform_list("older", self.older.lines.len(), cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
            let (lit, group) = (v.lit_lines(), v.pointed_versions());
            range.filter_map(|i| v.older_line(i, &lit, group, cx)).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.older_list);
        whole.relative().child(self.height(|v| &mut v.column_high, |_| {}, cx)).child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(self.height(|v| &mut v.lines_high, Self::note_around, cx)).child(list).children(self.nothing_sought()).child(Scrollbar::list("older-bar", &self.older_list, ScrollbarMode::Scrolling)).children(self.area_frame(Area::List)))
            .when((self.older.groups() > 0 || self.moves_here()) && recycle::DELETING && !self.admin, |d| d.child(self.go_row("older-go", marked, size, cx, |v, cx| v.ask_delete_older(None, cx))))
    }

    /// A line of a list is known by what it is about: when another one comes to its place, under a pointer that rests, the words beside the
    /// pointer go with it.
    fn line_id(&self, list: &'static str, at: usize, group: Option<usize>, kind: u64) -> (&'static str, u64) {
        match group.zip(self.entry_at(at)) {
            Some((g, (n, _))) => (list, (g as u64) << 34 | u64::from(n) << 2 | kind),
            None => (list, (at as u64) << 2 | 3),
        }
    }

    /// `pointed`: the group with what is under the pointer elsewhere.
    fn older_line(&self, at: usize, lit: &[NodeId], pointed: Option<usize>, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let tree = self.tree.as_ref()?;
        let (group, kind) = match *self.older.lines.get(at)? {
            older::Line::Head(g) => (Some(g), 0),
            older::Line::Version(g, _) => (Some(g), 1),
            older::Line::Inside(g, ..) => (Some(g), 2),
            _ => (None, 3),
        };
        let row = h_flex().id(self.line_id("older", at, group, kind)).w_full().h(self.px(ROW)).px(px(8.)).gap(px(8.)).whitespace_nowrap();
        let clean = |s: &str| s.replace(char::is_control, " ");
        let cut = |d: Div| d.min_w_0().overflow_hidden().text_ellipsis();
        let said = |row: Stateful<Div>, s: String| row.child(cut(div()).child(s.clone())).tooltip(Self::tip(s));
        let (g, i) = match *self.older.lines.get(at)? {
            older::Line::Reason(r, n) => {
                let folded = self.older.is_folded(r);
                let arrow = if folded { I::ChevronRight.along_reading(gpui::layout_rtl()) } else { I::ChevronDown };
                return Some(row.rounded(px(5.)).bg(l.hover).hover(|s| s.bg(l.pressed)).child(Icon::new(arrow).size(px(14.)).text_color(l.ink3))
                    .child(Icon::new(I::TriangleAlert).size(self.px(14.)).text_color(l.caution()))
                    .child(cut(div()).flex_1().font_weight(FontWeight::SEMIBOLD).child(r.words()))
                    .child(div().flex_shrink_0().font_weight(FontWeight::SEMIBOLD).text_color(l.ink2).child(text::count(n as u64)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.older.fold_reason(r, !folded);
                        // (the lines below have other places now)
                        (v.anchor, v.over_group) = (None, None);
                        v.in_list = true;
                        cx.notify();
                    })));
            }
            older::Line::Quiet(n) => return Some(row.text_color(l.ink3).child(say("With nothing older than that: {n}").replace("{n}", &text::count(n as u64)))),
            older::Line::LeftOut => return Some(said(row.text_color(l.ink3), say("Windows, programs and their code are left out here.").into())),
            older::Line::Head(g) => return self.older_head(at, g, pointed, row, cx),
            older::Line::Warning(g, w) => {
                let w = self.older.group(g)?.warnings.get(w)?;
                let sign = w.blocks().then(|| Icon::new(I::TriangleAlert).size(self.px(14.)).text_color(l.ink3));
                return Some(said(row.text_color(l.ink2).child(div().w(self.inset()).flex_shrink_0()).children(sign), clean(&older::words(w))));
            }
            older::Line::Version(g, i) => (g, i),
            older::Line::Inside(g, i, k) => {
                let p = self.older.contents(g, i)?.largest.get(k)?;
                let (n, alone) = (*p.ids.first()?, p.ids.len() == 1);
                let icon = if alone { kind_icon(tree.kind(n)) } else { I::Files };
                let whole = if p.place.is_empty() { p.name.clone() } else { format!("{}\\{}", p.place, p.name) };
                let row = self.tells(self.lights_up(row), clean(&whole));
                return Some(self.carries(row, n, alone, true, cx).rounded(px(5.)).when(self.is_lit_line(tree, lit, n), |d| d.bg(l.hover)).hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| v.point_at(n, alone, *on, cx))).when(self.selected == Some(n), |d| d.bg(l.selection).children(self.line_frame(Area::List)))
                    .child(div().w(self.inset_inside()).flex_shrink_0()).child(Icon::new(icon).size(self.px(14.)).text_color(l.ink3))
                    .child(cut(div()).text_color(l.ink2).child(clean(&p.name))).child(cut(div()).flex_1().text_color(l.ink3).child(clean(&p.place)))
                    .child(div().min_w(self.px(58.)).flex_shrink_0().text_right().text_color(l.ink2).child(text::size(p.size)))
                    .on_click(cx.listener(move |v, _, _, cx| v.pick(n, alone, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                        v.open_menu(n, alone, e.position, true, cx);
                        v.in_list = true;
                    })));
            }
            older::Line::More(g, i) => {
                let c = self.older.contents(g, i)?;
                return Some(row.text_color(l.ink3).child(div().w(self.inset_inside() + self.px(14.) + px(8.)).flex_shrink_0()).child(cut(div()).flex_1().child(format!("+ {}", text::files(c.more))))
                    .child(div().min_w(self.px(58.)).flex_shrink_0().text_right().child(text::size(c.more_size))));
            }
        };
        let group = self.older.group(g)?;
        let v = group.versions.get(i)?;
        let (n, alone, on) = (*v.ids.first()?, v.ids.len() == 1, self.older.is_marked(g, i));
        let beside = match self.older.marked_in(g) {
            0 => group.versions.first().is_some_and(|f| f.number == v.number).then(|| say("newest")),
            _ => (!on).then(|| say("stays")),
        };
        let row = self.tells(self.lights_up(row), clean(&v.name));
        Some(self.carries(row, n, alone, true, cx).rounded(px(5.)).when(self.is_lit_line(tree, lit, n), |d| d.bg(l.hover)).hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| v.point_at(n, alone, *on, cx))).when(self.selected == Some(n) && !self.at_head(), |d| d.bg(l.selection).children(self.line_frame(Area::List)))
            // (the arrow of a folder has its place in front of the box, where the lines are set in)
            .child(h_flex().w(self.inset()).h_full().flex_shrink_0().justify_end().children(self.older.contents(g, i).map(|_| {
                let open = self.older.is_unfolded(g, i);
                let arrow = if open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) };
                h_flex().id(("old-in", at)).h_full().flex_shrink_0().justify_center().child(Icon::new(arrow).size(px(14.)).text_color(l.ink3)).on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.unfold_version(g, i, !open, cx);
                }))
            })))
            .when(!self.admin, |d| d.child(if self.older.is_going(g, i) { self.going_sign("old", at) } else { self.tick("old", at, self.older.is_kept(g, i).then_some(needed), on.into(), cx) }))
            .children(self.line_dot(tree, n))
            .child(cut(div()).flex_1().when(on, |d| d.text_color(l.ink2)).child(clean(&v.name)))
            .children(self.cloud_sign("old-cloud", at, n).or_else(|| self.older.is_spared(g, i).then(|| self.spared_sign("old-spared", at))))
            .children(beside.map(|s| div().flex_shrink_0().text_color(l.ink2).child(s)))
            .child(div().w(self.px(76.)).flex_shrink_0().text_right().text_color(l.ink3).child(text::date(v.mtime)))
            .child(div().min_w(self.px(58.)).flex_shrink_0().text_right().child(text::size(v.size)))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| v.press_line(at, n, alone, e, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(n, alone, e.position, true, cx);
                v.in_list = true;
            })))
    }

    /// The line of a group, as in the list of the duplicates.
    fn older_head(&self, at: usize, g: usize, pointed: Option<usize>, row: Stateful<Div>, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let tree = self.tree.as_ref()?;
        let group = self.older.group(g)?;
        let newest = group.versions.first()?;
        let (n, alone) = (*newest.ids.first()?, newest.ids.len() == 1);
        let frees = text::size(group.older(self.settings.keep_newest as usize).iter().map(|v| v.size).sum());
        // (folders are often called by their number alone: then the folder around them says what it is)
        let name = older::plain(&group.title).unwrap_or_else(|| if group.folder == 0 { self.root_name() } else { tree.name(group.folder).into_owned() });
        let doubts: Vec<String> = group.warnings.iter().filter(|w| w.blocks()).map(older::words).collect();
        let hint = [tree.path(group.folder).join(&group.title).to_string_lossy().into_owned(), say("{size} could be freed").replace("{size}", &frees)].into_iter().chain(doubts.iter().cloned())
            .map(|s| s.replace(char::is_control, " ")).collect::<Vec<_>>().join("\n");
        let (open, marked) = (self.older.is_open(g), self.older.marked_in(g));
        let arrow = if open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) };
        let icon = if newest.is_dir { I::Folder } else if !alone { I::Files } else { kind_icon(tree.kind(n)) };
        Some(self.tells(self.lights_up(row), hint).rounded(px(5.)).when(pointed == Some(g), |d| d.bg(l.hover)).when(if self.at_head() { self.selected == Some(n) } else { self.older.chosen() == Some(g) || !open && self.selected == Some(n) }, |d| d.bg(l.selection).children(self.line_frame(Area::List).filter(|_| self.selected == Some(n) && (self.at_head() || !open))))
            .child(Icon::new(arrow).size(px(14.)).text_color(l.ink3))
            .when(!self.admin, |d| d.child(self.group_tick("old-all", at, open || !group.is_doubtful(), cx)))
            .child(Icon::new(icon).size(self.px(15.)).text_color(if newest.is_dir { folder_ink(l) } else { l.ink2 }))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(name.replace(char::is_control, " ")))
            .child(div().flex_shrink_0().text_color(l.ink3).child(format!("× {}", text::count(group.versions.len() as u64)))).children(self.cloud_sign("head-cloud", at, n)).child(div().flex_1())
            .when(marked > 0, |d| d.child(div().flex_shrink_0().text_color(l.accent).child(text::part_of(&text::count(marked as u64), &text::count(group.versions.len() as u64)))))
            .child(div().min_w(self.px(58.)).flex_shrink_0().text_right().child(frees))
            .hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| {
                v.point_at(n, alone, *on, cx);
                // (the next line may say so before this one is left)
                let now = if *on { Some((at, g)) } else { v.over_group.filter(|o| o.0 != at) };
                if now != v.over_group {
                    v.over_group = now;
                    cx.notify();
                }
            }))
            .when(!self.admin, |d| d.on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| v.open_group_menu(g, e.position, cx))))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.older.open(g, !open);
                v.pick(n, alone, cx);
                v.on_head = v.in_list;
                // (the lines below have other places now)
                v.anchor = None;
                cx.notify();
            })))
    }

    // ---- below

    fn foot(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.keys.draws(Area::Below);
        let row = h_flex().flex_shrink_0().h(self.px(28.)).px(px(12.)).gap(px(16.)).border_t_1().border_color(l.divider).text_color(l.ink2).text_size(self.px(12.)).whitespace_nowrap();
        // (once, after an update: until it is pressed or the program is started again)
        let row = row.when(self.updated, |d| d.child(self.reach(h_flex().id("updated")).flex_shrink_0().gap(px(5.)).px(px(6.)).rounded(px(5.)).hover(|s| s.bg(l.hover))
            .child(say("Updated to {version}").replace("{version}", env!("CARGO_PKG_VERSION"))).child("·").child(div().text_color(l.accent).child(say("What's new"))).on_click(cx.listener(|v, _, _, cx| v.show_news(cx)))));
        let row = row.children(self.newer_note(cx));
        let Some(tree) = &self.tree else { return row };
        let m = &self.model;
        let left = if let Some(s) = &self.scan {
            div().min_w_0().overflow_hidden().text_ellipsis().child(format!("{} {}", say("Scanning files…"), self.seen(s)))
        } else {
            let (n, alone) = self.hovered().map(|n| (n, self.hover_alone)).or(self.selected.map(|n| (n, self.alone))).filter(|x| m.totals.shows(tree, x.0)).unwrap_or((self.view, true));
            let pile = m.pile(n, alone);
            let t = pile.map_or_else(|| tree.total(n, &m.totals), |p| p.total);
            // (a path reads from left to right in every language: beside words that do not, in one text, it would take their numbers along)
            let path = m.path(tree, n, alone).to_string_lossy().replace(char::is_control, " ");
            let path = if gpui::layout_rtl() { format!("\u{200e}{path}\u{200e}") } else { path };
            let rest = [Some(text::size(t.size)), tree.is_dir(n).then(|| text::files(t.files as u64)).or_else(|| pile.map(text::numbered))];
            h_flex().min_w_0().gap(px(4.)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(path))
                .children(rest.into_iter().flatten().map(|s| h_flex().flex_shrink_0().gap(px(4.)).child("·").child(s)))
        };
        if let Some(keys) = self.key_hints() {
            return row.child(h_flex().flex_1().min_w_0().overflow_hidden().child(left)).child(keys);
        }
        let took = match &self.outcome {
            Some(Ok(o)) if o.cancelled => Some(say("Stopped, not everything was counted").to_string()),
            // (it was asked for, with administrator rights: so the reason is said)
            Some(Ok(Outcome { fell_back: Some(why), .. })) => Some(format!("{} ({why})", say("The file table could not be read, so every folder was scanned"))),
            Some(Ok(o)) => Some(text::scan_time(o.time)),
            Some(Err(e)) => Some(e.clone()),
            None => None,
        };
        let drive = self.root.as_ref().and_then(|r| self.drives.iter().find(|d| r.starts_with(&d.root)));
        let roomy = self.wide >= ROOMY * l.text;
        row.child(h_flex().flex_1().min_w_0().overflow_hidden().child(left))
            .when(m.root.unread > 0 && self.scan.is_none(), |d| d.child(h_flex().gap(px(5.)).child(Icon::new(I::Lock).size(px(12.)).text_color(l.ink3)).child(if m.root.unread == 1 { say("1 folder could not be read").to_string() } else { say("{n} folders could not be read").replace("{n}", &text::count(m.root.unread as u64)) })))
            .when(self.admin, |d| d.child(h_flex().gap(px(5.)).child(Icon::new(I::ShieldCheck).size(px(12.)).text_color(l.ink3)).child(say("Administrator rights"))
                .when(self.settings.remember, |d| d.child("·").child(say("This scan is not remembered")))))
            .when(self.stale && self.scan.is_none(), |d| d.child(self.reach(h_flex().id("stale")).gap(px(5.)).px(px(6.)).rounded(px(5.)).text_color(l.accent).hover(|s| s.bg(l.hover))
                .child(Icon::new(I::RefreshCw).size(px(12.)).text_color(l.accent)).child(say("It has changed since the scan. Scan again."))
                .when_some(self.stale_by.as_ref(), |d, p| d.tooltip(Self::tip(say("Changed first: {path}").replace("{path}", &p.to_string_lossy().replace(char::is_control, " ")))))
                .on_click(cx.listener(|v, _, _, cx| v.scan_again(cx)))))
            .children(took)
            // (in a narrow window these two are the first to go)
            .when_some(self.since_last().filter(|_| roomy), |d, (diff, since)| d.child(self.reach(h_flex().id("since")).gap(px(4.)).px(px(6.)).rounded(px(5.)).hover(|s| s.bg(l.hover))
                .child(say("{size} since {date}").replace("{size}", &text::change(diff, self.settings.by == By::Files)).replace("{date}", &text::day_or_time(since)))
                .on_click(cx.listener(|v, _, _, cx| v.go_to(Tab::Changes, cx)))))
            .children(drive.filter(|_| roomy).map(|d| format!("{}: {}", say("Used space"), text::size(d.all.saturating_sub(d.free)))))
            .children(drive.map(free_words))
    }

    /// What is chosen, in the tree, on the map or in a list, and the button that sends it to the bin.
    fn chosen(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let row = h_flex().flex_1().min_w_0().gap(px(12.));
        let Some(tree) = &self.tree else { return row };
        let n = target(self.selected, self.at_head()).filter(|&n| !tree.is_gone(n));
        let (why, alone) = (n.map_or_else(|| Some(say("Select files first.").into()), |n| self.why_not(n)), self.alone);
        let can = n.is_some() && why.is_none();
        let what = n.map(|n| {
            let size = self.model.pile(n, alone).map_or_else(|| tree.total(n, &self.model.totals), |p| p.total).size;
            let name = if n == 0 { self.root_name() } else { self.model.name(tree, n, alone).replace(char::is_control, " ") };
            h_flex().min_w_0().gap(px(6.)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name)).child(div().flex_shrink_0().text_color(l.ink3).whitespace_nowrap().child(format!("· {}", text::size(size))))
        });
        row.children(what)
            .child(self.button("chosen-del", Some(I::Trash), say("Move to the Recycle Bin"), can).border_1().border_color(if can { l.border } else { l.divider })
                .when_some(why, |d, why| d.tooltip(Self::tip(why)))
                .on_click(cx.listener(move |v, _, _, cx| if let Some(n) = n.filter(|_| v.age.takes_clicks()) { v.ask_delete(n, alone, cx) })))
            .when(self.admin, |d| d.child(self.button("chosen-normal", Some(I::AppWindow), say("Normal window"), true).border_1().border_color(l.border).tooltip(Self::tip(No::Admin.why())).on_click(cx.listener(|v, _, _, cx| v.leave_admin(cx)))))
    }

    /// The preview on its way from the network.
    fn on_the_net(&self, f: &Fetch, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let (done, all) = f.bytes();
        let what = match () {
            _ if f.is_checking() => say("Verifying…").to_string(),
            _ if all == 0 => say("Connecting…").to_string(),
            _ => format!("{} · {} / {}", say("Downloading rustyfiles {v}").replace("{v}", &f.version()), text::size(done), text::size(all)),
        };
        h_flex().flex_1().min_w_0().gap(px(12.)).child(Icon::new(I::Download).size(self.px(16.)).text_color(l.accent))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(what))
            .child(h_flex().flex_1().min_w(px(60.)).child(self.bar(done as f32 / all.max(1) as f32, l.accent)))
            .child(self.button("fetch-stop", Some(I::CircleX), say("Stop"), !f.is_stopped()).border_1().border_color(l.border).on_click(cx.listener(|v, _, _, cx| {
                v.fetching.iter().for_each(|f| f.stop());
                cx.notify();
            })))
    }

    /// The strip over the last line, the same under every tab: what is chosen. (Always there, so that nothing jumps.)
    fn strip(&self, cx: &Context<Self>) -> Div {
        self.keys.draws(Area::Below);
        let l = &self.look;
        let left = match &self.fetching {
            // (it says where to let go)
            _ if self.carrying.is_some() => h_flex().flex_1().min_w_0().gap(px(12.)).text_color(l.accent).child(Icon::new(I::Trash).size(self.px(16.)).text_color(l.accent))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(say("Drag things here to collect them for the Recycle Bin"))),
            Some(f) => self.on_the_net(f, cx),
            None => self.chosen(cx),
        };
        h_flex().flex_shrink_0().h(self.px(44.)).px(px(12.)).gap(px(12.)).border_t_1().border_color(if self.carrying.is_some() { l.accent } else { l.divider }).bg(l.content)
            .drag_over::<Carried>({
                let lit = l.selection;
                move |s, _, _, _| s.bg(lit)
            })
            .on_drop(cx.listener(|v, c: &Carried, _, cx| {
                (v.carrying, v.hover, v.hover_map) = (None, None, false);
                v.collect(c.node, c.alone, cx);
            }))
            .child(left).when(!self.basket.is_empty(), |d| d.child(self.basket_button(cx))).children(self.back_note(cx)).child(self.bin_button(cx))
    }

    /// How much was collected; a click shows what.
    fn basket_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        self.button("basket", Some(I::Inbox), text::items(self.basket.items.len() as u64), true).border_1().border_color(l.accent)
            .child(div().text_color(l.ink3).child(text::size(self.basket.size()))).child(Icon::new(I::ChevronUp).size(px(13.)).text_color(l.ink3))
            .on_click(cx.listener(|v, _, _, cx| {
                v.over = Some(Over::Basket);
                cx.notify();
            }))
    }

    /// What was collected, line by line, and the one step that moves it all.
    fn collected(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.keys.scrolls(&self.keys.panel_at);
        let can = self.may_delete();
        // (as many as anybody reads; the sum is that of all)
        let rows = self.basket.items.iter().enumerate().take(300).map(|(i, item)| {
            let path = self.tree.as_ref().map(|t| t.path(item.files[0].0)).map(|p| if item.files.len() > 1 { p.with_file_name(&item.name) } else { p }).unwrap_or_default();
            h_flex().id(("kept", i)).w_full().flex_shrink_0().h(self.px(30.)).pl(px(10.)).pr(px(4.)).gap(px(10.)).rounded(px(5.)).when(self.lit_ask_row() == Some(i), |d| d.bg(l.hover))
                .hover_listener_mode(self.hover_mode()).on_hover(cx.listener(move |v, on: &bool, _, cx| v.point_at_row(i, *on, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| v.open_row_menu(i, e.position, cx)))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(item.name.clone()))
                .child(div().flex_shrink_0().text_color(l.ink2).child(text::size(item.size())))
                .tooltip(Self::tip(path.to_string_lossy().replace(char::is_control, " ")))
                .child(self.reach(div().id(("kept-out", i))).size(self.px(24.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(5.)).hover(|s| s.bg(l.selection)).tooltip(Self::tip(say("Remove from the list")))
                    .child(Icon::new(I::X).size(self.px(14.)).text_color(l.ink2)).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                        // (the second click of a double one would take out the next line)
                        if e.click_count() == 1 {
                            v.leave_out(i, cx);
                        }
                    })))
        });
        self.panel().p(px(6.)).w(self.px(470.)).child(h_flex().px(px(10.)).pt(px(8.)).pb(px(4.)).justify_between().text_color(l.ink3).text_size(self.px(12.)).child(say("Collect for the Recycle Bin"))
                .child(format!("{} · {}", text::items(self.basket.items.len() as u64), text::size(self.basket.size()))))
            .child(v_flex().id("kept-rows").max_h(self.px(330.)).overflow_y_scroll().track_scroll(&self.keys.panel_at).children(rows).when(self.basket.items.len() > 300, |d| d.child(div().px(px(10.)).child("…"))))
            .children(self.ask_note.clone().map(|s| div().px(px(10.)).pt(px(6.)).text_color(l.ink2).child(s)))
            .child(h_flex().pt(px(8.)).pb(px(4.)).px(px(4.)).gap(px(8.)).justify_end()
                .child(self.button("kept-clear", None, say("Clear"), true).border_1().border_color(l.border).on_click(cx.listener(|v, _, _, cx| {
                    (v.basket, v.over) = (Basket::default(), None);
                    cx.notify();
                })))
                .child(self.button("kept-go", Some(I::Trash), say("Move to the Recycle Bin"), can).border_1().border_color(if can { l.accent } else { l.divider })
                    .when_some(self.why_nothing(), |d, why| d.tooltip(Self::tip(why)))
                    .on_click(cx.listener(|v, e: &ClickEvent, _, cx| if e.click_count() == 1 { v.ask_delete_basket(cx) }))))
    }

    /// Windows' bin, with what it holds of the scanned drive.
    fn bin_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let own = self.own_drive().map(|d| self.held_on(&d)).unwrap_or(self.all_bins);
        let name = if self.wide / l.text >= 900. { say("Recycle Bin") } else { "" };
        self.button("bin", Some(I::Trash), name, true).tooltip(Self::tip(if self.admin { say("Recycle Bin").to_string() } else { format!("{}\n{}", say("Recycle Bin"), say("Drag things here to collect them for the Recycle Bin")) }))
            .child(div().text_color(l.ink3).child(if self.emptying { "…".to_string() } else { text::size(own.size) }))
            .child(Icon::new(I::ChevronUp).size(px(13.)).text_color(l.ink3))
            .on_click(cx.listener(|v, _, _, cx| v.open_bin(cx)))
    }

    /// What the bin holds, of the scanned drive and of all, and what can be done with it.
    fn bin(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let can = self.may_empty();
        let own = self.own_drive().map(|d| (d.to_string_lossy().trim_end_matches('\\').to_string(), self.held_on(&d), Some(d)));
        let all = (own.as_ref().is_none_or(|o| o.1 != self.all_bins)).then(|| (say("All").to_string(), self.all_bins, None));
        let rows = own.into_iter().chain(all).enumerate().map(|(i, (name, h, root))| {
            let on = can && h.items > 0;
            let what = if h.items == 0 { say("The Recycle Bin is empty").to_string() } else { format!("{} · {}", text::items(h.items), text::size(h.size)) };
            h_flex().w_full().px(px(10.)).py(px(4.)).gap(px(12.)).child(div().w(self.px(64.)).flex_shrink_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(name))
                .child(div().flex_1().min_w_0().text_color(l.ink2).child(what))
                .child(self.button(["bin-own", "bin-all"][i.min(1)], None, say("Empty Recycle Bin"), on).border_1().border_color(if on { l.border } else { l.divider })
                    .when(self.admin, |d| d.tooltip(Self::tip(No::Admin.why())))
                    .on_click(cx.listener(move |v, _, _, cx| if on && v.may_empty() {
                        v.over = Some(Over::EmptyBin(root.clone(), h, false));
                        cx.notify();
                    })))
        });
        self.panel().p(px(6.)).w(self.px(470.)).child(div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Recycle Bin"))).children(rows).children(self.lot_rows(cx))
            // (what is opened from the window with administrator rights would have them too)
            .when(!self.admin, |d| d.child(div().my(px(4.)).h(px(1.)).bg(l.divider)).child(self.reach(h_flex().id("bin-open")).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).hover(|s| s.bg(l.hover))
                .child(Icon::new(I::FolderOpen).size(self.px(16.)).text_color(l.ink2)).child(say("Open")).on_click(cx.listener(|v, _, _, cx| {
                    v.over = None;
                    cx.background_spawn(async { win::open_bin() }).detach();
                    cx.notify();
                }))))
    }

    /// How far the scan is, along the top: known for a drive, whose used space is known.
    fn progress(&self) -> Div {
        let line = div().flex_shrink_0().h(px(2.)).w_full().bg(self.look.divider);
        line.when_some(self.scan_part(), |d, p| d.child(div().h_full().bg(self.look.accent).w(relative(p.clamp(0.01, 1.)))))
    }

    /// How far the scan is: in the file table, or how much of what the drive holds was seen. `None` for a folder, whose size nobody knows.
    fn scan_part(&self) -> Option<f32> {
        let p = &self.scan.as_ref()?.progress;
        p.table().or_else(|| {
            let d = self.drives.iter().find(|d| Some(&d.root) == self.root.as_ref())?;
            Some((p.bytes() as f64 / d.all.saturating_sub(d.free).max(1) as f64) as f32)
        })
    }

    /// Where a list waits for the scan: what it has seen so far.
    fn scanning(&self) -> Div {
        let l = &self.look;
        v_flex().w(self.px(320.)).max_w_full().items_center().gap(px(10.)).text_color(l.ink2).child(say("Scanning files…"))
            .children(self.scan_part().map(|p| h_flex().w_full().child(self.bar(p.clamp(0., 1.), l.accent))))
            .children(self.scan.as_ref().map(|s| div().text_color(l.ink3).child(self.seen(s))))
    }

    fn seen(&self, scan: &Scan) -> String {
        format!("{} · {} · {:.0} s", text::count(scan.progress.entries()), text::size(scan.progress.bytes()), self.started.elapsed().as_secs_f32())
    }

    // ---- over the window

    fn panel(&self) -> Div {
        let l = &self.look;
        v_flex().occlude().rounded(px(10.)).bg(opaque(l)).border_1().border_color(l.border).shadow_lg()
    }

    fn places(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let title = |s: &'static str| div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(s);
        let line = |id: (&'static str, usize)| self.reach(h_flex().id(id)).w_full().px(px(10.)).py(px(7.)).gap(px(12.)).rounded(px(7.)).hover(|s| s.bg(l.hover));
        let shields = self.drives.iter().any(|d| self.is_fast(d));
        let drives = self.drives.iter().enumerate().map(|(i, d)| {
            let used = d.all.saturating_sub(d.free);
            let letter = d.root.to_string_lossy().trim_end_matches('\\').to_string();
            let name = if d.label.is_empty() { letter } else { format!("{} ({letter})", d.label) };
            let sizes = free_words(d);
            let (root, fast) = (d.root.clone(), self.is_fast(d));
            line(("drive", i)).child(Icon::new(if d.network { I::Network } else { I::HardDrive }).size(self.px(20.)).text_color(l.ink2))
                .child(v_flex().flex_1().min_w_0().gap(px(5.))
                    .child(h_flex().justify_between().gap(px(12.)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name)).child(div().flex_shrink_0().text_color(l.ink2).child(sizes)))
                    .child(h_flex().child(self.bar(used as f32 / d.all.max(1) as f32, l.accent))))
                // (the place of the shield stays free, so that all bars are equally long)
                .when(shields && !fast, |row| row.child(div().flex_shrink_0().w(self.px(16.) + px(14.)).h(self.px(30.))))
                .when(fast, |row| {
                    let root = d.root.clone();
                    row.child(self.button(("fast", i), Some(I::ShieldCheck), "", true).tooltip(Self::tip(say("Faster: reads the drive's file table. Windows asks for administrator rights."))).on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.scan_fast(root.clone(), cx);
                    })))
                })
                .on_click(cx.listener(move |v, _, _, cx| v.scan_folder(root.clone(), cx)))
        });
        let recent: Vec<_> = self.settings.recent.iter().filter(|r| !self.drives.iter().any(|d| d.root == **r)).take(4).cloned().collect();
        v_flex().w_full().p(px(6.)).child(title(say("What to scan"))).children(drives)
            .when(!self.admin, |d| d.child(line(("folder", 0)).child(Icon::new(I::FolderOpen).size(self.px(20.)).text_color(l.ink2)).child(say("Choose a folder…")).on_click(cx.listener(|v, _, _, cx| v.pick_folder(cx)))))
            .when(!recent.is_empty(), |d| d.child(title(say("Recent"))).children(recent.into_iter().enumerate().map(|(i, r)| {
                line(("recent", i)).child(Icon::new(I::Folder).size(self.px(20.)).text_color(l.ink2)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(r.to_string_lossy().into_owned()))
                    .on_click(cx.listener(move |v, _, _, cx| v.scan_folder(r.clone(), cx)))
            })))
    }

    fn switch(&self, id: &'static str, name: &'static str, on: bool, cx: &Context<Self>, change: fn(&mut Settings)) -> Stateful<Div> {
        self.switch_row(id, name, on).on_click(cx.listener(move |v, _, _, cx| v.set(change, cx)))
    }

    fn switch_row(&self, id: &'static str, name: &'static str, on: bool) -> Stateful<Div> {
        let l = &self.look;
        self.reach_line(h_flex().id(id)).w_full().flex_shrink_0().h(self.px(30.)).justify_between().gap(px(10.)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name))
            .child(h_flex().w(px(36.)).h(px(20.)).p(px(3.)).rounded_full().when(on, |d| d.justify_end().bg(l.accent)).when(!on, |d| d.border_1().p(px(2.)).border_color(l.ink3)).child(div().size(px(14.)).rounded_full().bg(if on { l.on_accent } else { l.ink2 })))
    }

    /// A thin track with a round thumb, as rustyfiles' settings have it. A click puts the thumb there, a drag and the arrow keys move it.
    /// A small mark across the track shows the default, and a double click puts it back.
    fn slider(&self, i: usize, s: Slider, name: &'static str, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let part = (s.at)(&self.settings).min(s.max) as f32 / s.max as f32;
        let usual = Settings::default();
        let usual_part = (s.at)(&usual).min(s.max) as f32 / s.max as f32;
        let tip = say("Default: {x}. Double-click to put it back.").replace("{x}", &(s.words)(&usual));
        let box_at = Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let (seen, pressed, dragged) = (box_at.clone(), box_at.clone(), box_at);
        let under = move |b: &std::cell::Cell<Bounds<Pixels>>, x: Pixels| s.under(f32::from(x), f32::from(b.get().left()), f32::from(b.get().size.width));
        let focus = self.slider_focus[i].clone().tab_index(Area::Over as isize).tab_stop(true);
        let track = div().id(s.id).relative().w(self.px(170.)).h(px(24.)).flex_shrink_0().cursor_pointer().rounded_full().border_1().border_color(gpui::transparent_black())
            .track_focus(&focus).focus(|d| d.border_color(l.accent)).when(self.keys.has(&focus), |d| d.child(self.brought()))
            // (the events of the mouse do not say where the slider is)
            .child(canvas(move |b, _, _| seen.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().left(px(THUMB / 2.)).right(px(THUMB / 2.)).top(px(9.)).h(px(4.)).rounded_full().bg(l.pressed).child(div().h_full().rounded_full().bg(l.accent).w(relative(part))))
            // (under the thumb, which covers it at the default)
            .child(div().absolute().left(px(THUMB / 2.)).right(px(THUMB / 2.)).top(px(6.)).h(px(10.))
                .child(div().absolute().top_0().left(relative(usual_part)).ml(px(-1.)).w(px(2.)).h_full().rounded_full().bg(l.ink3)))
            .tooltip(Self::tip(tip))
            .child(div().absolute().top(px(3.)).left_0().right(px(THUMB)).h(px(THUMB))
                .child(div().absolute().top_0().left(relative(part)).size(px(THUMB)).rounded_full().bg(opaque(l)).border_1().border_color(l.border).child(div().m(px(3.)).size(px(8.)).rounded_full().bg(l.accent))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&focus, cx);
                v.press_slider(s, under(&pressed, e.position.x), e.click_count, cx);
            }))
            .on_drag(SliderDrag(s.id), |_, _, _, cx| cx.new(|_| Nothing))
            .on_drag_move(cx.listener(move |v, e: &DragMoveEvent<SliderDrag>, _, cx| {
                if e.drag(cx).0 == s.id && !v.put_back {
                    v.slide(s, under(&dragged, e.event.position.x), cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.slid(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.slid(cx)))
            // (before the window's own keys)
            .capture_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                let k = &e.keystroke;
                if !k.modifiers.control && !k.modifiers.alt && let Some(to) = s.key((s.at)(&v.settings), &k.key, k.modifiers.shift) {
                    v.slide(s, to, cx);
                    cx.stop_propagation();
                }
            }))
            // (a key that is held is one change)
            .on_key_up(cx.listener(|v, _, _, cx| v.slid(cx)));
        h_flex().flex_shrink_0().h(self.px(30.)).justify_between().gap(px(10.)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name))
            .child(track).child(div().w(self.px(42.)).flex_shrink_0().text_right().child((s.words)(&self.settings)))
    }

    fn options(&self, cx: &Context<Self>) -> Stateful<Div> {
        self.keys.scrolls(&self.options_at);
        let l = &self.look;
        let s = &self.settings;
        let title = |t: &'static str| div().pt(px(10.)).pb(px(2.)).text_color(l.ink3).text_size(self.px(12.)).child(t);
        let two = |a: Stateful<Div>, b: Option<Stateful<Div>>| h_flex().gap(px(24.)).child(div().flex_1().child(a)).child(div().flex_1().children(b));
        let side = h_flex().h(self.px(34.)).justify_between().child(say("Folder tree")).child(self.choice("side", &if gpui::layout_rtl() { [(false, say("Right")), (true, say("Left"))] } else { [(false, say("Left")), (true, say("Right"))] }, s.tree_right, |v, x, cx| v.set(|s| s.tree_right = x, cx), cx));
        let colors = h_flex().flex_wrap().gap_y(px(6.)).children(Kind::ALL.map(|k| {
            self.reach_line(h_flex().id(("kind", k as usize))).w(relative(0.5)).gap(px(8.)).child(div().size(px(18.)).rounded(px(5.)).bg(s.color(k)).when(self.picking == Some(k), |d| d.border_2().border_color(l.ink))).child(kind_name(k))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.picking = if v.picking == Some(k) { None } else { Some(k) };
                    cx.notify();
                }))
        }));
        let own = LANGS.iter().find(|l| l.code == s.language);
        let line = |i: usize, name: &'static str, on: bool, code: &'static str| self.reach(h_flex().id(("lang", i))).w(relative(0.5)).h(self.px(26.)).px(px(6.)).rounded(px(5.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
            .when(on, |d| d.bg(l.selection)).child(name).on_click(cx.listener(move |v, _, _, cx| v.set(|s| s.language = code.into(), cx)));
        let languages = v_flex().child(self.button("language", Some(I::ChevronDown), own.map_or_else(|| say("Automatic"), |l| l.name), true).on_click(cx.listener(|v, _, _, cx| {
            v.naming = !v.naming;
            cx.notify();
        }))).when(self.naming, |d| d.child(h_flex().flex_wrap().child(line(LANGS.len(), say("Automatic"), own.is_none(), ""))
            .children(LANGS.iter().enumerate().map(|(i, l)| line(i, l.name, own.is_some_and(|o| o.code == l.code), l.code)))));
        let all = v_flex().flex_none().px(px(16.)).pb(px(14.))
            .when_some(self.home_usage.filter(|_| !self.admin), |d, on| d
                .child(title("rustyfiles"))
                .child(self.switch_row("home-usage", say("Show disk usage in a RustyTree tab"), on)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.spawn(async move |this, cx| {
                            let result = cx.background_spawn(async move { crate::page::enable(!on) }).await;
                            let _ = this.update(cx, |v, cx| {
                                match result {
                                    Ok(()) => v.home_usage = Some(!on),
                                    Err(e) => v.over = Some(Over::Problem(Said::new(Tone::Error, say("Error"), e.to_string()))),
                                }
                                cx.notify();
                            });
                        }).detach();
                    })))
                // (nothing tells an add-on whether the rustyfiles it belongs to can do this; the number of a version would be a guess)
                .child(div().pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Only in a rustyfiles whose tabs can show add-ons. Others keep their own view."))))
            .child(title(say("Layout"))).child(side)
            .child(self.switch("s-numbered", say("Show numbered files as one"), s.numbered, cx, |s| s.numbered = !s.numbered))
            .child(title(say("Shown on the map")))
            .child(two(self.switch("s-names", say("Name"), s.names, cx, |s| s.names = !s.names), Some(self.switch("s-sizes", say("Size"), s.sizes, cx, |s| s.sizes = !s.sizes))))
            .child(two(self.switch("s-shares", say("Share"), s.shares, cx, |s| s.shares = !s.shares), Some(self.switch("s-counts", say("Files"), s.counts, cx, |s| s.counts = !s.counts))))
            .child(two(self.switch("s-full", say("Full path"), s.full_paths, cx, |s| s.full_paths = !s.full_paths), None))
            .child(title(say("Columns")))
            .child(two(self.switch("c-share", say("Share"), s.share, cx, |s| s.share = !s.share), Some(self.switch("c-size", say("Size"), s.size, cx, |s| s.size = !s.size))))
            .child(two(self.switch("c-disk", say("On disk"), s.disk, cx, |s| s.disk = !s.disk), Some(self.switch("c-files", say("Files"), s.files, cx, |s| s.files = !s.files))))
            .child(two(self.switch("c-folders", say("Folders"), s.folders, cx, |s| s.folders = !s.folders), Some(self.switch("c-date", say("Modified"), s.date, cx, |s| s.date = !s.date))))
            .child(title(say("Map")))
            .child(self.switch("s-mark", say("Highlight the largest files"), s.mark, cx, |s| s.mark = !s.mark))
            .child(self.switch("s-motion", say("Animations"), s.motion, cx, |s| s.motion = !s.motion))
            .child(h_flex().h(self.px(34.)).justify_between().child(say("Small files")).child(self.choice("small", &[(Small::Auto, say("Auto")), (Small::Every, say("Every file")), (Small::One, say("One block"))], s.small_files, |v, x, cx| v.set(|s| s.small_files = x, cx), cx)))
            .child(self.slider(0, ROUND, say("Corner roundness"), cx))
            .child(self.slider(1, GAPS, say("Spacing"), cx))
            .child(self.slider(2, DEPTH, say("Depth"), cx))
            .child(title(say("File types"))).child(colors)
            .when_some(self.picking, |d, k| d.child(h_flex().pt(px(8.)).gap(px(5.)).flex_wrap().children(SWATCHES.iter().chain([&COLORS[k as usize]]).enumerate().take(14).map(|(i, c)| {
                self.reach_in(div().id(("swatch", i)), l.ink).size(px(20.)).rounded(px(5.)).bg(look::color(c).unwrap_or_default()).when(s.colors[k as usize] == **c, |d| d.border_2().border_color(l.ink)).on_click(cx.listener(move |v, _, _, cx| v.set(|s| s.colors[k as usize] = c.to_string(), cx)))
            }))))
            .when(!self.admin, |d| d.child(title(say("Earlier scans")))
                .child(self.switch("s-remember", say("Remember scans to see what changed"), s.remember, cx, |s| s.remember = !s.remember))
                .child(h_flex().h(self.px(34.)).justify_between().gap(px(10.)).child(div().text_color(l.ink2).child(format!("{} · {}", text::count(self.kept.0), text::size(self.kept.1))))
                    .child(self.button("forget-scans", None, say("Forget the remembered scans"), self.kept.0 + self.returns.held.0 > 0).border_1().border_color(l.border).on_click(cx.listener(|v, _, _, cx| if v.kept.0 + v.returns.held.0 > 0 {
                        v.over = Some(Over::Forget(v.kept.0, v.kept.1));
                        cx.notify();
                    })))))
            .when(!self.admin && recycle::DELETING, |d| d.child(title(say("Clean up"))).child(self.folder_lists(cx)))
            .child(title(say("Language"))).child(languages)
            .when(!self.admin, |d| d.child(title(say("Context menu")))
                .child(self.switch_row("menu", say("Scan with RustyTree"), self.menu).on_click(cx.listener(|v, _, _, cx| v.change_menu(cx)))))
            .when_some(self.fetched.clone().filter(|_| !self.admin), |d, p| {
                let shown = p.to_string_lossy().into_owned();
                d.child(title(say("Preview (Space)"))).child(div().child(say("The preview uses a copy of rustyfiles that was downloaded for it. To remove it, close RustyTree and delete this folder:")))
                    .child(h_flex().gap(px(8.)).child(div().flex_1().min_w_0().text_color(l.ink2).child(shown)).child(self.button("preview-folder", Some(I::FolderOpen), "", true).tooltip(Self::tip(say("Show in folder"))).on_click(cx.listener(move |_, _, _, cx| {
                        let p = p.clone();
                        cx.background_spawn(async move { win::show(&p) }).detach();
                    }))))
            })
            .when_some(self.newer_setting(cx), |d, s| d.child(title(say("New versions"))).child(s))
            .child(h_flex().pt(px(8.)).flex_wrap().justify_between()
                .child(self.button("defaults", Some(I::RotateCcw), say("Reset to defaults"), true).on_click(cx.listener(|v, _, _, cx| v.set(|s| s.choose_as(Settings::default()), cx))))
                .child(self.button("undo", Some(I::Undo2), say("Undo"), !self.before.is_empty())
                    .tooltip(Self::tip(format!("{} (Ctrl+Z)", say("Undo")))).on_click(cx.listener(|v, _, _, cx| v.undo(cx)))))
            .child(h_flex().pt(px(6.)).justify_between()
                .child(h_flex().flex_wrap().gap(px(6.)).min_w_0().text_color(l.ink3).text_size(self.px(12.)).child(concat!("RustyTree ", env!("CARGO_PKG_VERSION")))
                    .when(!self.admin, |d| d.child("·").child(self.reach(div().id("releases")).cursor_pointer().text_color(l.accent).hover(|s| s.underline()).child(say("Releases page"))
                        .tooltip(Self::tip(crate::updates::PAGE)).on_click(cx.listener(|_, _, _, cx| cx.background_spawn(async { win::open_page(crate::updates::PAGE) }).detach())))))
                .child(self.button("news", Some(I::Sparkles), say("What's new"), true).on_click(cx.listener(|v, _, _, cx| v.show_news(cx)))));
        // (the bar says that there is more below)
        self.panel().id("options").relative().w(self.px(420.)).max_h(relative(0.94))
            .child(v_flex().id("options-rows").min_h_0().overflow_y_scroll().track_scroll(&self.options_at).child(all))
            .child(Scrollbar::vertical("options-bar", &self.options_at, ScrollbarMode::Always))
    }

    fn show_news(&mut self, cx: &mut Context<Self>) {
        (self.over, self.updated) = (Some(Over::News), false);
        self.news_at.set_offset(Point::default());
        cx.notify();
    }

    /// The last versions with what changed in them, in English like the file it is from.
    fn news(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let title = |s: &str| div().text_size(self.px(14.)).font_weight(FontWeight::SEMIBOLD).child(s.to_string());
        let mut all = v_flex().w_full().px(px(20.)).pb(px(18.)).gap(px(4.));
        for (i, v) in crate::news::versions().into_iter().take(10).enumerate() {
            let now = v.number == env!("CARGO_PKG_VERSION");
            all = all.child(h_flex().when(i > 0, |d| d.mt(px(12.)).pt(px(12.)).border_t_1().border_color(l.divider)).gap(px(8.)).items_baseline().child(title(v.number).when(now, |d| d.text_color(l.accent))).child(div().text_color(l.ink3).child(v.day.to_string())));
            for (kind, lines) in v.parts {
                all = all.child(div().pt(px(4.)).text_size(self.px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(l.ink2).child(kind.to_string()))
                    .children(lines.into_iter().map(|s| h_flex().items_start().gap(px(8.)).child(div().flex_shrink_0().text_color(l.ink3).child("•")).child(div().flex_1().min_w_0().child(s))));
            }
        }
        // (the numbers and names in it are written from left to right in every language)
        let head = h_flex().flex_shrink_0().px(px(20.)).pt(px(14.)).pb(px(10.)).gap(px(8.)).child(Icon::new(I::Sparkles).size(self.px(16.)).text_color(l.accent)).child(div().flex_1().min_w_0().text_size(self.px(16.)).font_weight(FontWeight::SEMIBOLD).child(say("What's new")))
            .child(self.button("news-close", Some(I::X), "", true).on_click(cx.listener(|v, _, _, cx| v.close_over(cx))));
        self.panel().relative().w(self.px(560.)).max_w(relative(0.94)).max_h(relative(0.8)).child(head)
            .child(v_flex().id("news-rows").min_h_0().overflow_y_scroll().track_scroll(&self.news_at).child(all))
            .child(Scrollbar::vertical("news-bar", &self.news_at, ScrollbarMode::Always))
    }

    fn menu(&self, node: NodeId, alone: bool, in_map: bool, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let Some(tree) = self.tree.clone() else { return div() };
        let dir = tree.is_dir(node);
        let path = tree.path(node);
        let line = |id: &'static str, icon: I, name: SharedString| self.reach(h_flex().id(id)).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover)).child(Icon::new(icon).size(self.px(16.)).text_color(l.ink2)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name));
        let (p1, p2) = (path.clone(), path);
        // (a list that was cut is not called whole)
        let listed = self.model.largest.len();
        let copy_all = if listed < model::LARGEST { say("Copy the whole list").to_string() } else { say("Copy the {n} shown").replace("{n}", &text::count(listed as u64)) };
        self.panel().p(px(5.)).w(self.px(270.))
            .when(in_map, |d| d.child(line("m-tree", I::ListTree, say("Show in the tree").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                v.reveal(node, alone, cx);
            }))))
            .when(dir && node != self.view, |d| d.child(line("m-only", I::ScanEye, say("Show only this folder").into()).on_click(cx.listener(move |v, _, _, cx| v.enter(node, cx)))))
            .when(!self.admin, |d| d.child(line("m-look", I::Eye, say("Preview (Space)").into()).on_click(cx.listener(|v, _, _, cx| {
                v.over = None;
                v.look_inside(false, cx);
            }))))
            .when(!self.admin, |d| d.child(line("m-open", I::FolderOpen, say("Show in folder").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                let p = p1.clone();
                cx.background_spawn(async move { win::show(&p) }).detach();
                cx.notify();
            }))))
            .child(line("m-copy", I::Copy, say("Copy path").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                cx.write_to_clipboard(ClipboardItem::new_string(p2.to_string_lossy().into_owned()));
                cx.notify();
            })))
            // (of a file its folder, where it stands in one of the two lists)
            .children(self.never_folder(node).map(|f| self.never_lines(&[f], cx)).unwrap_or_default())
            .when(self.tab == Tab::Largest && in_map, |d| d.child(line("m-list", I::Copy, copy_all.into()).on_click(cx.listener(|v, _, _, cx| {
                v.over = None;
                if let Some(t) = &v.tree {
                    cx.write_to_clipboard(ClipboardItem::new_string(as_table(t, &v.model)));
                }
                cx.notify();
            }))))
            .when(recycle::DELETING, |d| d.child(div().my(px(4.)).h(px(1.)).bg(l.divider)).map(|d| match self.why_not(node) {
                None => d.child(line("m-del", I::Trash, say("Move to the Recycle Bin").into()).on_click(cx.listener(move |v, _, _, cx| v.ask_delete(node, alone, cx)))),
                Some(why) => d.child(self.no_delete(why)),
            }))
            .when(recycle::DELETING && self.why_not_collect(node).is_none(), |d| d.child(line("m-collect", I::Inbox, say("Collect for the Recycle Bin").into()).on_click(cx.listener(move |v, _, _, cx| v.collect(node, alone, cx)))))
            .when(self.admin, |d| d.child(line("m-normal", I::AppWindow, say("Normal window").into()).on_click(cx.listener(|v, _, _, cx| v.leave_admin(cx)))))
    }

    /// The line of a menu that would delete, where it cannot be pressed. (Never left out without a word: it says why.)
    fn no_delete(&self, why: String) -> Div {
        let l = &self.look;
        h_flex().w_full().items_start().px(px(10.)).py(px(7.)).gap(px(10.)).text_color(l.ink3).child(Icon::new(I::Trash).size(self.px(16.)).text_color(l.ink3))
            .child(v_flex().flex_1().min_w_0().child(say("Move to the Recycle Bin")).child(div().text_size(self.px(12.)).child(why)))
    }

    /// Before the only good version of something goes alone, the question says what it is.
    fn newest_words(&self, going: &[NodeId]) -> Option<String> {
        self.older.newest_of(going).map(|n| say("This is the newest of {n} versions.").replace("{n}", &text::count(n as u64)))
    }

    /// An entry as a row of a question, with its size as the window shows it.
    fn row_of(&self, t: &Tree, n: NodeId) -> ask::Row {
        ask::Row { note: text::size(self.seen_size(t, n, true)).into(), ..plain_row(t, n) }
    }

    /// Why the bin does not take `n`.
    fn refused(&self, n: NodeId, no: &No, less: &str) -> Over {
        Over::Problem(no.said(self.tree.as_ref().map(|t| self.row_of(t, n)), less))
    }

    /// How a question or a message looks; `None` for whatever else can lie over the window.
    fn card(&self, over: &Over) -> Option<Card> {
        let (cancel, move_it) = (say("Cancel"), Some((if self.is_moving() { say("Add to the queue") } else { say("Move to the Recycle Bin") }, false)));
        let after = || vec![say("It can be put back from there. The space is free only once the bin is emptied.").to_string()];
        let moving = |items: String| say("Move {items} to the Recycle Bin?").replace("{items}", &items);
        let counted = |files: &[(NodeId, Checked)]| {
            let (n, size) = files.iter().fold((0, 0), |a, (_, c)| (a.0 + if c.dir { c.files } else { 1 }, a.1 + c.size));
            format!("{} · {}", text::files(n), text::size(size))
        };
        let changed = |again: bool| again.then(|| say("Changed since it was planned").to_string());
        let warns = |c: &[String]| if c.is_empty() { Tone::Bin } else { Tone::Warning };
        let card = match over {
            Over::Check(n, alone) => {
                let t = self.tree.as_ref()?;
                let row = ask::Row { name: self.name_of(*n, *alone).into(), note: text::size(self.seen_size(t, *n, *alone)).into(), node: Some((*n, *alone)), ..plain_row(t, *n) };
                Card { list: Some(List::of(Arc::new(vec![row]))), ..Card::new(Tone::Bin, say("Checking the Recycle Bin…"), cancel) }
            }
            Over::CheckOlder | Over::CheckBasket => Card::new(Tone::Bin, say("Checking the Recycle Bin…"), cancel),
            Over::Delete(n, c, again) => {
                let caution: Vec<_> = self.newest_words(&[*n]).into_iter().chain(changed(*again)).collect();
                // (as it lies there now, not as it was scanned)
                let under = c.path.parent().map_or_else(String::new, |p| p.display().to_string());
                let row = ask::Row { note: text::size(c.size).into(), under: under.into(), ..plain_row(self.tree.as_ref()?, *n) };
                // (the sentence about a main folder says how many)
                let sum = if c.dir && c.main.is_empty() { text::files(c.files) } else { String::new() };
                Card { sum, list: Some(List::of(Arc::new(vec![row]))), after: after(), main: move_it, ..Card::new(warns(&caution), moving(text::items(1)), cancel) }.with_caution(caution).alarmed(whole_words([&**c]))
            }
            Over::DeleteNumbered(g) => {
                let caution: Vec<_> = self.newest_words(&g.files.iter().map(|f| f.0).collect::<Vec<_>>()).into_iter().collect();
                let stay = (g.hidden > 0).then(|| say("The filter hides more of them ({items}): those stay.").replace("{items}", &text::files(g.hidden)));
                let text = [g.folder.join(g.name.replace(char::is_control, " ")).display().to_string()].into_iter().chain(stay).collect();
                let n = text::files(g.files.len() as u64);
                Card { sum: format!("{n} · {}", text::size(g.size)), text, list: Some(List::of(g.rows.clone())), after: after(), main: move_it, ..Card::new(warns(&caution), moving(n), cancel) }.with_caution(caution)
            }
            Over::DeleteOlder(g) => {
                let doubtful = g.rows.first().is_some_and(|r| !r.under.is_empty());
                let sum = format!("{} · {}", text::versions(g.rows.len() as u64), counted(&g.files));
                Card { sum, list: Some(List::of(g.rows.clone())), after: after(), main: move_it, ..Card::new(if doubtful { Tone::Warning } else { Tone::Bin }, say("Move the older versions to the Recycle Bin?"), cancel) }.alarmed(whole_words(g.files.iter().map(|f| &f.1)))
            }
            Over::DeleteCopies(n, frees, _, nodes) => {
                let what = say("{items} ({size}) will be moved to the Recycle Bin. One copy of each file stays where it is.").replace("{items}", &text::files(*n)).replace("{size}", &text::size(*frees));
                let how = say("Right before each move it is checked that the file and a copy that stays are unchanged.");
                let (t, model, nodes) = (self.tree.clone()?, self.model.clone(), nodes.clone());
                let list = List::new(nodes.len(), true, move |i| ask::Row { note: text::size(t.total(nodes[i], &model.totals).size).into(), ..plain_row(&t, nodes[i]) });
                Card { text: vec![what], list: Some(list), after: [vec![how.to_string()], after()].concat(), main: move_it, ..Card::new(Tone::Bin, say("Move the copies to the Recycle Bin?"), cancel) }
            }
            Over::DeleteBasket(g) => {
                Card { sum: counted(&g.files), list: Some(List::of(g.rows.clone())), after: after(), main: move_it, ..Card::new(Tone::Bin, moving(text::items(g.rows.len() as u64)), cancel) }.alarmed(whole_words(g.files.iter().map(|f| &f.1)))
            }
            Over::EmptyBin(root, h, again) => {
                let held = |h: &recycle::Held| format!("{} · {}", text::items(h.items), text::size(h.size));
                let row = |p: &Path, h: &recycle::Held| ask::Row { icon: I::HardDrive, name: p.to_string_lossy().trim_end_matches('\\').to_string().into(), note: held(h).into(), under: "".into(), node: None };
                let list: Vec<_> = match root {
                    Some(r) => vec![row(r, h)],
                    None => self.bins.iter().map(|b| row(&b.0, &b.1)).collect(),
                };
                let sum = if list.len() == 1 { String::new() } else { held(h) };
                let last = vec![say("Everything in the bin will be deleted permanently. This cannot be undone.").to_string()];
                Card { sum, list: Some(List::of(Arc::new(list))), after: last, main: Some((say("Empty Recycle Bin"), true)), ..Card::new(Tone::Warning, say("Empty the Recycle Bin?"), cancel) }.with_caution(changed(*again).into_iter().collect())
            }
            Over::Forget(n, size) => {
                let lists = (self.returns.held.0 > 0).then(|| say("The lists for putting things back from the Recycle Bin go too. The things themselves stay there."));
                let text = [say("Your files stay as they are.")].into_iter().chain(lists).map(String::from).collect();
                Card { sum: format!("{} · {}", text::count(*n), text::size(*size)), text, main: Some((say("Clear"), true)), ..Card::new(Tone::Warning, say("Forget the remembered scans"), cancel) }
            }
            Over::Hidden(n, files, size) => {
                let name = self.tree.as_ref()?.name(*n).into_owned().replace(char::is_control, " ");
                let what = say("“{name}” also holds {items} ({size}) that the filter hides. They would go with it. Show everything first, then delete.")
                    .replace("{items}", &text::files(*files)).replace("{size}", &text::size(*size)).replace("{name}", &name);
                Card { text: vec![what], main: Some((say("Show everything"), false)), ..Card::new(Tone::Warning, say("This folder holds more than you see"), cancel) }
            }
            Over::First => {
                let how = say("A right click on a folder or a drive in Explorer then offers “{name}”. In Windows 11: Shift + right click.").replace("{name}", say("Scan with RustyTree"));
                Card { text: vec![how, say("You can change this in the settings at any time.").into()], main: Some((say("Yes, turn it on"), false)), ..Card::new(Tone::Info, say("Add RustyTree to the menu of folders?"), say("Not now")) }
            }
            Over::GetPreview => {
                let what = say("For the preview, RustyTree first has to download the official portable rustyfiles from GitHub: about {size}, and about {disk} on the disk once unpacked. It gets a folder of its own and is used only for the preview. Nothing is installed.")
                    .replace("{size}", &text::about(fetch::ABOUT)).replace("{disk}", &text::about(fetch::UNPACKED));
                Card { text: vec![what, say("If you have rustyfiles, no download is needed: update it to version 1.3.3 or later, or start RustyTree from it.").into()], main: Some((say("Download"), false)), ..Card::new(Tone::Info, say("Preview (Space)"), say("Not now")) }
            }
            Over::NotFetched(why) => Card { text: vec![(*why).into()], main: Some((say("Releases page"), false)), ..Card::new(Tone::Warning, say("Preview (Space)"), "OK") },
            Over::NotUpdated(why) => Card { text: vec![why.clone(), say("Nothing was changed. The new version is also on the releases page.").into()], main: Some((say("Releases page"), false)), ..Card::new(Tone::Warning, say("RustyTree could not be updated"), "OK") },
            Over::Problem(p) => {
                let text = if p.text.is_empty() { Vec::new() } else { vec![p.text.clone()] };
                Card { text, list: (!p.rows.is_empty()).then(|| List::of(p.rows.clone())), ..Card::new(p.tone, p.title.clone(), "OK") }
            }
            Over::Closing => self.closing_card(),
            Over::Taken(t) => self.taken_card(t),
            Over::Drives | Over::Settings | Over::Filters | Over::Menu { .. } | Over::Group { .. } | Over::Basket | Over::Bin | Over::Earlier(_) | Over::News | Over::Queue => return None,
        };
        let after = card.after.iter().cloned().chain(self.ask_note.clone()).collect();
        Some(self.clouded_card(over, Card { enter_closes: over.enter_closes(), after, ..card }))
    }

    /// The button that does what the question is about was pressed.
    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.over.clone() {
            Some(Over::Delete(n, c, _)) => self.delete(n, &c, cx),
            Some(Over::DeleteNumbered(g)) => self.delete_numbered(&g, cx),
            Some(Over::DeleteOlder(g)) => {
                self.send_off(queue::What::Older(g.files.clone(), g.stay.clone()), cx);
            }
            Some(Over::DeleteCopies(_, _, only, _)) => self.move_copies(only, cx),
            Some(Over::DeleteBasket(g)) => self.send_off(queue::What::Each(g.files.clone()), cx),
            Some(Over::EmptyBin(root, h, _)) => self.empty_bin(root, h, cx),
            Some(Over::Hidden(..)) => {
                self.over = None;
                self.show_everything(window, cx);
            }
            Some(Over::Forget(..)) => self.forget_scans(cx),
            Some(Over::Taken(t)) => self.answer_taken(&t, true, cx),
            Some(Over::Closing) => self.close_window(true, window),
            Some(Over::First) => {
                self.close_over(cx);
                self.do_menu(cx, |label| win::answer_menu(true, label));
            }
            Some(Over::GetPreview) => self.get_preview(cx),
            Some(Over::NotFetched(_)) => {
                self.close_over(cx);
                cx.background_spawn(async { win::open_page(fetch::PAGE) }).detach();
            }
            Some(Over::NotUpdated(_)) => {
                self.close_over(cx);
                cx.background_spawn(async { win::open_page(crate::updates::PAGE) }).detach();
            }
            _ => {}
        }
    }

    /// Before each frame: what is asked now, and what was answered and only fades. That one is gone for everything but the eye.
    fn follow_question(&mut self, window: &mut Window) {
        let now = self.over.as_ref().and_then(|o| Some((std::mem::discriminant(o), self.card(o)?)));
        if let Some((of, card)) = now {
            let scroll = self.shown.take().filter(|s| s.of == of).map_or_else(UniformListScrollHandle::new, |s| s.scroll);
            self.shown = Some(Shown { card, of, scroll });
        } else if let Some(was) = self.shown.take() {
            self.leaving = self.moves().then(|| (was, std::time::Instant::now()));
        }
        // (whatever comes next is there at once)
        if self.over.is_some() || self.leaving.as_ref().is_some_and(|l| ask::seen(l.1.elapsed()).is_none()) {
            self.leaving = None;
        }
        if self.leaving.is_some() {
            window.request_animation_frame();
        }
    }

    /// Whether anything moves here: not when it was turned off in this window or in Windows.
    fn moves(&self) -> bool {
        self.settings.motion && win::animates()
    }

    fn question(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let s = self.shown.as_ref()?;
        let yes = cx.listener(|v, e: &ClickEvent, window, cx| {
            // (the second click of a double one was meant for what lay here before)
            if e.click_count() == 1 {
                v.answer(window, cx);
            }
        });
        let other = cx.listener(|v, e: &ClickEvent, window, cx| if e.click_count() == 1 {
            if matches!(v.over, Some(Over::Closing)) { v.close_window(false, window) } else { v.leave_clouded_out(cx) }
        });
        let no = cx.listener(|v, _: &ClickEvent, _, cx| v.close_over(cx));
        let hands = ask::Hands {
            mode: self.hover_mode(),
            hover: Rc::new(cx.listener(|v, &(i, on): &(usize, bool), _, cx| v.point_at_row(i, on, cx))),
            menu: Rc::new(cx.listener(|v, &(i, at): &(usize, Point<Pixels>), _, cx| v.open_row_menu(i, at, cx))),
            lit: self.lit_ask_row(),
        };
        let card = ask::draw(&s.card, &s.scroll, &self.look, window.viewport_size(), Some([Box::new(yes), Box::new(other), Box::new(no)]), Some(hands), Some((&|d| self.reach_in(d, self.look.ink), self.is_past_cancel())));
        Some(if self.moves() { card.with_animation("ask-in", ask::enter(), |d, t| d.opacity(t).mt(px(10. * (1. - t)))).into_any_element() } else { card.into_any_element() })
    }

    /// The picture of a question that was answered.
    fn going_question(&self, window: &Window) -> Option<Div> {
        let (s, since) = self.leaving.as_ref()?;
        let card = ask::draw(&s.card, &s.scroll, &self.look, window.viewport_size(), None, None, None);
        let whole = shaded(div().absolute().inset_0()).child(card);
        Some(div().absolute().inset_0().opacity(ask::seen(since.elapsed())?).child(ask::Picture(whole.into_any_element())))
    }

    /// A key for the rows of a question.
    fn scroll_question(&self, key: &str) -> bool {
        let Some((s, by)) = self.shown.as_ref().and_then(|s| Some((s, s.card.list.as_ref()?.step(key)?))) else { return false };
        let list = s.scroll.0.borrow().base_handle.clone();
        let (at, most) = (list.offset(), f32::from(list.max_offset().y));
        list.set_offset(gpui::point(at.x, px((f32::from(at.y) - by * self.look.text).clamp(-most, 0.))));
        true
    }

    fn point_at_row(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        // (the next one may say so before this one is left)
        if on || self.ask_row == Some(i) {
            self.ask_row = on.then_some(i);
            cx.notify();
        }
    }

    /// The row that Space means. (Its ground is not left to the pointer: that one is taken for away after a key, until it moves.)
    fn lit_ask_row(&self) -> Option<usize> {
        self.ask_menu.map(|m| m.0).or(self.ask_row)
    }

    fn open_row_menu(&mut self, i: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.asked_entry(i).is_some() {
            self.ask_menu = Some((i, at));
            cx.notify();
        }
    }

    /// The menu of a row of a question: what only looks, and the way to leave it out. Nothing is opened or deleted from here.
    fn row_menu(&self, i: usize, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let ((node, alone), tree) = (self.asked_entry(i)?, self.tree.as_ref()?);
        let path = tree.path(node);
        let line = |id: &'static str, icon: I, name: &'static str| h_flex().id(id).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover)).child(Icon::new(icon).size(self.px(16.)).text_color(l.ink2)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name));
        let (p1, p2) = (path.clone(), path);
        Some(self.panel().p(px(5.)).w(self.px(270.))
            .when(!self.admin, |d| d.child(line("r-look", I::Eye, say("Preview (Space)")).on_click(cx.listener(move |v, _, _, cx| {
                // (the pointer has left the preview that was open: this one is meant)
                v.preview.close();
                v.ask_menu = Some((i, Point::default()));
                v.look_at_row(cx);
            }))).child(line("r-open", I::FolderOpen, say("Show in folder")).on_click(cx.listener(move |v, _, _, cx| {
                v.ask_menu = None;
                let p = p1.clone();
                cx.background_spawn(async move { win::show(&p) }).detach();
                cx.notify();
            }))))
            .child(line("r-copy", I::Copy, say("Copy path")).on_click(cx.listener(move |v, _, _, cx| {
                v.ask_menu = None;
                cx.write_to_clipboard(ClipboardItem::new_string(p2.to_string_lossy().into_owned()));
                cx.notify();
            })))
            // (this closes the question, and nothing was moved)
            .child(line("r-tree", I::ListTree, say("Show in the tree")).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                v.reveal(node, alone, cx);
            })))
            .when(self.over.as_ref().is_some_and(Over::can_leave_out), |d| d.child(div().my(px(4.)).h(px(1.)).bg(l.divider))
                .child(line("r-out", I::X, say("Remove from the list")).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| if e.click_count() == 1 { v.leave_out(i, cx) })))))
    }

    /// That menu where it was asked for, over the question. A press beside it closes only the menu.
    fn row_menu_layer(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let (i, at) = self.ask_menu?;
        let size = window.viewport_size();
        let shut = |button| (button, cx.listener(|v: &mut Self, _: &MouseDownEvent, _, cx| {
            v.ask_menu = None;
            cx.stop_propagation();
            cx.notify();
        }));
        let (left, right) = (shut(MouseButton::Left), shut(MouseButton::Right));
        let held = div().absolute().left(at.x.min(size.width - self.px(282.)).max(px(4.))).top(at.y.min(size.height - self.px(186.)).max(px(4.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        Some(div().absolute().inset_0().occlude().on_mouse_down(left.0, left.1).on_mouse_down(right.0, right.1).child(held.child(self.row_menu(i, cx)?)))
    }

    fn overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let over = self.over.clone()?;
        self.keys.draws(Area::Over);
        let menu = self.row_menu_layer(window, cx);
        let whole = div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| v.close_over(cx)));
        // (a press on the panel is not one beside it)
        let held = |d: Div| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let below = px(rf_ui_bar() + 44. * self.look.text);
        Some(match over {
            Over::Drives => whole.child(held(at_start(div().absolute(), px(76.)).top(below)).child(self.panel().w(self.px(440.)).child(self.places(cx)))),
            // (it begins under the bar: the field can be written in while the list is open)
            Over::Filters => div().absolute().left_0().right_0().bottom_0().top(below).occlude().on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| v.close_over(cx)))
                .child(held(div().absolute().left(self.field_at.origin.x.min(window.viewport_size().width - self.px(312.)).max(px(4.))).top(px(0.))).child(self.filters(cx))),
            Over::Settings => whole.child(held(at_end(div().absolute(), px(12.)).top(below).bottom(px(12.))).child(self.options(cx))),
            Over::Menu { node, alone, at, in_map } => {
                let size = window.viewport_size();
                let x = at.x.min(size.width - self.px(282.)).max(px(4.));
                let more = if self.why_not(node).is_some() { 84. } else { 0. } + if self.never_folder(node).is_some() { 32. } else { 0. };
                let y = at.y.min(size.height - self.px(284. + more)).max(px(4.));
                whole.child(held(div().absolute().left(x).top(y)).child(self.menu(node, alone, in_map, cx)))
            }
            Over::Group { group, at } => {
                let size = window.viewport_size();
                whole.child(held(div().absolute().left(at.x.min(size.width - self.px(282.)).max(px(4.))).top(at.y.min(size.height - self.px(232. + 32. * self.folders_of(group).len() as f32)).max(px(4.)))).child(self.group_menu(group, cx)))
            }
            Over::Earlier(at) => {
                let size = window.viewport_size();
                whole.child(held(div().absolute().left(at.x.min(size.width - self.px(312.)).max(px(4.))).top(at.y.min(size.height - self.px(40. + 32. * self.earlier.len() as f32)).max(px(4.)))).child(self.earlier_menu(cx)))
            }
            Over::Queue => whole.child(held(at_end(div().absolute(), px(12.)).top(below + px(4.) + self.px(moving::LINE))).child(self.queue_panel(cx))),
            Over::Bin => whole.child(held(at_end(div().absolute(), px(12.)).bottom(self.px(76.))).child(self.bin(cx))),
            Over::Basket => whole.child(held(at_end(div().absolute(), px(12.)).bottom(self.px(76.))).child(self.collected(cx))).children(menu),
            Over::News => shaded(whole).child(held(div().size_full().flex().items_center().justify_center()).child(self.news(cx))),
            // (all the others are questions and messages)
            _ => shaded(whole).child(held(div()).child(self.question(window, cx)?)).children(menu),
        })
    }
}

/// The list as a table for a spreadsheet or a letter: the path, the size in bytes and the day.
fn as_table(t: &Tree, m: &Model) -> String {
    m.largest.iter().map(|&(n, size)| format!("{}\t{size}\t{}\r\n", m.path(t, n, false).to_string_lossy().replace(char::is_control, " "), text::date(m.totals.seen(t, n).mtime))).collect()
}

/// The same place, not smaller than `least` each way and not over the map's edge.
fn at_least(r: map::Rect, least: f32, area: gpui::Size<Pixels>) -> map::Rect {
    let one = |at: f32, long: f32, all: f32| if long >= least { (at, long) } else { ((at + (long - least) / 2.).min(all - least).max(0.), least) };
    let ((x, w), (y, h)) = (one(r.x, r.w, f32::from(area.width)), one(r.y, r.h, f32::from(area.height)));
    map::Rect { x, y, w, h }
}

/// Where the larger frame around something tiny goes; `None` where its own frame is large enough to be seen.
fn around_tiny(r: map::Rect, area: gpui::Size<Pixels>) -> Option<map::Rect> {
    (r.w < 14. && r.h < 14.).then(|| at_least(r, 34., area))
}

fn rf_ui_bar() -> f32 {
    f32::from(rf_ui::tokens::caption::HEIGHT)
}

fn kind_icon(k: Kind) -> I {
    match k {
        Kind::Media => I::FileVideoCamera,
        Kind::Image => I::FileImage,
        Kind::Archive => I::FileArchive,
        Kind::Document => I::FileText,
        Kind::Code => I::FileCode,
        Kind::Program => I::AppWindow,
        Kind::Other => I::File,
    }
}

fn kind_name(k: Kind) -> SharedString {
    let name = match k {
        Kind::Media => return format!("{} / {}", say("Videos"), say("Music")).into(),
        Kind::Image => say("Pictures"),
        Kind::Archive => say("Archives"),
        Kind::Document => say("Documents"),
        Kind::Code => say("Code"),
        Kind::Program => say("Programs"),
        Kind::Other => say("Other files"),
    };
    name.into()
}

trait DriveOf {
    fn components_drive(&self) -> Option<String>;
}
impl DriveOf for Path {
    /// `C:` of `C:\\x`.
    fn components_drive(&self) -> Option<String> {
        match self.components().next()? {
            std::path::Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().into_owned()),
            _ => None,
        }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.look.clone();
        self.age.paint();
        // (the settings were closed with a slider held, or with the keyboard on it)
        if !matches!(self.over, Some(Over::Settings)) {
            self.slid(cx);
            if self.slider_focus.iter().any(|f| f.is_focused(window)) {
                window.focus(&self.focus, cx);
            }
        }
        if !cx.has_active_drag() {
            self.carrying = None;
        }
        self.follow_keys(window, cx);
        self.follow_rows();
        self.preview_follows();
        self.wide = f32::from(window.viewport_size().width);
        // (the bars over and under it, and two rows of tabs: reckoned and not measured, for in a low window one of the rows goes)
        self.tidy_high = f32::from(window.viewport_size().height) - rf_ui_bar() - (44. + TABS_HIGH + 44. + 28.) * l.text - self.lines_over();
        if let Some(text) = self.refill.take() {
            self.field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        // (it was asked about what has ended since)
        if matches!(self.over, Some(Over::Closing)) && !self.asks_before_close() || matches!(self.over, Some(Over::Queue)) && !self.is_moving() {
            self.over = None;
        }
        self.ask_later();
        self.count_newer(cx);
        // (the language can change)
        let name = say("Filter");
        if self.named != name {
            self.named = name;
            self.field.update(cx, |f, cx| f.set_placeholder(name, window, cx));
            self.seek_field.update(cx, |f, cx| f.set_placeholder(say("Find in this list"), window, cx));
        }
        // (frames follow one another only while the tiles are on their way)
        match &self.flow {
            Some(f) if f.at(std::time::Instant::now()).is_some() => window.request_animation_frame(),
            _ => self.flow = None,
        }
        let title = TitleBar {
            surface: Surface::Window { background: gpui::transparent_black(), text: l.ink, hover: l.hover, pressed: l.pressed },
            labels: Labels { minimize: say("Minimize"), maximize: say("Maximize"), restore: say("Restore"), close: say("Close") },
            height: rf_ui::tokens::caption::HEIGHT,
            content: h_flex().gap(px(9.)).child(mark(window.scale_factor())).child(div().text_color(l.ink2).child("RustyTree")).into_any_element(),
        };
        let all = v_flex().size_full().relative().bg(l.window).text_color(l.ink).text_size(self.px(13.)).line_height(relative(1.35))
            .track_focus(&self.focus).on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| v.key(e, window, cx)))
            // (before a button of the question takes it for a press)
            .capture_key_down(cx.listener(|v, e: &KeyDownEvent, window, _| if e.keystroke.key == "space" && v.looks_at_rows() { window.prevent_default() }))
            .on_key_up(cx.listener(|v, e: &gpui::KeyUpEvent, _, cx| if e.keystroke.key == "space" { v.space_let_go(cx) }))
            .on_drop(cx.listener(|v, c: &Carried, window, cx| v.let_go(c, window.mouse_position(), cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, e: &gpui::MouseUpEvent, _, cx| v.sweep_ends(e.position.y, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, e: &gpui::MouseUpEvent, _, cx| v.sweep_ends(e.position.y, cx)))
            // (let go where nobody told this window)
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    v.sweep = None;
                }
                if v.hand.moves(e.position) {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|v, _, _, cx| v.back(cx)))
            // (first: it hears a press before every list)
            .child(crate::wheel_pan::in_window(window, cx)).child(self.hears_presses(cx)).when(!crate::page::embedded(), |d| d.child(title));
        self.follow_question(window);
        if self.is_first() {
            let all = all.child(self.first(window, cx)).children(self.overlay(window, cx)).children(self.going_question(window));
            self.keys_missing(window);
            return all;
        }
        let wide = f32::from(window.viewport_size().width);
        let split = self.split();
        let tree = div().w(relative(split)).h_full().flex_shrink_0().min_w_0().child(self.tree(wide * split, cx));
        let right = div().flex_1().min_w_0().h_full().child(self.right(window, cx));
        let edge = self.edge(Edge::Tree, cx);
        let body = h_flex().flex_1().min_h_0().items_stretch()
            .on_drag_move(cx.listener(|v, e: &DragMoveEvent<Edge>, _, cx| if *e.drag(cx) == Edge::Tree {
                let x = f32::from(e.event.position.x - e.bounds.left());
                let part = v.tree_edge(if v.settings.tree_right != gpui::layout_rtl() { f32::from(e.bounds.size.width) - x } else { x });
                v.set_edge(Edge::Tree, part, cx);
            }))
            .on_drop(cx.listener(|v, _: &Edge, _, cx| v.save(cx)));
        let body = if self.settings.tree_right { body.child(right).child(edge).child(tree) } else { body.child(tree).child(edge).child(right) };
        let all = all.child(self.top(cx)).child(self.progress()).children(self.moving_lines(cx)).child(body).when(recycle::DELETING, |d| d.child(self.strip(cx))).child(self.foot(cx)).children(self.overlay(window, cx)).children(self.going_question(window));
        self.keys_missing(window);
        all
    }
}

/// From this width on the last line also says how much of the drive is used, and how much came since the last scan.
const ROOMY: f32 = 1100.;

/// The least height of the map over a list of "Clean up", and of that list with all that stands over and under its lines.
const MAP_LEAST: f32 = 100.;
const LIST_LEAST: f32 = 340.;
/// Two rows of tabs.
const TABS_HIGH: f32 = 84.;
/// So many lines of a list of "Clean up" are there before the map gets any room.
const LINES_LEAST: f32 = 5.;
/// What stands around those lines, until it was measured: in "Older versions", and in "Duplicates".
const AROUND_LINES: [f32; 2] = [210., 270.];
/// The list is beside the map only where it is as high as that.
const BESIDE_LEAST: f32 = 480.;

/// How high a list has to be with `around` in it that is not lines.
fn list_least(around: f32, text: f32) -> f32 {
    (around + (LINES_LEAST * ROW + 8.) * text).max(LIST_LEAST * text)
}

/// How high the map over the list is when it is to have this part of `whole`; `None` where the list, which takes `least`, needs the room itself.
fn map_over_list(whole: f32, part: f32, least: f32, text: f32) -> Option<f32> {
    let high = (whole * part).min(whole - least);
    (high >= MAP_LEAST * text).then_some(high)
}

/// The columns that `left` has room for, in the order in which they are dear to the reader (`None` is that of the duplicates). The size is there also where there is none.
fn fitting(mut left: f32, wanted: impl Iterator<Item = (Option<Column>, f32)>) -> Vec<Option<Column>> {
    wanted.filter(|c| {
        left -= c.1;
        left >= 0. || c.0 == Some(Column::Size)
    }).map(|c| c.0).collect()
}

/// A folder that was read and has nothing in it, not even an empty folder or a link.
fn has_nothing(t: &Tree, folder: NodeId) -> bool {
    t.state(folder) == Some(State::Listed) && t.children(folder).all(|n| t.is_gone(n))
}

/// Where "Clean up" leads: the list that is open, else the one chosen last, and the duplicates where there are no older versions.
fn tidy_tab(now: Tab, copies_last: bool, none_older: bool) -> Tab {
    match now {
        Tab::Copies | Tab::Older => now,
        _ if copies_last || none_older => Tab::Copies,
        _ => Tab::Older,
    }
}

/// A sentence for everything among this that is a main folder of the user, or holds some.
fn whole_words<'a>(going: impl IntoIterator<Item = &'a Checked>) -> Vec<String> {
    going.into_iter().filter(|c| !c.main.is_empty()).map(|c| {
        say("Your whole Windows folder “{name}” would go: {items}.").replace("{items}", &text::files(c.files)).replace("{name}", &c.main.join(", ").replace(char::is_control, " "))
    }).collect()
}

/// The window behind a question, darker.
fn shaded(d: Div) -> Div {
    d.bg(gpui::hsla(0., 0., 0., 0.45)).flex().items_center().justify_center()
}

/// An entry as a row of a question: its name, and the folder it is in.
fn plain_row(t: &Tree, n: NodeId) -> ask::Row {
    let path = t.path(n);
    let words = |s: std::borrow::Cow<str>| SharedString::from(s.replace(char::is_control, " "));
    let icon = if t.is_dir(n) { I::Folder } else { kind_icon(t.kind(n)) };
    ask::Row { icon, name: words(path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()), note: "".into(), under: words(path.parent().unwrap_or(Path::new("")).to_string_lossy()), node: Some((n, true)) }
}

/// What the button under a list says: what it moves, or, with nothing marked, only what it is for.
fn go_words(n: u64, size: u64) -> String {
    if n == 0 { return say("Move to the Recycle Bin").into() }
    say("Move {n} to the Recycle Bin ({size})").replace("{n}", &text::count(n)).replace("{size}", &text::size(size))
}

fn folder_ink(l: &Look) -> Hsla {
    gpui::rgb(if l.dark { 0xE8A33D } else { 0xC27C0E }).into()
}

/// What the button for the older versions does, on names made up for it.
fn keep_example(keep: u32) -> String {
    let stays: Vec<_> = (8 - keep.clamp(1, 3)..=7).map(|n| format!("v0{n}")).collect();
    say("Example: {from} to {to}. Stays: {stays}. Marked: {marked}.").replace("{from}", "shot_v01").replace("{to}", "shot_v07").replace("{stays}", &stays.join(", ")).replace("{marked}", &format!("v01–v0{}", 7 - keep.clamp(1, 3)))
}

/// The program's sign, in the size the screen shows it in: one made smaller by the graphics card would be a blur.
/// (bare pixels, blue green red alpha, made of the `mark-*.png` beside them: the program has no reader of PNG in it, and with the SVG
/// drawn instead it held 16 MB more)
fn mark(scale: f32) -> gpui::Img {
    static SIZES: std::sync::LazyLock<[(f32, Arc<gpui::RenderImage>); 5]> = std::sync::LazyLock::new(|| {
        let bgra = |side: u32, b: &[u8]| {
            let frame = gpui::ImageFrame::from_bgra(side, side, b.to_vec(), Duration::ZERO).expect("four bytes for each pixel");
            (side as f32, Arc::new(gpui::RenderImage::from_frames([frame])))
        };
        [bgra(16, include_bytes!("../assets/mark-16.bgra")), bgra(20, include_bytes!("../assets/mark-20.bgra")), bgra(24, include_bytes!("../assets/mark-24.bgra")),
            bgra(32, include_bytes!("../assets/mark-32.bgra")), bgra(48, include_bytes!("../assets/mark-48.bgra"))]
    });
    let fits = SIZES.iter().find(|s| s.0 >= 16. * scale - 0.5).unwrap_or(&SIZES[4]);
    gpui::img(fits.1.clone()).size(px(16.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_has_its_pixels_in_every_size() {
        for scale in [1., 1.25, 1.5, 2., 3., 4.] {
            mark(scale);
        }
    }

    #[test]
    fn an_edge_leaves_room_on_both_sides() {
        assert_eq!((edge_at(500., 1000., 200., 400.), edge_at(-50., 1000., 200., 400.), edge_at(990., 1000., 200., 400.)), (0.5, 0.2, 0.6));
        // (no room for both: each gets its share)
        // (in the middle a list stands still; at its edge it goes on, faster further out, never by more than a line)
        assert_eq!([200., 0., -400., 400., 9000.].map(|y| edge_step(y, 400., 30.)), [0., -3.75, -30., 3.75, 30.]);
        assert_eq!((edge_at(10., 300., 200., 400.), edge_at(0., 0., 1., 1.)), (200. / 600., 0.5));
    }

    #[test]
    fn the_button_under_a_list_says_what_it_moves_and_is_there_before_that() {
        assert_eq!([go_words(0, 0), go_words(3, 5 << 20)], ["Move to the Recycle Bin".to_string(), "Move 3 to the Recycle Bin (5.0 MB)".into()]);
    }

    #[test]
    fn clean_up_opens_what_was_chosen_and_not_what_only_came_up() {
        assert_eq!([tidy_tab(Tab::Map, false, false), tidy_tab(Tab::Map, false, true), tidy_tab(Tab::Types, true, false)], [Tab::Older, Tab::Copies, Tab::Copies]);
        assert_eq!([tidy_tab(Tab::Older, true, true), tidy_tab(Tab::Copies, false, false)], [Tab::Older, Tab::Copies]);
        // (another folder after one without older versions: the setting was not touched)
        assert!(!Settings::default().copies_last);
    }

    #[test]
    fn a_folder_with_nothing_in_it_is_told_from_one_that_only_has_no_size() {
        let d = std::env::temp_dir().join(format!("rustytree-nothing-{}", std::process::id()));
        std::fs::create_dir_all(d.join("around").join("empty")).unwrap();
        std::fs::write(d.join("no size.txt"), "").unwrap();
        let (tree, _) = Scan::start(&d, Options::default()).wait().unwrap();
        let of = |p: &str| has_nothing(&tree, tree.find(&d.join(p)).unwrap());
        assert_eq!([has_nothing(&tree, 0), of("around"), of(r"around\empty"), of("no size.txt")], [false, false, true, false]);
        // (what went to the bin is no longer in it)
        tree.forget(tree.find(&d.join(r"around\empty")).unwrap());
        assert!(of("around"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn in_a_small_window_the_list_and_the_size_stay() {
        assert_eq!([map_over_list(0., 0.42, 340., 1.), map_over_list(290., 0.42, 340., 1.), map_over_list(439., 0.9, 340., 1.)], [None; 3]);
        assert_eq!([map_over_list(500., 0.42, 340., 1.), map_over_list(1000., 0.42, 340., 1.), map_over_list(1000., 0.9, 340., 1.)], [Some(160.), Some(420.), Some(660.)]);
        // (with larger letters the list needs more)
        assert_eq!(map_over_list(500., 0.42, 425., 1.25), None);
        // (five lines are there with whatever stands around them)
        assert_eq!([list_least(0., 1.), list_least(270., 1.), list_least(270., 1.5)], [340., 428., 510.]);
        let (size, share) = (Some(Column::Size), Some(Column::Share));
        let all = || [(size, 76.), (share, 118.), (Some(Column::Files), 78.)].into_iter();
        assert_eq!([fitting(-200., all()), fitting(100., all()), fitting(200., all())], [vec![size], vec![size], vec![size, share]]);
        // (the column of the duplicates goes before a name does, and nothing narrower comes in its place)
        let beside = || [(size, 76.), (None, COPIES), (Some(Column::Files), 78.)].into_iter();
        assert_eq!([fitting(44., beside()), fitting(160., beside()), fitting(164., beside()), fitting(242., beside())], [vec![size], vec![size], vec![size, None], vec![size, None, Some(Column::Files)]]);
        // (it can be turned off by hand)
        assert!(fitting(0., all().skip(1)).is_empty());
    }

    #[test]
    fn the_line_of_a_group_is_nothing_that_can_be_deleted_and_enter_never_says_yes() {
        assert_eq!([target(Some(4), false), target(Some(4), true), target(None, false)], [Some(4), None, None]);
        assert!([Over::Problem(Said::new(Tone::Info, "x", "")), Over::NotFetched("x"), Over::Hidden(1, 1, 1), Over::DeleteCopies(1, 1, None, Rc::default()), Over::CheckOlder, Over::CheckBasket, Over::EmptyBin(None, recycle::Held::default(), false)].iter().all(Over::enter_closes));
        assert!(![Over::Settings, Over::Basket, Over::First, Over::GetPreview].iter().any(Over::enter_closes));
    }

    #[test]
    fn a_row_left_out_takes_only_its_own_files_with_it() {
        // (three rows: one file, a sequence of three, one file)
        let (files, each) = (["a", "s1", "s2", "s3", "b"], [1, 3, 1]);
        assert_eq!([0, 1, 2].map(|i| without(&files, &each, |x| x == i)), [vec!["s1", "s2", "s3", "b"], vec!["a", "b"], vec!["a", "s1", "s2", "s3"]]);
        assert_eq!([0, 1, 2].map(|i| without_one(&each, |x| x == i)), [vec![3, 1], vec![1, 1], vec![1, 3]]);
        // the versions that stay for each file go along with it, and so does the row
        let row = |name: &'static str| ask::Row { icon: I::File, name: name.into(), note: "".into(), under: "".into(), node: None };
        let stays = |n: usize| -> copies::Stays { Arc::new(vec![Arc::default(); n]) };
        let g = GoingOlder { files: Vec::new(), stay: vec![stays(1), stays(2), stays(2), stays(2), stays(3)], rows: Arc::new(vec![row("a"), row("s"), row("b")]), each: each.to_vec() };
        let left = without(&g.stay, &g.each, |x| x == 1);
        assert_eq!(left.iter().map(|s| s.len()).collect::<Vec<_>>(), [1, 3]);
        // the last one cannot be left out: that is what Cancel is for
        let of = |n: u32| Over::DeleteCopies(n as u64, 0, None, Rc::new((0..n).collect()));
        assert_eq!([of(1), of(2), Over::Basket, Over::CheckBasket, Over::Problem(Said::new(Tone::Info, "x", ""))].map(|o| o.can_leave_out()), [false, true, true, false, false]);
    }

    #[test]
    fn only_questions_messages_and_what_was_collected_have_rows_to_look_at() {
        assert!([Over::Basket, Over::CheckOlder, Over::DeleteCopies(1, 1, None, Rc::default()), Over::Problem(Said::new(Tone::Info, "x", ""))].iter().all(Over::has_rows));
        assert!(![Over::Settings, Over::Drives, Over::Filters, Over::Bin, Over::News, Over::Group { group: 0, at: Point::default() }].iter().any(Over::has_rows));
    }

    #[test]
    fn a_double_click_puts_a_slider_back_to_its_default() {
        let usual = Settings::default();
        for s in [ROUND, GAPS, DEPTH] {
            let at = (s.at)(&usual);
            assert_eq!([s.press(7, 1), s.press(7, 2), s.press(7, 3)], [(7, false), (at, true), (at, true)]);
            // (the default is one of the slider's own places, so that it comes back whole)
            let mut settings = Settings::default();
            (s.put)(&mut settings, 9);
            (s.put)(&mut settings, at);
            assert!(settings == usual, "{}", s.id);
        }
        assert_eq!([ROUND, GAPS, DEPTH].map(|s| (s.words)(&usual)), ["0", "100%", "12"]);
    }

    #[test]
    fn a_slider_has_its_ends_and_every_place_between() {
        for s in [ROUND, GAPS, DEPTH] {
            // (the thumb's middle is half a thumb from the ends)
            assert_eq!((s.under(0., 100., 170.), s.under(108., 100., 170.), s.under(262., 100., 170.), s.under(900., 100., 170.)), (0, 0, s.max, s.max));
            let mut settings = Settings::default();
            for p in 0..=s.max {
                let x = 108. + 154. * p as f32 / s.max as f32;
                assert_eq!(s.under(x, 100., 170.), p);
                (s.put)(&mut settings, p);
                assert_eq!((s.at)(&settings), p);
            }
            assert_eq!([s.key(0, "left", false), s.key(0, "end", false), s.key(s.max, "up", true), s.key(s.max, "home", false), s.key(s.max, "right", false), s.key(1, "a", false)], [Some(0), Some(s.max), Some(s.max), Some(0), Some(s.max), None]);
            assert_eq!((s.key(9, "pagedown", false), s.key(9, "left", true)), (Some(9 - s.big), Some(9 - s.big)));
        }
        assert_eq!((ROUND.max, GAPS.max as f32 / 4., DEPTH.max + 1), (12, 3., 40));
    }

    #[test]
    fn space_looks_at_what_the_pointer_is_on_unless_the_arrows_were_used_last() {
        assert_eq!(look_at(Some(6), Some(7), false), Some(6));
        assert_eq!(look_at(Some(6), Some(7), true), None);
        assert_eq!(look_at(Some(7), Some(7), false), None, "it is chosen already");
        assert_eq!(look_at(None, Some(7), false), None, "the pointer is elsewhere");
        assert_eq!((look_at(Some(6), None, false), look_at(Some(6), None, true)), (Some(6), Some(6)));
        assert_eq!(look_at::<u32>(None, None, false), None);
    }

    #[test]
    fn a_frame_around_something_tiny_can_be_seen_and_stays_on_the_map() {
        let area = gpui::size(px(100.), px(80.));
        let r = |x, y, w, h| map::Rect { x, y, w, h };
        assert_eq!(at_least(r(20., 20., 30., 15.), 14., area), r(20., 20., 30., 15.));
        assert_eq!(at_least(r(50., 40., 2., 30.), 14., area), r(44., 40., 14., 30.));
        assert_eq!(at_least(r(98., 1., 2., 2.), 14., area), r(86., 0., 14., 14.));
        // the larger one only where both sides are short: a long strip is seen
        assert_eq!(around_tiny(r(50., 40., 2., 30.), area), None);
        assert_eq!(around_tiny(r(50., 40., 14., 14.), area), None);
        assert_eq!(around_tiny(r(50., 40., 4., 6.), area), Some(r(35., 26., 34., 34.)));
        assert_eq!(around_tiny(r(98., 1., 2., 2.), area), Some(r(66., 0., 34., 34.)));
    }
}
