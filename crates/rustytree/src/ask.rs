//! The questions and messages over the window. They look like the dialogs of rustyfiles (its prompt.rs, dialog_motion.rs): a small symbol in
//! the title's line, all under it from the same edge, what it is about as rows, and the button that does it before the one that closes.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{Animation, AnyElement, App, MouseButton, Point, Bounds, ClickEvent, ContentMask, Div, Element, ElementId, FontWeight, GlobalElementId, HoverListenerMode, Hsla, InspectorElementId, LayoutId, Pixels, SharedString, Size, Stateful,
    UniformListScrollHandle, Window, div, px, uniform_list};
use rf_ui::scrollbar::{Scrollbar, ScrollbarMode};
use rf_ui::tokens::{motion, radius};
use rf_ui::{Icon, IconName as I, h_flex, v_flex};
use rustytree_scan::NodeId;

use crate::flow::slow;
use crate::look::{Look, opaque};

/// What the symbol by the title says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    /// Nothing is wrong.
    Info,
    /// It is about the Recycle Bin, from which things can be put back.
    Bin,
    /// It cannot be taken back, it is the newest there is, or it was not done.
    Warning,
    /// One of the user's main folders would go whole.
    Alarm,
    /// It was tried and it failed.
    Error,
}

impl Tone {
    fn symbol(self) -> I {
        match self {
            Tone::Info => I::Info,
            Tone::Bin => I::Trash,
            Tone::Warning | Tone::Alarm => I::TriangleAlert,
            Tone::Error => I::CircleX,
        }
    }

    fn color(self, l: &Look) -> Hsla {
        match self {
            Tone::Info => l.accent,
            Tone::Bin | Tone::Warning => l.caution(),
            Tone::Alarm | Tone::Error => l.danger,
        }
    }
}

/// One of the things it is about: its size at the right, and under the name where it is, or what is the matter with it.
#[derive(Clone)]
pub struct Row {
    pub icon: I,
    pub name: SharedString,
    pub note: SharedString,
    pub under: SharedString,
    /// The entry it is, to be looked at or shown elsewhere; `true`: that one alone, also where it stands for numbered ones too.
    pub node: Option<(NodeId, bool)>,
}

/// What the rows tell the window: the pointer comes to one or leaves it, and a right click on one.
#[derive(Clone)]
pub struct Hands {
    pub mode: HoverListenerMode,
    pub hover: Rc<dyn Fn(&(usize, bool), &mut Window, &mut App)>,
    pub menu: Rc<dyn Fn(&(usize, Point<Pixels>), &mut Window, &mut App)>,
    /// The one under the pointer, or whose menu is open.
    pub lit: Option<usize>,
}

/// Left and right of the text of a row.
const ROW_PAD: f32 = 8.;

/// Those rows. There can be thousands: only the ones in sight are made.
#[derive(Clone)]
pub struct List {
    len: usize,
    row: Rc<dyn Fn(usize) -> Row>,
    /// Something stands under the names.
    tall: bool,
}

impl List {
    /// Eight rows and half of the next one, or five of the high ones.
    const MAX_H: f32 = 8.5 * 24.;

    pub fn new(len: usize, tall: bool, row: impl Fn(usize) -> Row + 'static) -> List {
        List { len, row: Rc::new(row), tall }
    }

    pub fn of(rows: Arc<Vec<Row>>) -> List {
        List::new(rows.len(), rows.iter().any(|r| !r.under.is_empty()), move |i| rows[i].clone())
    }

    /// The entry a row is.
    pub fn node(&self, i: usize) -> Option<(NodeId, bool)> {
        (i < self.len).then(|| (self.row)(i).node).flatten()
    }

    fn row_h(&self) -> f32 {
        if self.tall { 40. } else { 24. }
    }

    fn high(&self) -> f32 {
        (self.len as f32 * self.row_h()).min(Self::MAX_H)
    }

    pub fn scrolls(&self) -> bool {
        self.len as f32 * self.row_h() > Self::MAX_H
    }

    /// How far a key moves it, for a text of the usual size; `None`: it is none of its keys.
    pub fn step(&self, key: &str) -> Option<f32> {
        let page = Self::MAX_H - self.row_h();
        Some(match key {
            _ if !self.scrolls() => return None,
            "up" => -self.row_h(),
            "down" => self.row_h(),
            "pageup" => -page,
            "pagedown" => page,
            "home" => f32::MIN,
            "end" => f32::MAX,
            _ => return None,
        })
    }

    fn draw(&self, l: &Look, scroll: &UniformListScrollHandle, hands: Option<Hands>) -> Div {
        let (list, look, scrolls) = (self.clone(), l.clone(), self.scrolls());
        let rows = uniform_list("ask-list", self.len, move |range: Range<usize>, _, _| range.map(|i| list.draw_row(i, &look, scrolls, hands.as_ref())).collect::<Vec<_>>());
        // (the ground of the row under the pointer reaches a little beyond the text on both sides)
        div().relative().flex_shrink_0().mx(px(-ROW_PAD)).h(px(self.high() * l.text)).child(rows.size_full().track_scroll(scroll))
            .when(scrolls, |d| d.child(Scrollbar::list("ask-list-bar", scroll, ScrollbarMode::Always)))
    }

    fn draw_row(&self, i: usize, l: &Look, scrolls: bool, hands: Option<&Hands>) -> AnyElement {
        let r = (self.row)(i);
        let size = |v: f32| px(v * l.text);
        let cut = |d: Div| d.min_w_0().truncate();
        let tip = SharedString::from(if r.under.is_empty() { r.name.to_string() } else { format!("{}\n{}", r.name, r.under) });
        h_flex().id(("ask-row", i)).w_full().h(size(self.row_h())).gap(px(8.)).items_center().px(px(ROW_PAD)).rounded(radius::SMALL)
            // (the scroll bar's place)
            .when(scrolls, |d| d.pr(px(16. + ROW_PAD)))
            .when_some(hands.filter(|_| r.node.is_some()).cloned(), |d, h| {
                let (ground, menu) = (l.hover, h.menu);
                d.when(h.lit == Some(i), |d| d.bg(ground)).hover_listener_mode(h.mode).on_hover(move |on, window, cx| (h.hover)(&(i, *on), window, cx))
                    .on_mouse_down(MouseButton::Right, move |e, window, cx| menu(&(i, e.position), window, cx))
            })
            .child(Icon::new(r.icon).size(size(16.)).text_color(l.ink2))
            .child(v_flex().flex_1().min_w_0().child(cut(div()).font_weight(FontWeight::SEMIBOLD).text_color(l.ink).child(r.name))
                .when(!r.under.is_empty(), |d| d.child(cut(div()).text_size(size(12.)).child(r.under))))
            .child(div().flex_shrink_0().whitespace_nowrap().text_size(size(12.)).child(r.note))
            .tooltip(move |_, cx| rf_ui::tooltip::text(&tip, cx))
            .into_any_element()
    }
}

/// A message: something could not be done, or not all of it.
#[derive(Clone)]
pub struct Said {
    pub tone: Tone,
    pub title: String,
    pub text: String,
    pub rows: Arc<Vec<Row>>,
}

impl Said {
    pub fn new(tone: Tone, title: &str, text: impl Into<String>) -> Said {
        let (title, text) = (as_title(title), text.into());
        // (never the same twice)
        let text = if as_title(&text) == title { String::new() } else { text };
        Said { tone, title, text, rows: Arc::default() }
    }

    /// Rows with a reason under each; one that all of them have is said once, over them.
    pub fn of_each(tone: Tone, title: &str, mut rows: Vec<Row>) -> Said {
        let why = rows.first().map(|r| r.under.clone()).filter(|w| rows.iter().all(|r| r.under == *w)).unwrap_or_default();
        if !why.is_empty() {
            rows.iter_mut().for_each(|r| r.under = SharedString::default());
        }
        Said::new(tone, title, why.to_string()).about(rows)
    }

    pub fn about(mut self, rows: impl IntoIterator<Item = Row>) -> Said {
        self.rows = Arc::new(rows.into_iter().collect());
        self
    }
}

/// A sentence as a title: without the dot at its end.
fn as_title(s: &str) -> String {
    s.trim_end_matches(['.', '。', '।', '։', '។']).to_string()
}

/// What a question or a message shows, without what its buttons do: the picture of one that was answered still needs it.
#[derive(Clone)]
pub struct Card {
    pub tone: Tone,
    pub title: String,
    /// How many, and how much: one line under the title.
    pub sum: String,
    /// What has to be seen before anything is answered.
    pub caution: Vec<String>,
    /// Over the rows, and under them.
    pub text: Vec<String>,
    pub list: Option<List>,
    pub after: Vec<String>,
    /// The button that does it, and whether it is red: it cannot be taken back, or it takes a main folder.
    pub main: Option<(&'static str, bool)>,
    /// Another way to do it, between that and the one that closes; under what has to be seen first when there is some, as it answers that.
    pub other: Option<&'static str>,
    pub close: &'static str,
    /// Enter presses the one that closes.
    pub enter_closes: bool,
}

impl Card {
    pub fn new(tone: Tone, title: impl Into<String>, close: &'static str) -> Card {
        Card { tone, title: title.into(), sum: String::new(), caution: Vec::new(), text: Vec::new(), list: None, after: Vec::new(), main: None, other: None, close, enter_closes: true }
    }

    pub fn with_caution(self, caution: Vec<String>) -> Card {
        Card { caution, ..self }
    }

    /// `whole`: a sentence for each main folder of the user that would go. Then it warns as strongly as it can, with nothing more to do.
    pub fn alarmed(mut self, mut whole: Vec<String>) -> Card {
        if !whole.is_empty() {
            whole.append(&mut self.caution);
            (self.tone, self.caution, self.main) = (Tone::Alarm, whole, self.main.map(|m| (m.0, true)));
        }
        self
    }
}

pub type Press = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type Reach<'a> = &'a dyn Fn(Stateful<Div>) -> Stateful<Div>;

/// `press`: what the button that does it does, the other one, and the one that closes; none for a picture, and no `hands` either.
/// `keys`: makes a button one that the keyboard comes to, and whether it is at another one than that which closes.
pub fn draw(c: &Card, scroll: &UniformListScrollHandle, l: &Look, room: Size<Pixels>, press: Option<[Press; 3]>, hands: Option<Hands>, keys: Option<(Reach, bool)>) -> Div {
    let size = |v: f32| px(v * l.text);
    let [main, other, close] = press.map_or([None, None, None], |p| p.map(Some));
    let button = |id: &'static str, name: &'static str, fill: Option<(Hsla, Hsla)>, ring: bool| {
        let (ground, ink) = fill.unwrap_or((l.hover, l.ink));
        h_flex().id(id).flex_shrink_0().justify_center().min_w(size(96.)).h(size(32.)).px(px(16.)).rounded(radius::SMALL).whitespace_nowrap().cursor_pointer().bg(ground).text_color(ink)
            .map(|d| if ring { d.border_2().border_color(l.ink) } else if fill.is_some() { d } else { d.border_1().border_color(l.border) })
            .map(|d| if fill.is_some() { d.hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.8)) } else { d.hover(|s| s.bg(l.pressed)) })
            .child(name).map(|d| match keys {
                Some((reach, _)) => reach(d),
                None => d,
            })
    };
    let does = c.main.map(|(name, for_good)| {
        // (white on the light theme's red, which is too dark for black letters)
        let fill = if for_good { (l.danger, if l.danger.l < 0.6 { gpui::white() } else { gpui::black() }) } else { (l.accent, l.on_accent) };
        button("ask-yes", name, Some(fill), false).when_some(main, |d, f| d.on_click(f))
    });
    let otherwise = c.other.map(|name| button("ask-other", name, None, false).when_some(other, |d, f| d.on_click(f)));
    let (aside, otherwise) = if c.caution.is_empty() { (None, otherwise) } else { (otherwise, None) };
    // (alone it is the main one)
    let closes = button("ask-no", c.close, c.main.is_none().then_some((l.accent, l.on_accent)), c.enter_closes && !keys.is_some_and(|k| k.1)).when_some(close, |d, f| d.on_click(f));
    let part = |s: &String| div().child(s.clone());
    let title_only = c.sum.is_empty() && c.caution.is_empty() && c.text.is_empty() && c.list.is_none() && c.after.is_empty();
    let texts = |of: &[String]| (!of.is_empty()).then(|| v_flex().flex_shrink_0().gap(px(8.)).children(of.iter().map(part)));
    v_flex().relative().occlude().w(size(440.)).max_w((room.width - px(24.)).max(px(0.))).max_h((room.height - px(24.)).max(px(0.)))
        .rounded(radius::MEDIUM).bg(opaque(l)).border_1().border_color(l.border).shadow_lg().overflow_hidden().text_color(l.ink2).text_size(size(14.))
        .child(h_flex().flex_shrink_0().px(px(24.)).pt(px(24.)).pb(px(if title_only { 24. } else { 12. })).gap(px(8.)).items_center()
            .child(Icon::new(c.tone.symbol()).size(size(20.)).text_color(c.tone.color(l)))
            .child(div().flex_1().min_w_0().text_size(size(18.)).font_weight(FontWeight::SEMIBOLD).text_color(l.ink).child(c.title.clone())))
        .when(!title_only, |d| d.child(v_flex().id("ask-content").min_h_0().overflow_y_scroll().px(px(24.)).pb(px(24.)).gap(px(12.))
            .when(!c.caution.is_empty(), |d| d.child(v_flex().flex_shrink_0().gap(px(4.)).text_color(if c.tone == Tone::Alarm { l.danger } else { l.caution() }).children(c.caution.iter().map(part))
                .children(aside.map(|b| h_flex().pt(px(4.)).child(b)))))
            .children(texts(&c.text))
            .when(!c.sum.is_empty(), |d| d.child(div().flex_shrink_0().child(c.sum.clone())))
            .children(c.list.as_ref().map(|r| r.draw(l, scroll, hands)))
            .children(texts(&c.after))))
        .child(h_flex().flex_shrink_0().px(px(24.)).py(px(16.)).gap(px(8.)).flex_wrap().justify_end().bg(l.hover).border_t_1().border_color(l.divider).children(does).children(otherwise).child(closes))
}

/// How long it takes to go. (For trials both ways can be made slower, see `flow::slow`.)
pub fn leaves() -> Duration {
    motion::QUICK.mul_f32(slow())
}

/// How it comes: it fades in and moves down by 10 px.
pub fn enter() -> Animation {
    let long = motion::STANDARD.mul_f32(slow());
    Animation::new(long).with_easing(move |t| rf_ui::motion::fade(0., 1., long.mul_f32(t), long, true))
}

/// How much is seen of one that was answered so long ago; `None`: nothing any more.
pub fn seen(gone: Duration) -> Option<f32> {
    (gone < leaves()).then(|| rf_ui::motion::fade(1., 0., gone, leaves(), true))
}

/// An element that is seen and nothing else: its parts take their places under an empty mask, so none of them is ever under the pointer.
/// No button of an answered question can be pressed a second time, and a click goes to what lies behind.
pub struct Picture(pub AnyElement);

impl Element for Picture {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        window.with_content_mask(Some(ContentMask { bounds: Bounds::default() }), |window| self.0.prepaint(window, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.0.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, under: &str) -> Row {
        Row { icon: I::File, name: name.to_string().into(), note: "1 MB".into(), under: under.to_string().into(), node: None }
    }

    #[test]
    fn a_list_is_as_high_as_its_rows_and_scrolls_after_eight() {
        let of = |n: usize, under: &str| List::of(Arc::new((0..n).map(|i| row(&i.to_string(), under)).collect()));
        assert_eq!([of(1, "").high(), of(8, "").high(), of(9, "").high(), of(5000, "").high()], [24., 192., 204., 204.]);
        assert_eq!([of(8, "").scrolls(), of(9, "").scrolls(), of(5, "C:\\x").scrolls(), of(6, "C:\\x").scrolls()], [false, true, false, true]);
        // the keys are the list's only while there is something to scroll
        assert_eq!([of(8, "").step("down"), of(9, "").step("down"), of(9, "").step("pageup"), of(9, "").step("enter"), of(6, "x").step("up")], [None, Some(24.), Some(-180.), None, Some(-40.)]);
    }

    #[test]
    fn only_the_rows_in_sight_are_asked_for() {
        let asked = Rc::new(std::cell::Cell::new(0));
        let seen = asked.clone();
        let list = List::new(1_000_000, false, move |i| {
            seen.set(seen.get() + 1);
            row(&i.to_string(), "")
        });
        assert!(list.scrolls() && list.high() == List::MAX_H && asked.get() == 0);
    }

    #[test]
    fn a_message_says_nothing_twice_and_its_title_has_no_dot() {
        let s = Said::new(Tone::Warning, "Nothing was deleted.", "Nothing was deleted.");
        assert_eq!((s.title.as_str(), s.text.as_str()), ("Nothing was deleted", ""));
        assert_eq!(Said::new(Tone::Error, "Error", "Access is denied.").text, "Access is denied.");
        // a reason that all have is said once
        let of = |whys: &[&str]| Said::of_each(Tone::Warning, "Moved: 1. Not moved: 2.", whys.iter().map(|w| row("a", w)).collect());
        let (same, two) = (of(&["in use", "in use"]), of(&["in use", "changed"]));
        assert_eq!((same.text.as_str(), same.rows[1].under.as_ref(), two.text.as_str(), two.rows[1].under.as_ref()), ("in use", "", "", "changed"));
    }

    #[test]
    fn a_main_folder_turns_the_question_red_and_nothing_else_does() {
        let card = || Card { main: Some(("Go", false)), ..Card::new(Tone::Bin, "Move?", "Cancel") }.with_caution(vec!["newest".into()]);
        let (calm, red) = (card().alarmed(Vec::new()), card().alarmed(vec!["Desktop".into()]));
        assert_eq!((calm.tone, calm.main, calm.caution.len()), (Tone::Bin, Some(("Go", false)), 1));
        assert_eq!((red.tone, red.main, red.caution, red.enter_closes), (Tone::Alarm, Some(("Go", true)), vec!["Desktop".to_string(), "newest".into()], true));
    }

    #[test]
    fn an_answered_question_fades_and_is_gone_after_120_ms() {
        let at = |ms| seen(Duration::from_millis(ms));
        assert_eq!((at(0), at(120), at(5000)), (Some(1.), None, None));
        assert!(at(40).unwrap() > at(80).unwrap() && at(119).unwrap() < 0.01);
    }
}
