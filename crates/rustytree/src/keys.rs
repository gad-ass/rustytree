//! The window by the keyboard alone. Tab goes from one part of it to the next, and the arrows through what is in that part: the lines of the
//! tree, the tiles of the map, the lines of a list, or buttons side by side. Over the window Tab and the arrows go through the buttons there and
//! nowhere else. What shows where the keyboard is, is drawn only for somebody who uses it: a press of the mouse takes all of it away.

use std::cell::Cell;
use std::mem::{Discriminant, discriminant};

use gpui::ElementId;

use super::*;

/// The parts of the window, in the order of Tab. The number is also the one GPUI sorts what it can focus by; 0 is everything else.
#[repr(isize)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Area {
    Tree = 1,
    Map,
    /// What stands over a list of "Clean up", or of the changes.
    Tools,
    List,
    /// Under such a list: the button that moves what is marked.
    Go,
    /// The strip and the last line.
    Below,
    Top,
    /// What goes to the bin, over the views.
    Lines,
    Tabs,
    /// Whatever lies over the window.
    Over,
}

const AREAS: [Area; 10] = [Area::Tree, Area::Map, Area::Tools, Area::List, Area::Go, Area::Below, Area::Top, Area::Lines, Area::Tabs, Area::Over];

impl Area {
    fn of(f: &FocusHandle) -> Option<Area> {
        AREAS.into_iter().find(|a| *a as isize == f.tab_index)
    }
}

/// As many buttons as one frame may bring that were not there before. More of them wait for the next frame.
const SPARE: usize = 160;
/// An arrow that is held comes again sooner than that.
const RESTS: Duration = Duration::from_millis(150);

pub(super) struct Keys {
    /// Somebody uses the keyboard.
    on: bool,
    /// The arrows go through the map, and not through the tree.
    map: bool,
    /// The tile they came to, and how deep they go: beside a file of the folder shown, the next folder can have many levels.
    level: Option<(NodeId, u8)>,
    /// What is being drawn.
    drawn: Cell<Area>,
    handles: RefCell<HashMap<ElementId, FocusHandle>>,
    spare: RefCell<Vec<FocusHandle>>,
    short: Cell<bool>,
    /// What has the keyboard in this frame.
    focused: Option<FocusHandle>,
    /// What had it in each part, for when it comes there again.
    last: [Option<FocusHandle>; AREAS.len()],
    /// What had it before something came to lie over the window.
    before: Option<FocusHandle>,
    over: Option<Discriminant<Over>>,
    /// The button that had it is gone, or off: from that part Tab goes on.
    lost: Option<Area>,
    /// What gets the keyboard is to be scrolled to.
    bring: Rc<Cell<bool>>,
    /// What scrolls in the part that is drawn.
    scroll: RefCell<Option<ScrollHandle>>,
    /// The lists of the bin and of what waits for it, and that of the types.
    pub(super) panel_at: ScrollHandle,
    pub(super) types_at: ScrollHandle,
    /// What was chosen in the folders that were shown, of this tree.
    chosen: HashMap<(NodeId, bool), (NodeId, bool)>,
    chosen_of: Option<Arc<Tree>>,
    /// How many steps the arrows made, to know whether one was the last.
    steps: u64,
}

impl Keys {
    pub(super) fn new() -> Keys {
        Keys {
            on: false, steps: 0, map: false, level: None, drawn: Cell::new(Area::Top), handles: RefCell::default(), spare: RefCell::default(), short: Cell::new(false), focused: None, last: std::array::from_fn(|_| None),
            before: None, over: None, lost: None, bring: Rc::default(), scroll: RefCell::default(), panel_at: ScrollHandle::new(), types_at: ScrollHandle::new(), chosen: HashMap::new(), chosen_of: None,
        }
    }

    /// From here on what is drawn belongs to that part.
    pub(super) fn draws(&self, a: Area) {
        self.drawn.set(a);
        *self.scroll.borrow_mut() = None;
    }

    pub(super) fn scrolls(&self, s: &ScrollHandle) {
        *self.scroll.borrow_mut() = Some(s.clone());
    }

    /// It has the keyboard, and somebody uses that.
    pub(super) fn has(&self, f: &FocusHandle) -> bool {
        self.on && self.focused.as_ref() == Some(f)
    }

    fn handle(&self, id: ElementId) -> Option<FocusHandle> {
        if let Some(f) = self.handles.borrow().get(&id) {
            return Some(f.clone());
        }
        let new = self.spare.borrow_mut().pop();
        match &new {
            Some(f) => _ = self.handles.borrow_mut().insert(id, f.clone()),
            None => self.short.set(true),
        }
        new
    }
}

/// The part Tab goes to. `all`: those that are there, in their order.
fn next_area(all: &[Area], now: Area, back: bool) -> Option<Area> {
    if back { all.iter().rev().find(|a| **a < now).or(all.last()) } else { all.iter().find(|a| **a > now).or(all.first()) }.copied()
}

/// The next of so many, and around.
fn around(now: Option<usize>, all: usize, back: bool) -> usize {
    match now {
        Some(i) if back => (i + all - 1) % all,
        Some(i) => (i + 1) % all,
        None => if back { all - 1 } else { 0 },
    }
}

/// The tile on that side of the one at `at`. Of the map as it is at that level: each folder there whole, and the files of the levels above.
fn beside(tiles: &[map::Tile], at: usize, level: u8, key: &str) -> Option<usize> {
    let a = tiles[at].rect;
    let (ax, ay) = (a.x + a.w / 2., a.y + a.h / 2.);
    tiles.iter().enumerate().filter(|(i, t)| *i != at && !t.key().1 && (t.depth == level || t.depth < level && t.what == What::Leaf)).filter_map(|(i, t)| {
        let r = t.rect;
        // (how far its near edge is, and how far beside the middle of this one it lies)
        let (gap, side) = match key {
            "left" => (a.x - (r.x + r.w), ay.clamp(r.y, r.y + r.h) - ay),
            "right" => (r.x - (a.x + a.w), ay.clamp(r.y, r.y + r.h) - ay),
            "up" => (a.y - (r.y + r.h), ax.clamp(r.x, r.x + r.w) - ax),
            _ => (r.y - (a.y + a.h), ax.clamp(r.x, r.x + r.w) - ax),
        };
        (gap > -2.).then_some((gap + side.abs() * 2., i))
    }).min_by(|x, y| x.0.total_cmp(&y.0)).map(|x| x.1)
}

/// How far to scroll so that what lies from `top` to `end` is between `from` and `to`, with a little room around it.
fn scroll_by(top: f32, end: f32, from: f32, to: f32) -> f32 {
    const ROOM: f32 = 12.;
    if top - ROOM < from { from - top + ROOM } else if end + ROOM > to { (to - end - ROOM).max(from - top + ROOM) } else { 0. }
}

/// The key in the order things are read.
fn read_way(key: &str) -> &str {
    match key {
        "left" if gpui::layout_rtl() => "right",
        "right" if gpui::layout_rtl() => "left",
        key => key,
    }
}

fn is_plain(k: &gpui::Keystroke) -> bool {
    !k.modifiers.modified()
}

impl View {
    // ---- what it goes through

    /// Something that can be pressed: with the keyboard too. Where it is among the others follows from when it is drawn.
    pub(super) fn reach(&self, d: Stateful<Div>) -> Stateful<Div> {
        self.reach_by(d, self.look.accent, 0.)
    }

    /// For a line with nothing around its words: the frame keeps off them.
    pub(super) fn reach_line(&self, d: Stateful<Div>) -> Stateful<Div> {
        self.reach_by(d, self.look.accent, 6.)
    }

    /// The same with a frame of that colour, for what has the usual one as its ground.
    pub(super) fn reach_in(&self, d: Stateful<Div>, ring: Hsla) -> Stateful<Div> {
        self.reach_by(d, ring, 0.)
    }

    fn reach_by(&self, mut d: Stateful<Div>, ring: Hsla, off: f32) -> Stateful<Div> {
        let Some(f) = d.interactivity().element_id.clone().and_then(|id| self.keys.handle(id)) else { return d };
        let area = self.keys.drawn.get();
        let f = f.tab_index(area as isize).tab_stop(true);
        let has = self.keys.has(&f);
        let root = self.focus.clone();
        // (a press of the mouse leaves the keyboard where it would be without all this)
        let d = d.track_focus(&f).on_any_mouse_down(move |_, window, cx| if !window.default_prevented() {
            if area != Area::Over {
                window.focus(&root, cx);
            }
            window.prevent_default();
        });
        if has { d.child(self.key_frame(ring).left(px(-off)).right(px(-off)).child(self.brought())) } else { d }
    }

    pub(super) fn key_frame(&self, c: Hsla) -> Div {
        div().absolute().inset_0().rounded(px(5.)).border_2().border_color(c)
    }

    /// Lies over what has the keyboard, and scrolls to it once.
    pub(super) fn brought(&self) -> impl IntoElement + use<> {
        let (bring, scroll) = (self.keys.bring.clone(), self.keys.scroll.borrow().clone());
        canvas(move |b, window, cx| {
            let Some(s) = scroll.filter(|_| bring.take()) else { return };
            let room = s.bounds();
            let by = scroll_by(f32::from(b.top()), f32::from(b.bottom()), f32::from(room.top()), f32::from(room.bottom()));
            if by != 0. {
                let at = s.offset();
                s.set_offset(gpui::point(at.x, (at.y + px(by)).clamp(-s.max_offset().y, px(0.))));
                // (what is asked for while it is drawn is not heard)
                window.defer(cx, |window, _| window.refresh());
            }
        }, |_, _, _, _| {}).absolute().size_full()
    }

    /// Before each frame.
    pub(super) fn follow_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let mut spare = self.keys.spare.borrow_mut();
            let missing = SPARE - spare.len();
            spare.extend((0..missing).map(|_| cx.focus_handle()));
        }
        let now = self.over.as_ref().map(discriminant);
        if now != self.keys.over {
            let was = std::mem::replace(&mut self.keys.over, now);
            let has = window.focused(cx).filter(|f| Area::of(f).is_some());
            self.keys.panel_at.set_offset(Point::default());
            if was.is_none() {
                self.keys.before = has.clone();
            }
            match self.keys.before.clone().filter(|_| now.is_none() && self.keys.on) {
                Some(f) => window.focus(&f, cx),
                None if has.is_some() => window.focus(&self.focus, cx),
                None => {}
            }
            if now.is_none() {
                self.keys.before = None;
            }
        }
        self.keys.focused = window.focused(cx);
        if let Some((f, a)) = self.keys.focused.as_ref().and_then(|f| Some((f, Area::of(f)?))).filter(|x| x.1 != Area::Over) {
            self.keys.last[a as usize - 1] = Some(f.clone());
        }
    }

    /// After it: more came at once than there were handles for.
    pub(super) fn keys_missing(&self, window: &Window) {
        if self.keys.short.take() {
            window.request_animation_frame();
        }
    }

    /// What had the keyboard is not there any more.
    pub(super) fn keys_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.lost = self.keys.focused.as_ref().and_then(Area::of).filter(|a| *a != Area::Over);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Hears every press of the mouse, also one on what lies over the window.
    pub(super) fn hears_presses(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        canvas(|_, _, _| {}, move |_, _, window, _| {
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| if phase == gpui::DispatchPhase::Capture {
                let _ = this.update(cx, |v, cx| v.mouse_takes_over(window, cx));
            });
        }).absolute().size_0()
    }

    fn mouse_takes_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hand.presses() {
            cx.notify();
        }
        if !self.keys.on {
            return;
        }
        (self.keys.on, self.keys.map, self.keys.level, self.keys.lost, self.keys.before) = (false, false, None, None, None);
        if window.focused(cx).is_some_and(|f| Area::of(&f).is_some()) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The keyboard is used: from now on it is seen where it is.
    pub(super) fn keys_used(&mut self) {
        (self.keys.on, self.keys.lost) = (true, None);
        self.hand.types();
        // (what the pointer happens to rest on is not meant any more. A line that goes out of sight with this key would not say that the
        // pointer left it)
        (self.hover, self.hover_map, self.over_group, self.over_files) = (None, false, None, None);
    }

    // ---- where it is

    /// The part the arrows are about while no button has the keyboard.
    fn own_area(&self) -> Area {
        match () {
            _ if self.over.is_some() => Area::Over,
            _ if self.keys.map && self.has_map() => Area::Map,
            _ if self.in_list && self.has_lines() => Area::List,
            _ => Area::Tree,
        }
    }

    fn area_now(&self) -> Area {
        self.keys.focused.as_ref().and_then(Area::of).unwrap_or_else(|| self.own_area())
    }

    pub(super) fn is_on_map(&self) -> bool {
        self.keys.map && self.has_map()
    }

    fn has_map(&self) -> bool {
        !self.model.tiles.is_empty() && (self.tab == Tab::Map || matches!(self.tab, Tab::Older | Tab::Copies | Tab::Changes) && !self.is_low())
    }

    /// A list whose lines are chosen, and not pressed like buttons.
    fn has_lines(&self) -> bool {
        !matches!(self.tab, Tab::Map | Tab::Types)
    }

    /// All the buttons that can have the keyboard, in the order of Tab.
    fn stops(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        let was = window.focused(cx);
        window.focus(&self.focus, cx);
        let mut all: Vec<FocusHandle> = Vec::new();
        loop {
            window.focus_next(cx);
            match window.focused(cx) {
                // (around; or there are none, and it stayed)
                Some(f) if f != self.focus && !all.contains(&f) => all.push(f),
                _ => break,
            }
        }
        window.focus(was.as_ref().unwrap_or(&self.focus), cx);
        all.retain(|f| Area::of(f).is_some());
        all
    }

    // ---- Tab

    pub(super) fn tab_key(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let all = self.stops(window, cx);
        let lost = self.keys.lost;
        self.keys_used();
        self.ask_menu = None;
        cx.notify();
        if self.over.is_some() {
            return self.step_over(&all, back, window, cx);
        }
        let mut areas: Vec<Area> = all.iter().filter_map(Area::of).filter(|a| *a != Area::Over).collect();
        areas.push(Area::Tree);
        areas.extend(self.has_map().then_some(Area::Map));
        areas.extend((self.has_lines() && !self.steps().is_empty()).then_some(Area::List));
        areas.sort_unstable();
        areas.dedup();
        // (from the field over everything to what it filters, and from that over a list to the list)
        let now = match () {
            _ if self.typing => if back { Area::Lines } else { Area::Tabs },
            _ if self.seeking => if back { Area::List } else { Area::Tools },
            _ => window.focused(cx).as_ref().and_then(Area::of).or(lost).unwrap_or_else(|| self.own_area()),
        };
        let Some(to) = next_area(&areas, now, back) else { return };
        match to {
            Area::Tree => {
                (self.keys.map, self.in_list) = (false, false);
                if self.selected.is_none() && let Some(r) = self.model.rows.get(1).or(self.model.rows.first()).filter(|r| !r.files && self.age.takes_clicks()) {
                    (self.selected, self.alone) = (Some(r.node), !r.pile);
                }
            }
            Area::Map => {
                (self.keys.map, self.in_list) = (true, false);
                if self.tile_now().is_none() {
                    self.step_on_map("", cx);
                }
            }
            Area::List if self.has_lines() => {
                self.keys.map = false;
                self.go_in_list(cx);
            }
            _ => {
                let of: Vec<_> = all.into_iter().filter(|f| f.tab_index == to as isize).collect();
                let last = self.keys.last[to as usize - 1].clone().filter(|f| of.contains(f));
                let Some(f) = last.as_ref().or(of.first()) else { return };
                self.keys.bring.set(true);
                return window.focus(f, cx);
            }
        }
        window.focus(&self.focus, cx);
    }

    /// The next button of what lies over the window.
    fn step_over(&mut self, all: &[FocusHandle], back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let of: Vec<_> = all.iter().filter(|f| f.tab_index == Area::Over as isize).collect();
        if of.is_empty() {
            return;
        }
        let has = window.focused(cx).and_then(|f| of.iter().position(|o| **o == f));
        // (under a question Cancel has the frame from the start, and it is the last one)
        let now = has.or_else(|| self.over.as_ref().is_some_and(Over::enter_closes).then(|| of.len() - 1));
        self.keys.bring.set(true);
        window.focus(of[around(now, of.len(), back)], cx);
        cx.notify();
    }

    // ---- the other keys

    /// What lies over the window has rows that can be looked at.
    pub(super) fn looks_at_rows(&self) -> bool {
        self.over.as_ref().is_some_and(Over::has_rows)
    }

    /// A key while something lies over the window; false when it is none of these.
    pub(super) fn key_over(&mut self, k: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !is_plain(k) {
            return false;
        }
        let has = window.focused(cx).is_some_and(|f| Area::of(&f) == Some(Area::Over));
        let key = read_way(&k.key);
        match key {
            // (that presses it, once the key is let go)
            "enter" => has,
            // (where there are rows it is the preview of the one under the pointer, and presses nothing)
            "space" => has && !self.looks_at_rows(),
            "up" | "down" | "pageup" | "pagedown" | "home" | "end" if matches!(self.over, Some(Over::News)) => {
                let page = f32::from(self.news_at.bounds().size.height) * 0.9;
                let by = match key { "up" => 48., "down" => -48., "pageup" => page, "pagedown" => -page, "home" => f32::MAX, _ => f32::MIN };
                let at = self.news_at.offset();
                self.news_at.set_offset(gpui::point(at.x, px((f32::from(at.y) + by).clamp(-f32::from(self.news_at.max_offset().y), 0.))));
                cx.notify();
                true
            }
            "up" | "down" if self.shown.as_ref().is_some_and(|s| s.card.list.as_ref().is_some_and(|l| l.scrolls())) => false,
            "up" | "down" | "left" | "right" => {
                self.ask_menu = None;
                let all = self.stops(window, cx);
                self.keys_used();
                self.step_over(&all, matches!(key, "up" | "left"), window, cx);
                true
            }
            _ => false,
        }
    }

    /// A key while a button of the window has the keyboard.
    pub(super) fn key_on_button(&mut self, k: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(f) = window.focused(cx).filter(|f| is_plain(k) && Area::of(f).is_some()) else { return false };
        let back = match read_way(&k.key) {
            "left" | "up" => true,
            "right" | "down" => false,
            // (that presses it, once the key is let go; and nothing is deleted from somewhere else than where it is chosen)
            "enter" | "space" | "delete" => return true,
            _ => return false,
        };
        let of: Vec<_> = self.stops(window, cx).into_iter().filter(|o| o.tab_index == f.tab_index).collect();
        self.keys_used();
        let at = of.iter().position(|o| *o == f).and_then(|i| if back { i.checked_sub(1) } else { Some(i + 1) });
        if let Some(to) = at.and_then(|i| of.get(i)) {
            self.keys.bring.set(true);
            window.focus(to, cx);
        }
        cx.notify();
        true
    }

    // ---- the map

    fn tile_now(&self) -> Option<usize> {
        let n = self.selected?;
        // (one of the numbered files has no tile of its own)
        let n = self.tree.as_ref().and_then(|t| self.model.totals.piles().around(t, n)).unwrap_or(n);
        self.model.tiles.iter().position(|t| t.key() == (n, false))
    }

    /// An arrow: to the tile on that side. From nowhere, or from what has no tile, to the largest one.
    pub(super) fn step_on_map(&mut self, key: &str, cx: &mut Context<Self>) {
        // (the map of a folder that was just opened is still being worked out)
        if self.model_view != self.view {
            return;
        }
        let m = self.model.clone();
        let (to, level) = match self.tile_now() {
            Some(i) => {
                let t = &m.tiles[i];
                let level = self.keys.level.filter(|l| l.0 == t.node).map_or(t.depth, |l| l.1.max(t.depth));
                (beside(&m.tiles, i, level, key), level)
            }
            None => (m.tiles.iter().enumerate().filter(|(_, t)| t.depth == 1 && !t.key().1).max_by(|a, b| a.1.rect.area().total_cmp(&b.1.rect.area())).map(|x| x.0), 1),
        };
        if let Some(t) = to.map(|i| &m.tiles[i]) {
            self.keys.level = Some((t.node, level));
            self.come_to(t.node, false, false, cx);
        }
    }

    // ---- the lists

    fn list_handle(&self) -> &UniformListScrollHandle {
        match self.tab { Tab::Largest => &self.list, Tab::Copies => &self.copies_list, Tab::Changes => &self.changes_list, _ => &self.older_list }
    }

    /// The line of the list that is chosen.
    fn line_now(&self) -> Option<usize> {
        let all = self.steps();
        let is_it = |x: &&(usize, NodeId, bool, bool)| Some(x.1) == self.selected;
        all.iter().find(|x| is_it(x) && x.3 == self.on_head).or_else(|| all.iter().find(is_it)).map(|x| x.0)
    }

    /// The keyboard comes to the list: to what is chosen in it, else to the first line in sight.
    fn go_in_list(&mut self, cx: &mut Context<Self>) {
        if self.line_now().is_some() {
            self.in_list = true;
            return;
        }
        let high = if self.tab == Tab::Changes { CHANGED_ROW } else { ROW };
        let first = (-f32::from(self.list_handle().0.borrow().base_handle.offset().y) / f32::from(self.px(high))).ceil().max(0.) as usize;
        let all = self.steps();
        if let Some(&(line, ..)) = all.iter().find(|x| x.0 >= first).or(all.last()) {
            self.choose_line(line, cx);
        }
    }

    fn choose_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some((_, n, alone, head)) = self.steps().into_iter().find(|x| x.0 == line) else { return };
        self.step_to(line, n, alone, head, cx);
    }

    /// An arrow came to that line.
    pub(super) fn step_to(&mut self, line: usize, n: NodeId, alone: bool, head: bool, cx: &mut Context<Self>) {
        self.come_to(n, alone, true, cx);
        self.on_head = head && self.in_list;
        if let (Tab::Older, Some(older::Line::Head(g) | older::Line::Version(g, _) | older::Line::Inside(g, ..))) = (self.tab, self.older.lines.get(line)) {
            self.older.choose(*g);
        }
        self.list_handle().scroll_to_item(line, ScrollStrategy::Nearest);
    }

    /// An arrow in the tree or on the map came to that: what the list had chosen no longer has frames beside it.
    pub(super) fn leave_group(&mut self, n: NodeId) {
        if self.tab == Tab::Older {
            let to = self.tree.as_ref().and_then(|t| self.outwards(t, n).find_map(|n| self.older.group_of(n)));
            self.older.leave(to);
        }
    }

    /// Chooses what an arrow came to. The tree goes along at once where it has a row for it. To open it down to there the rows and the tiles
    /// are worked out anew: that waits until the arrow rests, or a key held down in a large scan would drag all that behind it.
    fn come_to(&mut self, n: NodeId, alone: bool, in_list: bool, cx: &mut Context<Self>) {
        if !self.age.takes_clicks() {
            return;
        }
        (self.selected, self.alone, self.in_list, self.on_head, self.seek, self.looked_at) = (Some(n), alone, in_list, false, None, None);
        if !in_list {
            self.leave_group(n);
        }
        self.keys.steps += 1;
        let rows = &self.model.rows;
        if let Some(i) = rows.iter().position(|r| self.is_row_of(r, n)) {
            self.rows.scroll_to_item(i, ScrollStrategy::Nearest);
        } else {
            if let Some(i) = self.lit_row().and_then(|n| rows.iter().position(|r| r.node == n && !r.files)) {
                self.rows.scroll_to_item(i, ScrollStrategy::Nearest);
            }
            let (step, scan) = (self.keys.steps, self.number);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RESTS).await;
                let _ = this.update(cx, |v, cx| if (v.keys.steps, v.number, v.selected) == (step, scan, Some(n)) {
                    let (in_list, on_head) = (v.in_list, v.on_head);
                    v.reveal(n, alone, cx);
                    (v.in_list, v.on_head) = (in_list, on_head);
                });
            }).detach();
        }
        cx.notify();
    }

    /// In the lists of "Clean up" the arrows to the sides open a group and close it, and go from its lines to the group. False elsewhere.
    pub(super) fn fold_in_list(&mut self, on: bool, cx: &mut Context<Self>) -> bool {
        if !self.in_list || !matches!(self.tab, Tab::Older | Tab::Copies) || !self.age.takes_clicks() {
            return false;
        }
        let Some(line) = self.line_now() else { return false };
        cx.notify();
        let head = if self.tab == Tab::Copies {
            match self.copies.lines[line] {
                Line::Head(g) => {
                    if self.copies.is_open(g) != on {
                        self.copies.open(g, on);
                        // (the lines below have other places now)
                        self.anchor = None;
                    }
                    return true;
                }
                Line::File(g, _) => self.copies.lines.iter().position(|l| matches!(*l, Line::Head(h) if h == g)),
            }
        } else {
            match self.older.lines[line] {
                older::Line::Head(g) => {
                    if self.older.is_open(g) != on {
                        self.older.open(g, on);
                        self.older.choose(g);
                        self.anchor = None;
                    }
                    return true;
                }
                older::Line::Version(g, v) if self.older.contents(g, v).is_some() && self.older.is_unfolded(g, v) != on => {
                    self.unfold_version(g, v, on, cx);
                    return true;
                }
                older::Line::Version(g, _) => self.older.lines.iter().position(|l| *l == older::Line::Head(g)),
                older::Line::Inside(g, v, _) => self.older.lines.iter().position(|l| *l == older::Line::Version(g, v)),
                _ => None,
            }
        };
        if let Some(line) = head.filter(|_| !on) {
            self.choose_line(line, cx);
        }
        true
    }

    /// The box of the line that is chosen in "Clean up". (Space alone is the preview there, as everywhere.)
    pub(super) fn mark_line(&mut self, cx: &mut Context<Self>) {
        if !self.in_list || self.admin || !self.age.takes_clicks() {
            return;
        }
        let Some((at, is)) = self.line_now().and_then(|at| Some((at, self.tick_at(at)?))) else { return };
        self.keys_used();
        self.tick_line(at, is);
        cx.notify();
    }

    // ---- back

    /// The selection of the folder that is left.
    pub(super) fn keep_chosen(&mut self) {
        if self.chosen_is_old() {
            self.keys.chosen.clear();
            self.keys.chosen_of = self.tree.clone();
        }
        if let Some(n) = self.selected {
            self.keys.chosen.insert((self.view, self.loose.is_some()), (n, self.alone));
        }
    }

    fn chosen_is_old(&self) -> bool {
        match (&self.keys.chosen_of, &self.tree) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => true,
        }
    }

    /// Back, or up, with a key: what was chosen there is chosen again, else the folder one comes from.
    pub(super) fn leave_folder(&mut self, up: bool, cx: &mut Context<Self>) {
        let from = self.view;
        let was = (self.view, self.loose.is_some());
        if up { self.up(cx) } else { self.back(cx) }
        if (self.view, self.loose.is_some()) == was {
            return;
        }
        let there = |n: NodeId| n != self.view && self.within(n, self.view) && self.tree.as_ref().is_some_and(|t| !t.is_gone(n));
        let kept = self.keys.chosen.get(&(self.view, self.loose.is_some())).copied().filter(|x| !self.chosen_is_old() && there(x.0));
        if let Some((n, alone)) = kept.or(Some((from, false)).filter(|x| there(x.0))) {
            self.reveal(n, alone, cx);
        }
    }

    // ---- how it looks

    /// Around the part of the window the arrows go through.
    pub(super) fn area_frame(&self, a: Area) -> Option<Div> {
        (self.keys.on && !self.is_first() && self.area_now() == a).then(|| div().absolute().inset(px(2.)).rounded(px(6.)).border_2().border_color(self.look.accent.opacity(0.75)))
    }

    /// Around the line that is chosen there.
    pub(super) fn line_frame(&self, a: Area) -> Option<Div> {
        (self.keys.on && self.area_now() == a).then(|| self.key_frame(self.look.ink))
    }

    /// The tile that is chosen stands out more.
    pub(super) fn lights_tile(&self) -> bool {
        self.keys.on && self.area_now() == Area::Map
    }

    /// Another button of a question than the one that closes it has the keyboard.
    pub(super) fn is_past_cancel(&self) -> bool {
        let cancel = self.keys.handles.borrow().get(&ElementId::from("ask-no")).cloned();
        self.keys.on && self.keys.focused.as_ref().is_some_and(|f| Area::of(f) == Some(Area::Over) && cancel.as_ref() != Some(f))
    }

    /// The keys that do something where the keyboard is, for the last line, as long as it is used. As many as there is room for.
    pub(super) fn key_hints(&self) -> Option<Div> {
        let l = &self.look;
        if !self.keys.on || self.is_first() {
            return None;
        }
        let folds: (&[&'static str], _) = (if gpui::layout_rtl() { &["→", "←"] } else { &["←", "→"] }, say("Close, open"));
        let lines: (&[&'static str], _) = (&["↑", "↓"], say("Choose"));
        let tab: (&[&'static str], _) = (&["Tab"], say("Next area"));
        // (in some languages it names its other keys in brackets)
        let back = say("Back").split(" (").next().unwrap_or_default();
        let open: [(&[&'static str], &'static str); 3] = [(&["Enter"], say("Open")), (&["Backspace"], back), (&["Space"], say("Preview"))];
        let bin: Option<(&[&'static str], _)> = (recycle::DELETING && !self.admin).then(|| (&["Del"] as &[_], say("Recycle Bin")));
        let mut all = match self.area_now() {
            Area::Over => vec![(&["Tab"] as &[_], say("Choose")), (&["Esc"], say("Close"))],
            Area::Tree => vec![tab, lines, folds],
            Area::Map => vec![tab, (&["←", "↑", "↓", "→"], say("Choose"))],
            Area::List if self.has_lines() => {
                let tidy = matches!(self.tab, Tab::Older | Tab::Copies);
                let mut all = vec![tab, lines];
                all.extend((tidy && !self.admin).then(|| (&["Shift", "Space"] as &[_], say("Mark"))));
                all.extend(tidy.then_some(folds));
                all
            }
            Area::List => vec![tab, lines],
            _ => vec![tab, (&["←", "→"], say("Choose"))],
        };
        if matches!(self.area_now(), Area::Tree | Area::Map | Area::List) && !(self.area_now() == Area::List && !self.has_lines()) {
            all.extend(open);
            all.extend(bin);
        }
        // (the rest of the line is for what is chosen)
        let mut left = self.wide / l.text * 0.62 - 24.;
        all.retain(|(keys, what)| {
            left -= keys.iter().map(|k| start::about_wide(k) + 16.).sum::<f32>() + start::about_wide(what) + 20.;
            left >= 0.
        });
        let cap = |k: &'static str| div().px(px(5.)).rounded(px(4.)).border_1().border_color(l.border).bg(l.card).text_color(l.ink).child(k);
        Some(h_flex().flex_shrink_0().gap(px(14.)).children(all.into_iter().map(|(keys, what)| h_flex().gap(px(4.)).children(keys.iter().map(|k| cap(k))).child(div().pl(px(2.)).child(what)))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_goes_through_the_parts_that_are_there_and_around() {
        let map = [Area::Tree, Area::Map, Area::Below, Area::Top, Area::Tabs];
        assert_eq!([Area::Tree, Area::Map, Area::Tabs].map(|a| next_area(&map, a, false)), [Some(Area::Map), Some(Area::Below), Some(Area::Tree)]);
        assert_eq!([Area::Tree, Area::Below].map(|a| next_area(&map, a, true)), [Some(Area::Tabs), Some(Area::Map)]);
        // from a part that went meanwhile it goes on to what comes after it
        assert_eq!([next_area(&map, Area::Go, false), next_area(&map, Area::Go, true)], [Some(Area::Below), Some(Area::Map)]);
        assert_eq!(next_area(&[], Area::Tree, false), None);
    }

    #[test]
    fn every_part_has_its_own_number() {
        assert!(AREAS.iter().enumerate().all(|(i, a)| *a as usize == i + 1));
    }

    #[test]
    fn from_cancel_the_next_button_is_the_first_one() {
        assert_eq!([around(Some(2), 3, false), around(Some(2), 3, true), around(Some(0), 3, true), around(None, 3, false), around(None, 3, true), around(Some(0), 1, false)], [0, 1, 2, 0, 2, 0]);
    }

    #[test]
    fn what_has_the_keyboard_is_scrolled_to_and_no_further() {
        assert_eq!([scroll_by(50., 80., 0., 100.), scroll_by(20., 50., 0., 100.), scroll_by(-30., 0., 0., 100.), scroll_by(120., 150., 0., 100.)], [0., 0., 42., -62.]);
        // of something higher than the room its beginning is seen
        assert_eq!(scroll_by(120., 400., 0., 100.), -108.);
    }

    #[test]
    fn the_arrows_go_to_the_tile_on_that_side() {
        let t = |node, x, y, w, h, depth, what| map::Tile { node, rect: map::Rect { x, y, w, h }, depth, what };
        let folder = What::Folder { header: true };
        // one folder with two files on the left, and on the right a file over a folder with one
        let all = [t(1, 0., 0., 100., 100., 1, folder), t(2, 2., 20., 48., 78., 2, What::Leaf), t(3, 50., 20., 48., 78., 2, What::Leaf), t(4, 100., 0., 50., 50., 1, What::Leaf), t(5, 100., 50., 50., 50., 1, folder), t(6, 102., 70., 46., 28., 2, What::Leaf)];
        let go = |from: usize, level, key| beside(&all, from, level, key).map(|i| all[i].node);
        assert_eq!([go(0, 1, "right"), go(0, 1, "left"), go(3, 1, "down"), go(3, 1, "left"), go(4, 1, "up")], [Some(4), None, Some(5), Some(1), Some(4)]);
        // at the second level the files there, and the ones over them that lie beside
        assert_eq!([go(1, 2, "right"), go(2, 2, "left"), go(5, 2, "up")], [Some(3), Some(2), Some(4)]);
        // from a file of the folder shown it goes on at the level it came with
        assert_eq!([go(3, 2, "left"), go(3, 2, "down")], [Some(3), Some(6)]);
    }
}
