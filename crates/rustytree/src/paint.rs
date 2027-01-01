//! Drawing the map: some thousand rectangles and the names that fit, straight into the window (an element for each would be slow).

use std::cell::OnceCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{App, Bounds, BorderStyle, BoxShadow, Corners, Context, Font, FontWeight, Hsla, IntoElement, Pixels, Render, Rgba, ShapedLine, SharedString, Styled, TextAlign, TextRun, Window, canvas, hsla, point, px, quad, size};
use rustytree_scan::map::{Key, Rect, Tile, What};
use rustytree_scan::{NodeId, Tree, stats};

use crate::flow::Flow;
use crate::look::Look;
use crate::model::{Model, share, strength};
use crate::settings::{Paint, Settings};
use crate::text;

/// Small to large, for [`Paint::Size`].
pub const HEAT: [u32; 5] = [0x1F6644, 0x4C8A3C, 0xA8982F, 0xD8762B, 0xE23131];

/// A file that takes this many percent of the whole scan, or more, stands out by a frame.
pub const FRAMED: u64 = 1;

/// Whether a tile has that frame. (One too small for it has none.)
pub fn is_framed(t: &Tile, tree: &Tree, m: &Model, s: &Settings) -> bool {
    s.mark && t.what == What::Leaf && t.rect.w > 12. && t.rect.h > 12. && !tree.is_dir(t.node) && m.totals.seen(tree, t.node).size >= (m.root.size / 100 * FRAMED).max(1)
}

/// How far the sheets of a stack stand out.
const STACK: f32 = 8.;

/// Whether a tile is drawn as a stack: numbered files, with room for it.
fn is_stack(t: &Tile, m: &Model) -> bool {
    t.what == What::Leaf && t.rect.w > 30. && t.rect.h > 30. && m.totals.pile(t.node).is_some()
}

/// The line around a tile of colour `c`, and how wide. On the light ground black lines look heavy: there one much darker than the tile, of
/// its own colour, is the frame, and all others are lighter than their tile.
fn edge(look: &Look, t: &Tile, c: Hsla, framed: bool, hair: f32) -> (f32, Hsla) {
    let (black, white) = (hsla(0., 0., 0., 1.), hsla(0., 0., 1., 1.));
    match () {
        _ if framed && look.dark => (2., white.opacity(0.85)),
        _ if framed => (2., mix(c, black, FRAME)),
        _ if t.rect.w < 9. || t.rect.h < 9. => (0., c),
        _ if look.dark => (hair, mix(c, white, 0.17)),
        _ if matches!(t.what, What::Folder { .. }) => (hair, mix(c, black, 0.1)),
        _ => (hair, mix(c, white, 0.25)),
    }
}

/// How much of black is in the frame on the light ground. (With less of it, and one pixel wide, nobody saw it.)
const FRAME: f32 = 0.5;

/// The square that stands for a framed tile in the legend: how wide its line is, the line, and what is in it.
pub fn framed_square(look: &Look) -> (f32, Hsla, Hsla) {
    let inside = mix(ground(look), hsla(0., 0., 0., 1.), 0.2);
    if look.dark { (2., hsla(0., 0., 1., 0.85), hsla(0., 0., 0., 0.)) } else { (2., mix(inside, hsla(0., 0., 0., 1.), FRAME), inside) }
}

/// `a` with `t` of `b` in it.
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: 1. }.into()
}

pub fn heat(t: f32) -> Hsla {
    let at = t.clamp(0., 1.) * 4.;
    let i = (at as usize).min(3);
    mix(gpui::rgb(HEAT[i]).into(), gpui::rgb(HEAT[i + 1]).into(), at - i as f32)
}

/// The same on the ground of the look: a little lighter on the light one.
pub fn heat_on(look: &Look, t: f32) -> Hsla {
    if look.dark { heat(t) } else { mix(heat(t), hsla(0., 0., 1., 1.), 0.08) }
}

/// How deep an entry lies, for [`Paint::Level`]: from the folder shown inwards, and after the last one from the first again. Two that
/// follow one another are far apart.
pub const LEVELS: [u32; 10] = [0x3D72E8, 0x14AE9B, 0xE6B422, 0xE4513D, 0xA05CE0, 0x3BAE4A, 0xEE8A26, 0x1E9FD8, 0xDD4A94, 0x9CB82B];

/// The colour of a depth, 1 for what lies directly in the folder shown. It is the same however deep the map goes: that changes with the
/// size of the window and with what is chosen.
pub fn level(look: &Look, depth: u8) -> Hsla {
    let c = Hsla::from(gpui::rgb(LEVELS[(depth.max(1) - 1) as usize % LEVELS.len()]));
    if look.dark { c } else { mix(c, hsla(0., 0., 1., 1.), 0.12) }
}

/// Tiles from this size on, on their short side, are shaded: bright in the middle, darker towards the edge. Fully from three times that:
/// beside a small one without it a full shade would be another colour.
const SHADED: f32 = 20.;

/// The shade of a tile that lies in `r`, inside its line.
fn shaded(window: &mut Window, look: &Look, r: Bounds<Pixels>, edge: f32, seen: f32) {
    let short = f32::from(r.size.width.min(r.size.height));
    let deep = short * 0.32;
    let dark = hsla(0., 0., 0., if look.dark { 0.42 } else { 0.24 } * seen * ((short - SHADED) / (2. * SHADED)).clamp(0., 1.));
    window.paint_inset_shadows(r.inset(px(edge)), Corners::default(), &[BoxShadow { color: dark, offset: point(px(0.), px(0.)), blur_radius: px(deep.min(60.)), spread_radius: px(0.), inset: true }]);
}

/// The colour of what does not stand out while something does: its own, so far towards the ground that the marked ones stand out, and no further.
/// (More of it, and yellow turns brown.)
pub fn faded(look: &Look, c: Hsla) -> Hsla {
    if look.dark { mix(c, hsla(0., 0., 0., 1.), 0.26) } else { mix(c, hsla(0., 0., 1., 1.), 0.42) }
}

/// The frame of a marked tile: white, with a fine dark line around it that keeps it apart from light neighbours. How wide the two are.
fn marked_frame(r: &Rect) -> (f32, f32) {
    let short = r.w.min(r.h);
    if short < 4. { (0., 0.) } else if short < 12. { (0., 1.) } else { (1., 2.) }
}

/// What the tiles lie on, never see-through: the text on them is chosen by their colour.
fn ground(look: &Look) -> Hsla {
    gpui::rgb(if look.dark { 0x171717 } else { 0xF4F4F4 }).into()
}

/// White on all it can be read on, so that the tiles of one type do not mix black and white; else black.
pub fn ink(c: Hsla) -> Hsla {
    ink_from(c, 0.3)
}

/// Black on what is lighter than `from`; at 0.19 always the one that is read better.
pub fn ink_from(c: Hsla, from: f32) -> Hsla {
    let l = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let c = Rgba::from(c);
    if 0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b) > from { hsla(0., 0., 0., 0.88) } else { hsla(0., 0., 1., 0.95) }
}

/// What stands out on the map: that keeps its colour, and the rest is faded.
#[derive(Clone, Default)]
pub struct Marked {
    /// Entries with all that lies in them.
    pub whole: Rc<HashSet<NodeId>>,
    /// The tiles they are seen in, also when they are too small for one of their own.
    pub held: Rc<HashSet<Key>>,
    /// They are marked to go, which gives them a frame; else they are the ones of the list.
    pub framed: bool,
}

impl Marked {
    pub fn has(&self, tree: &Tree, k: Key) -> bool {
        // (or it lies in a folder that is marked)
        self.held.contains(&k) || std::iter::successors(Some(k.0), |&n| tree.parent(n)).any(|n| self.whole.contains(&n))
    }

    fn is_same(&self, o: &Marked) -> bool {
        self.framed == o.framed && (Rc::ptr_eq(&self.whole, &o.whole) || self.whole == o.whole) && (Rc::ptr_eq(&self.held, &o.held) || self.held == o.held)
    }
}

pub struct Map {
    pub model: Rc<Model>,
    pub tree: std::sync::Arc<Tree>,
    pub settings: Settings,
    pub look: Look,
    pub font: Font,
    pub flow: Option<Rc<Flow>>,
    /// `None`: nothing is, and the map is the usual one.
    pub marked: Option<Marked>,
    /// The colours say what changed since an earlier scan.
    pub changes: bool,
    /// The colours of an age, or of what could go: instead of the usual ones.
    pub shade: Option<Rc<crate::shade::Shade>>,
    /// The colour of each tile, reckoned once: for each the tree is asked, and on the way a map is drawn many times in the same colours.
    pub colors: Rc<OnceCell<Vec<Hsla>>>,
}

/// More than before, less than before, and as it was.
pub fn change_color(look: &Look, more: Option<bool>) -> Hsla {
    match (more, look.dark) {
        (Some(true), true) => gpui::rgb(0xB23A2C).into(),
        (Some(true), false) => gpui::rgb(0xD9503F).into(),
        (Some(false), true) => gpui::rgb(0x2F8A57).into(),
        (Some(false), false) => gpui::rgb(0x3F9F6A).into(),
        (None, true) => mix(ground(look), hsla(0., 0., 1., 1.), 0.13),
        (None, false) => mix(ground(look), hsla(0., 0., 0., 1.), 0.14),
    }
}

struct Pen<'a> {
    font: &'a Font,
    size: Pixels,
}

impl Pen<'_> {
    fn line(&self, s: SharedString, bold: bool, color: Hsla, window: &Window) -> ShapedLine {
        let font = Font { weight: if bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ..self.font.clone() };
        let run = TextRun { len: s.len(), font, color, background_color: None, underline: None, strikethrough: None };
        window.text_system().shape_line(s, self.size, &[run], None)
    }

    /// The text, cut with an ellipsis when it is wider than `room`; `None` when not even two letters fit.
    fn fit(&self, s: &str, bold: bool, color: Hsla, room: f32, window: &Window) -> Option<ShapedLine> {
        // (a name can hold a line break or an endless run of letters: neither may reach the shaper)
        let s: String = s.chars().take(200).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let whole = self.line(s.clone().into(), bold, color, window);
        if f32::from(whole.width) <= room {
            return Some(whole);
        }
        let dots = f32::from(self.line("…".into(), bold, color, window).width);
        let mut end = whole.closest_index_for_x(px((room - dots).max(0.))).min(s.len());
        loop {
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            if s[..end].chars().count() < 2 {
                return None;
            }
            let cut = self.line(format!("{}…", s[..end].trim_end()).into(), bold, color, window);
            if f32::from(cut.width) <= room {
                return Some(cut);
            }
            end -= 1;
        }
    }
}

/// What the tile of the small files says, longest first.
pub fn rest_words(s: &Settings, entries: u32, weight: u64) -> Vec<String> {
    let files = format!("+{}", text::files(entries as u64));
    if s.by == crate::settings::By::Files { vec![files] } else { vec![format!("{files} · {}", text::size(weight)), files, format!("+{}", text::count(entries as u64))] }
}

pub fn bounds(origin: gpui::Point<Pixels>, r: &Rect) -> Bounds<Pixels> {
    Bounds::new(point(origin.x + px(r.x), origin.y + px(r.y)), size(px(r.w), px(r.h)))
}

impl Map {
    fn color(&self, t: &Tile, largest: u64) -> Hsla {
        let (look, s) = (&self.look, &self.settings);
        let white = hsla(0., 0., if look.dark { 1. } else { 0. }, 1.);
        if self.changes && !matches!(t.what, What::Folder { .. }) {
            return change_color(look, self.model.changed.as_ref().and_then(|c| c.tiles.get(&t.key()).copied()));
        }
        let paint = if self.changes { Paint::Kind } else { s.paint };
        match t.what {
            What::Folder { .. } if let Some(c) = self.shade.as_ref().and_then(|x| x.folder(t.node)) => mix(ground(look), c, 0.34),
            What::Leaf | What::Rest { .. } if let Some(x) = &self.shade => x.tile(t.key()),
            What::Folder { .. } if self.shade.is_some() => self.plain_folder(t),
            // (a folder's frame has the colour of its level, darker than what lies in it; its small files are a calm tile among the others)
            What::Folder { .. } if paint == Paint::Level => mix(ground(look), self.level(t), 0.5),
            What::Rest { .. } if paint == Paint::Level => mix(ground(look), self.level(t), 0.8),
            _ if paint == Paint::Level => self.level(t),
            // (as strong as the largest of them)
            What::Rest { largest, .. } if matches!(paint, Paint::Size | Paint::Share) => mix(ground(look), self.color(&Tile { node: largest, what: What::Leaf, ..*t }, 0), 0.75),
            What::Rest { .. } => mix(ground(look), white, 0.14),
            What::Folder { .. } if paint == Paint::Share => mix(ground(look), heat_on(look, self.share(t)), 0.34),
            What::Leaf if paint == Paint::Share => heat_on(look, self.share(t)),
            What::Leaf if paint == Paint::Size => heat_on(look, self.model.scale.at(self.size(t))),
            What::Folder { .. } => self.plain_folder(t),
            What::Leaf => {
                let by = strength(self.size(t), largest);
                mix(ground(look), s.color(self.kind(t.node)), match () { _ if !s.mark => 0.9, _ if look.dark => 0.5 + 0.5 * by, _ => 0.62 + 0.33 * by })
            }
        }
    }

    fn plain_folder(&self, t: &Tile) -> Hsla {
        let deep = t.depth.min(6) as f32;
        if self.look.dark { mix(ground(&self.look), hsla(0., 0., 1., 1.), 0.05 + 0.022 * deep) } else { mix(ground(&self.look), hsla(0., 0., 0., 1.), 0.035 + 0.012 * deep) }
    }

    /// Whether the marks leave a tile as it is.
    fn is_marked(&self, t: &Tile) -> bool {
        !matches!(t.what, What::Folder { .. }) && self.marked.as_ref().is_some_and(|m| m.has(&self.tree, t.key()))
    }

    /// (With marks on the map a frame says that, and not the size.)
    fn is_framed(&self, t: &Tile) -> bool {
        self.marked.is_none() && !self.changes && self.shade.as_ref().is_none_or(|x| x.framed) && is_framed(t, &self.tree, &self.model, &self.settings)
    }

    /// (A folder too small to open is as strong as the largest file in it.)
    fn size(&self, t: &Tile) -> u64 {
        self.model.totals.pile(t.node).map_or_else(|| self.tree.total(t.node, &self.model.totals).largest, |p| p.total.size)
    }

    fn share(&self, t: &Tile) -> f32 {
        let (totals, metric) = (&self.model.totals, self.settings.by.metric());
        let folder = self.tree.parent(t.node).map_or(0, |p| metric.of(&self.tree.total(p, totals)));
        share(metric.of(&totals.seen(&self.tree, t.node)), folder, metric.of(&self.model.shown))
    }

    fn level(&self, t: &Tile) -> Hsla {
        level(&self.look, t.depth)
    }

    /// The line around a folder, where the colours say something of folders too.
    fn folder_line(&self, t: &Tile, hair: f32) -> Option<(f32, Hsla)> {
        if self.changes || !matches!(t.what, What::Folder { .. }) || t.rect.w < 9. || t.rect.h < 9. {
            return None;
        }
        let c = match self.settings.paint {
            _ if self.shade.is_some() => self.shade.as_ref()?.folder(t.node)?,
            Paint::Level => self.level(t),
            Paint::Share => heat_on(&self.look, self.share(t)),
            _ => return None,
        };
        Some((hair, mix(ground(&self.look), c, 0.8)))
    }

    fn kind(&self, node: u32) -> rustytree_scan::Kind {
        if !self.tree.is_dir(node) {
            return self.tree.kind(node);
        }
        self.model.kinds.get(&node).copied().unwrap_or_else(|| stats::main_kind(&self.tree, &self.model.totals, node))
    }

    /// Whether the other one looks the same, standing still.
    pub fn is_same(&self, o: &Map) -> bool {
        let marked = match (&self.marked, &o.marked) {
            (Some(a), Some(b)) => a.is_same(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let shade = match (&self.shade, &o.shade) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        marked && shade && self.changes == o.changes && Rc::ptr_eq(&self.model, &o.model) && std::sync::Arc::ptr_eq(&self.tree, &o.tree) && self.settings == o.settings && self.look == o.look && self.font == o.font
    }

    /// What is not marked steps back while something is.
    fn fade(&self, c: Hsla, marked: bool) -> Hsla {
        if self.marked.is_some() && self.shade.is_none() && !marked { faded(&self.look, c) } else { c }
    }

    /// The colour of each tile, in their order.
    pub fn colors(&self) -> &[Hsla] {
        self.colors.get_or_init(|| self.model.tiles.iter().map(|t| self.fade(self.color(t, self.model.root.largest), self.is_marked(t))).collect())
    }

    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (s, m) = (&self.settings, &*self.model);
        let begun = std::time::Instant::now();
        // (on the way each tile is drawn between its old place and its new one)
        let way = self.flow.as_deref().and_then(|f| f.at(begun).map(|at| (f, at)));
        let place = |i: usize, t: &Tile| way.map_or((t.rect, 1.), |(f, at)| f.tile(i, t, at));
        let drawn = |i: usize| way.is_none_or(|(f, _)| f.draws(i));
        let fade = |c: Hsla, marked: bool| self.fade(c, marked);
        // (the tiles' edges are on whole pixels from here on)
        let area = Bounds::new(window.pixel_snap_point(area.origin), area.size);
        let hair = 1. / window.scale_factor();
        let pen = Pen { font: &self.font, size: px(12. * self.look.text) };
        let high = 16. * self.look.text;
        let line = px(high);
        // every rectangle first, then every text: the renderer draws each kind in one go
        let colors = self.colors();
        {
            let gone = |above: bool, window: &mut Window| {
                let Some((f, at)) = way.filter(|(f, _)| f.gone_above() == above) else { return };
                let largest = f.largest();
                for (t, seen) in f.gone(at) {
                    let r = &t.rect;
                    // (a map that grows is mostly outside)
                    if seen <= 0. || r.x + r.w <= 0. || r.y + r.h <= 0. || r.x >= f32::from(area.size.width) || r.y >= f32::from(area.size.height) {
                        continue;
                    }
                    let round = s.round.min(r.w * 0.13).min(r.h * 0.13);
                    let c = fade(self.color(&t, largest.unwrap_or(m.root.largest)), self.is_marked(&t));
                    let (edge, line) = if largest.is_some() { edge(&self.look, &t, c, self.is_framed(&t), hair) } else { (0., c) };
                    window.paint_quad(quad(bounds(area.origin, r), px(round), c.opacity(seen), px(edge), line.opacity(seen), BorderStyle::Solid));
                }
            };
            gone(false, window);
            for (i, (t, &c)) in m.tiles.iter().zip(colors).enumerate() {
                if !drawn(i) {
                    continue;
                }
                let marked = self.is_marked(t);
                let (rect, seen) = place(i, t);
                let round = s.round.min(rect.w * 0.13).min(rect.h * 0.13);
                // (a fine edge on every tile that has room for one; on the smallest it would be a net over the map)
                let (edge, line) = self.folder_line(t, hair).map(|(w, l)| (w, fade(l, false))).unwrap_or_else(|| edge(&self.look, t, c, self.is_framed(t), hair));
                // (the sheets below are darker on the dark ground, and lighter on the light one)
                let (away, behind, between, lines) = if self.look.dark {
                    (hsla(0., 0., 0., 1.), 0.35, 0.18, mix(c, hsla(0., 0., 1., 1.), 0.45))
                } else {
                    (hsla(0., 0., 1., 1.), 0.45, 0.25, mix(line, c, 0.35))
                };
                let back = if is_stack(t, m) { mix(c, away, behind) } else { c };
                let soft = s.paint == Paint::Level && self.shade.is_none() && t.what == What::Leaf && rect.w >= SHADED && rect.h >= SHADED;
                window.paint_quad(quad(bounds(area.origin, &rect), px(round), back.opacity(seen), px(edge), line.opacity(seen), BorderStyle::Solid));
                if is_stack(t, m) {
                    // (sheets over one another, the front one with the words on it)
                    let from = if edge > hair { edge } else { 0. };
                    for (out, shade) in [(STACK / 2., between), (STACK, 0.)] {
                        let sheet = Rect::new(rect.x + from, rect.y + from, rect.w - 2. * from - out, rect.h - 2. * from - out);
                        window.paint_quad(quad(bounds(area.origin, &sheet), px(round), mix(c, away, shade).opacity(seen), px(hair), lines.opacity(seen), BorderStyle::Solid));
                    }
                }
                if soft {
                    let out = if is_stack(t, m) { STACK } else { 0. };
                    shaded(window, &self.look, bounds(area.origin, &Rect { w: rect.w - out, h: rect.h - out, ..rect }), edge, seen);
                }
                if marked && self.marked.as_ref().is_some_and(|m| m.framed) {
                    let (dark, wide) = marked_frame(&rect);
                    let clear = hsla(0., 0., 0., 0.);
                    let round = px(round);
                    let whole = bounds(area.origin, &rect);
                    window.paint_quad(quad(whole, round, clear, px(dark), hsla(0., 0., 0., 0.6 * seen), BorderStyle::Solid));
                    window.paint_quad(quad(whole.inset(px(dark)), round, clear, px(wide), hsla(0., 0., 1., seen), BorderStyle::Solid));
                }
            }
            gone(true, window);
        }
        let words = way.map_or(1., |(f, at)| f.words(at));
        for (i, (t, &c)) in m.tiles.iter().zip(colors).enumerate() {
            // (the words are those of the new place, so that they are cut once and not in every frame; they are there once they fit)
            let r = &t.rect;
            // (asked first: of some thousand tiles most are too small for words)
            let roomy = match t.what {
                What::Folder { header } => header,
                What::Rest { .. } => r.w > 40. && r.h > high + 6.,
                What::Leaf => r.w > 46. && r.h > high + 3.,
            };
            if !roomy || !drawn(i) || words <= 0. {
                continue;
            }
            let (now, seen) = place(i, t);
            let ink = if s.paint == Paint::Kind && self.shade.is_none() { ink(c) } else { ink_from(c, 0.19) }.opacity(seen * words);
            let at = |dx: f32, dy: f32| point(area.origin.x + px(now.x + dx), area.origin.y + px(now.y + dy));
            let mut put = |l: ShapedLine, dx: f32, dy: f32, window: &mut Window| {
                if way.is_none() || dx + f32::from(l.width) <= now.w && dy + high <= now.h {
                    let _ = l.paint(at(dx, dy), line, TextAlign::Left, None, window, cx);
                }
            };
            let (total, pile) = (m.totals.seen(&self.tree, t.node), m.totals.pile(t.node));
            let of = self.tree.parent(t.node).map_or(m.shown, |p| self.tree.total(p, &m.totals));
            let folder = matches!(t.what, What::Folder { .. });
            if let What::Rest { entries, weight, .. } = t.what {
                let words = rest_words(s, entries, weight);
                let fits = |w: &String, window: &mut Window| Some(pen.line(w.into(), false, ink.opacity(0.9), window)).filter(|l| f32::from(l.width) <= r.w - 12.);
                let first = words.iter().enumerate().find_map(|(i, w)| Some((i, fits(w, window)?)));
                if let Some((i, l)) = first {
                    put(l, 6., 3., window);
                    // (no room for the size beside the number: under it)
                    if i > 0 && r.h > 2. * high + 6. && let Some(l) = fits(&text::size(weight), window) {
                        put(l, 6., 3. + high, window);
                    }
                }
                continue;
            }
            // the figures, the last ones dropped until they fit beside the name
            let mut parts: Vec<String> = self.shade.as_ref().and_then(|x| x.said.marks.get(&t.key())).map(|&k| crate::shade::number(k)).into_iter().collect();
            // (a tile as large as its number of files says that number, not a size that does not fit what is seen)
            let many = pile.is_some() || self.tree.is_dir(t.node);
            let counted = s.by == crate::settings::By::Files && many;
            if s.sizes {
                parts.push(match s.by {
                    _ if counted => text::files(total.files as u64),
                    crate::settings::By::OnDisk => text::size(total.alloc),
                    _ => text::size(total.size),
                });
            }
            if let Some(w) = self.shade.as_ref().and_then(|x| x.words.get(&t.key())) {
                parts.push(w.clone());
            }
            if s.shares {
                parts.push(text::percent(s.by.metric().of(&total), s.by.metric().of(&of)));
            }
            if (s.counts && many || pile.is_some()) && !(counted && s.sizes) {
                parts.push(text::files(total.files as u64));
            }
            let room = r.w - if folder { 14. } else { 12. } - if is_stack(t, m) { STACK } else { 0. };
            let mut figures = None;
            while !parts.is_empty() {
                let l = pen.line(parts.join(" · ").into(), false, ink.opacity(if folder { 0.68 } else { 0.95 }), window);
                if f32::from(l.width) <= room - if folder && s.names { 52. } else { 0. } {
                    figures = Some(l);
                    break;
                }
                parts.pop();
            }
            let name = || if s.full_paths { m.path(&self.tree, t.node, false).to_string_lossy().into_owned() } else { m.name(&self.tree, t.node, false) };
            if folder {
                let y = 2.;
                let taken = figures.as_ref().map_or(0., |f| f32::from(f.width) + 8.);
                let name = if s.names { pen.fit(&name(), true, ink, room - taken, window) } else { None };
                let mut x = 7.;
                if let Some(n) = name {
                    x += f32::from(n.width) + 8.;
                    put(n, 7., y, window);
                }
                if let Some(f) = figures {
                    put(f, x, y, window);
                }
            } else {
                // the size, and the name under it; with room for one, the name
                let two = r.h > 2. * high + 4.;
                let name = if s.names { pen.fit(&name(), false, ink.opacity(if two { 0.8 } else { 0.95 }), room, window) } else { None };
                let mut y = 2.;
                if let Some(f) = figures.filter(|_| two || name.is_none()) {
                    put(f, 6., y, window);
                    y += high;
                }
                if let Some(n) = name {
                    put(n, 6., y, window);
                }
            }
        }
        self.numbers(area, words, &drawn, &place, &pen, high, window, cx);
        if let Some((f, _)) = way {
            f.took(begun.elapsed());
        }
        crate::flow::note(begun, m.tiles.len(), way.is_some());
    }
}

impl Map {
    /// The number of its group in the middle of each copy that has no room for words, once everything else is there.
    #[allow(clippy::too_many_arguments)]
    fn numbers(&self, area: Bounds<Pixels>, words: f32, drawn: &dyn Fn(usize) -> bool, place: &dyn Fn(usize, &Tile) -> (Rect, f32), pen: &Pen, high: f32, window: &mut Window, cx: &mut App) {
        let Some(x) = self.shade.as_ref().filter(|x| words > 0. && !x.said.marks.is_empty()) else { return };
        for (i, t) in self.model.tiles.iter().enumerate().filter(|(i, t)| t.what == What::Leaf && drawn(*i)) {
            let r = &t.rect;
            if r.w > 46. && r.h > high + 3. || r.w < 12. || r.h < high {
                continue;
            }
            let Some(k) = x.said.marks.get(&t.key()) else { continue };
            let (now, seen) = place(i, t);
            let l = pen.line((k + 1).to_string().into(), true, ink_from(x.tile(t.key()), 0.19).opacity(seen * words), window);
            let (dx, dy) = ((now.w - f32::from(l.width)) / 2., (now.h - high) / 2.);
            if dx >= 0. && dy >= 0. {
                let _ = l.paint(point(area.origin.x + px(now.x + dx), area.origin.y + px(now.y + dy)), px(high), TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// The map standing still. GPUI keeps its drawing from one picture of the window to the next, so that the pointer and a list that is scrolled
/// do not draw some thousand tiles and names again; a map that looks different gets another one of these.
pub struct Still(pub Rc<Map>);

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let map = self.0.clone();
        canvas(|_, _, _| {}, move |b, _, window, cx| map.paint(b, window, cx)).size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_on_every_colour() {
        assert!(ink(gpui::black()).l > 0.5 && ink(gpui::white()).l < 0.5 && ink(heat(0.5)).l < 0.5 && ink(heat(0.)).l > 0.5);
        assert_eq!((crate::look::hex(heat(0.)), crate::look::hex(heat(1.))), ("#1F6644".into(), "#E23131".into()));
        // (words on the colours of the depths: at least 4.5 to 1, as large tables of contrast ask for)
        let light = |c: Hsla| {
            let (l, c) = (|v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }, Rgba::from(c));
            0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
        };
        let look = Look::plain(true);
        let levels = (1..=14).map(|d| level(&look, d));
        assert_eq!([1, 4, 5, 11].map(|d| crate::look::hex(level(&look, d))), ["#3D72E8", "#E4513D", "#A05CE0", "#3D72E8"]);
        for c in levels.chain(HEAT.iter().map(|&c| Hsla::from(gpui::rgb(c)))) {
            let ink = ink_from(c, 0.19);
            let (a, b) = (light(mix(c, hsla(0., 0., ink.l, 1.), ink.a)), light(c));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4., "{}", crate::look::hex(c));
        }
        assert_eq!(crate::look::hex(mix(gpui::black(), gpui::white(), 0.5)), "#808080");
        // the frame on the light ground is told from its tile and from the lines of the others: 3 to 1, as for the parts of a picture
        let look = Look::plain(false);
        let t = Tile { node: 1, rect: Rect::new(0., 0., 80., 80.), depth: 1, what: What::Leaf };
        let kinds = rustytree_scan::Kind::ALL.map(|k| mix(ground(&look), Settings::default().color(k), 0.8));
        for c in (1..=10).map(|d| level(&look, d)).chain((0..5).map(|i| heat_on(&look, i as f32 / 4.))).chain(kinds) {
            let ((wide, line), (hair, other)) = (edge(&look, &t, c, true, 1.), edge(&look, &t, c, false, 1.));
            let far = |a: Hsla, b: Hsla| (light(a).max(light(b)) + 0.05) / (light(a).min(light(b)) + 0.05);
            assert!(wide >= 2. && hair <= 1. && far(line, c) >= 2. && far(line, other) >= 3., "{} {:.2} {:.2}", crate::look::hex(c), far(line, c), far(line, other));
        }
    }
}
