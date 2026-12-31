//! The map on its way from what it showed to what it shows now. Into a folder and out of it, that folder grows to the whole map or
//! shrinks back to its place. For any other change tiles move to their new places, new ones come up and those that are gone fade
//! where they were. Only the drawing is on the way: a click finds the tiles where they will be, and the numbers are the new ones.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use rustytree_scan::{NodeId, Tree};
use rustytree_scan::map::{Rect, Tile, What};

/// How long the way takes.
const TIME: Duration = Duration::from_millis(220);

/// For trials: `RUSTYTREE_SLOW` makes the way, and how questions come and go, that many times longer, so that each step of it can be looked at.
pub fn slow() -> f32 {
    static SLOW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SLOW.get_or_init(|| std::env::var("RUSTYTREE_SLOW").ok().and_then(|v| v.parse().ok()).filter(|v| (1. ..=100.).contains(v)).unwrap_or(1.))
}

/// For trials: with `RUSTYTREE_TIMES` set, every drawing of the map is written out: when, how many tiles, how long it took.
/// By a thread of its own: written by the window's, into a file on a busy hard disk, a line once held the window for four seconds.
pub fn note(begun: Instant, tiles: usize, moving: bool) {
    note_step(begun, || format!("map, {tiles} tiles{}", if moving { ", moving" } else { "" }));
}

/// The same for another step the window's thread takes.
pub fn note_step(begun: Instant, what: impl FnOnce() -> String) {
    static OUT: std::sync::OnceLock<Option<(Instant, std::sync::mpsc::Sender<String>)>> = std::sync::OnceLock::new();
    let out = OUT.get_or_init(|| {
        std::env::var_os("RUSTYTREE_TIMES")?;
        let (send, lines) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || lines.iter().for_each(|l| eprintln!("{l}")));
        Some((begun, send))
    });
    if let Some((first, send)) = out {
        let (at, took) = (begun.saturating_duration_since(*first), begun.elapsed());
        let _ = send.send(format!("{} at {:.2} ms took {:.3} ms", what(), at.as_secs_f64() * 1000., took.as_secs_f64() * 1000.));
    }
}

/// What the drawing of the map may take of a frame; above it fewer tiles are drawn until the way is over.
const ROOM: Duration = Duration::from_millis(10);
const FEWEST: usize = 200;
/// After so many frames in a row that took too long: a single one says nothing, and the tiles left out are not back before the map rests.
const LATE: u8 = 3;

/// A tile as it is drawn, and how much of it can be seen: 1 is all.
pub type Drawn = (Tile, f32);

pub struct Flow {
    /// For each of the new tiles, where it comes from.
    from: Vec<(Rect, f32)>,
    gone: Vec<Drawn>,
    /// The place of each new tile when they are counted from the largest.
    rank: Vec<usize>,
    since: Instant,
    most: Cell<usize>,
    late: Cell<u8>,
    zoom: Option<Zoom>,
}

/// Into a folder, or out of one: that folder grows to the whole map, or shrinks back to its place, with all that is in it. The maps
/// before and after hold it in different layouts; both follow its frame, and the one with more in it takes over from the other.
struct Zoom {
    inward: bool,
    /// Where the outer one of the two maps has the folder's contents, and the whole map.
    folder: Rect,
    area: Rect,
    /// The largest file of the map before: its colours are by that.
    largest: u64,
}

/// 0 before `from`, 1 after `to`, smooth between them.
fn ramp(v: f32, from: f32, to: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Zoom {
    /// `r` of the map before (`old`) or after, as it lies at `at`.
    fn place(&self, r: &Rect, old: bool, at: f32) -> Rect {
        let (f, a) = (&self.folder, &self.area);
        let part = if self.inward { at } else { 1. - at };
        let now = Rect::new(between(f.x, a.x, part), between(f.y, a.y, part), between(f.w, a.w, part), between(f.h, a.h, part));
        let whole = if old == self.inward { f } else { a };
        let (x, y) = (now.w / whole.w, now.h / whole.h);
        Rect::new(now.x + (r.x - whole.x) * x, now.y + (r.y - whole.y) * y, r.w * x, r.h * y)
    }

    /// How much of the inner map is seen; the outer one lies under it, whole all the time. The folders' own ground, dark, is there only
    /// while the files on it cover it: half seen under half seen files it would darken them.
    fn inner(&self, folder: bool, at: f32) -> f32 {
        let part = Self::time(at);
        match (self.inward, folder) {
            (true, false) => ramp(part, 0.35, 0.65),
            (true, true) => ramp(part, 0.65, 0.85),
            (false, true) => 1. - ramp(part, 0., 0.15),
            (false, false) => 1. - ramp(part, 0.15, 0.5),
        }
    }

    /// The part of the time that is over, of what [`Flow::at`] says.
    fn time(at: f32) -> f32 {
        1. - (1. - at).max(0.).cbrt()
    }
}

fn is_folder(t: &Tile) -> bool {
    matches!(t.what, What::Folder { .. })
}

fn between(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The place of each tile when they are counted from the largest.
fn ranks(tiles: &[Tile]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tiles.len()).collect();
    order.sort_by(|&a, &b| tiles[b].rect.area().total_cmp(&tiles[a].rect.area()));
    let mut rank = vec![0; tiles.len()];
    order.into_iter().enumerate().for_each(|(place, i)| rank[i] = place);
    rank
}

impl Flow {
    /// The way from `old`, as it is drawn now, to `new`. `None` when there is nothing to see of it.
    pub fn new(old: Vec<Drawn>, new: &[Tile], since: Instant) -> Option<Flow> {
        if old.is_empty() || new.is_empty() {
            return None;
        }
        let mut before: HashMap<_, _> = old.iter().map(|(t, seen)| (t.key(), (t.rect, *seen))).collect();
        let from: Vec<_> = new.iter().map(|t| before.remove(&t.key()).unwrap_or((t.rect, 0.))).collect();
        // (what is left in `before` has no tile any more)
        let gone: Vec<_> = old.into_iter().filter(|(t, _)| before.contains_key(&t.key())).collect();
        if gone.is_empty() && from.iter().zip(new).all(|((r, seen), t)| *r == t.rect && *seen >= 1.) {
            return None;
        }
        Some(Flow { from, gone, rank: ranks(new), since, most: Cell::new(usize::MAX), late: Cell::new(0), zoom: None })
    }

    /// The way from the map `old` into the folder `to` in it, or out of the folder `from` that is now a tile in `new`. `None` when the
    /// folder has no tile, nor one around it: then the tiles go their own ways.
    pub fn zoom(old: Vec<Drawn>, new: &[Tile], (from, to): (NodeId, NodeId), tree: &Tree, (area, header): ((f32, f32), f32), largest: u64, since: Instant) -> Option<Flow> {
        let up = |n: NodeId, end: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).take_while(move |&n| n != end);
        let inside = |n: NodeId, of: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| n == of);
        let inward = inside(to, from);
        if from == to || new.is_empty() || !inward && !inside(from, to) {
            return None;
        }
        let outer: Vec<Tile> = if inward { old.iter().map(|d| d.0).collect() } else { new.to_vec() };
        let (inner, end) = if inward { (to, from) } else { (from, to) };
        let t = up(inner, end).find_map(|n| outer.iter().find(|t| t.node == n && !matches!(t.what, What::Rest { .. })))?;
        // (the strip with its name is not part of what grows)
        let strip = if matches!(t.what, What::Folder { header: true }) { header.min(t.rect.h / 2.) } else { 0. };
        let folder = Rect::new(t.rect.x, t.rect.y + strip, t.rect.w.max(1.), (t.rect.h - strip).max(1.));
        let zoom = Zoom { inward, folder, area: Rect::new(0., 0., area.0.max(1.), area.1.max(1.)), largest };
        let from = new.iter().map(|t| (t.rect, 1.)).collect();
        Some(Flow { from, gone: old, rank: ranks(new), since, most: Cell::new(usize::MAX), late: Cell::new(0), zoom: Some(zoom) })
    }

    /// How far on the way, from 0 to 1, fast at first; `None` when it is over.
    pub fn at(&self, now: Instant) -> Option<f32> {
        let part = now.saturating_duration_since(self.since).as_secs_f32() / (TIME.as_secs_f32() * slow());
        (part < 1.).then(|| 1. - (1. - part).powi(3))
    }

    /// Where the new tile `i`, which is `t`, is drawn, and how much of it is seen.
    pub fn tile(&self, i: usize, t: &Tile, at: f32) -> (Rect, f32) {
        if let Some(z) = &self.zoom {
            return (z.place(&t.rect, false, at), if z.inward { z.inner(is_folder(t), at) } else { 1. });
        }
        let to = &t.rect;
        let Some((r, seen)) = self.from.get(i) else { return (*to, 1.) };
        (Rect::new(between(r.x, to.x, at), between(r.y, to.y, at), between(r.w, to.w, at), between(r.h, to.h, at)), between(*seen, 1., at))
    }

    /// Those that have no place any more: they go where they are, or with the folder that grows or shrinks.
    pub fn gone(&self, at: f32) -> impl Iterator<Item = Drawn> + '_ {
        self.gone.iter().map(move |(t, seen)| match &self.zoom {
            Some(z) => (Tile { rect: z.place(&t.rect, true, at), ..*t }, if z.inward { 1. } else { z.inner(is_folder(t), at) }),
            None => (*t, seen * (1. - at)),
        })
    }

    /// Whether those lie over the new ones.
    pub fn gone_above(&self) -> bool {
        self.zoom.as_ref().is_some_and(|z| !z.inward)
    }

    /// What the colours of those are measured by, when it is not what the new ones are measured by.
    pub fn largest(&self) -> Option<u64> {
        self.zoom.as_ref().map(|z| z.largest)
    }

    /// How much of the words is seen: beside a growing folder they would only be in the way until it is nearly there.
    pub fn words(&self, at: f32) -> f32 {
        if self.zoom.is_some() { ramp(Zoom::time(at), 0.7, 1.) } else { 1. }
    }

    /// Whether the tile is drawn on the way: all are, but on a computer that is too slow for it only the largest.
    pub fn draws(&self, i: usize) -> bool {
        self.rank.get(i).is_none_or(|&r| r < self.most.get())
    }

    /// Begun before the way `last` was over, this one draws no more tiles than that did: else, while a drive is read, the small ones would
    /// go and come back with every step.
    pub fn after(self, last: Option<&Flow>, now: Instant) -> Flow {
        if let Some(l) = last.filter(|l| l.at(now).is_some()) {
            self.most.set(l.most.get());
            self.late.set(l.late.get());
        }
        self
    }

    /// Told after each frame what the map took: the next ones draw fewer tiles when that is too much.
    pub fn took(&self, time: Duration) {
        self.late.set(if time > ROOM { self.late.get().saturating_add(1) } else { 0 });
        if self.late.get() >= LATE {
            self.most.set((self.most.get().min(self.rank.len()) / 2).max(FEWEST));
        }
    }

    /// Everything as it is drawn at `at`: where the next way begins when it comes before this one is over.
    pub fn drawn(&self, new: &[Tile], at: f32) -> Vec<Drawn> {
        // (of two maps the one that is seen better)
        if let Some(z) = &self.zoom
            && (z.inner(false, at) < 0.5) == z.inward
        {
            return self.gone(at).map(|(t, _)| (t, 1.)).collect();
        } else if self.zoom.is_some() {
            return new.iter().enumerate().map(|(i, t)| (Tile { rect: self.tile(i, t, at).0, ..*t }, 1.)).collect();
        }
        let here = new.iter().enumerate().map(|(i, t)| {
            let (rect, seen) = self.tile(i, t, at);
            (Tile { rect, ..*t }, seen)
        });
        self.gone(at).filter(|d| d.1 > 0.05).chain(here).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(node: NodeId, x: f32, w: f32) -> Tile {
        Tile { node, rect: Rect::new(x, 0., w, 10.), depth: 1, what: What::Leaf }
    }

    fn still(t: &[Tile]) -> Vec<Drawn> {
        t.iter().map(|t| (*t, 1.)).collect()
    }

    #[test]
    fn tiles_move_come_and_go() {
        let start = Instant::now();
        let old = [tile(1, 0., 60.), tile(2, 60., 40.)];
        let new = [tile(3, 0., 50.), tile(1, 50., 50.)];
        let f = Flow::new(still(&old), &new, start).unwrap();
        assert_eq!((f.at(start), f.at(start + TIME)), (Some(0.), None));
        assert!(f.at(start + TIME / 2).unwrap() > 0.8);
        // the new one stands in its place at once and comes up, the known one moves, the one that is gone fades where it was
        assert_eq!((f.tile(0, &new[0], 0.5), f.tile(1, &new[1], 0.5)), ((new[0].rect, 0.5), (Rect::new(25., 0., 55., 10.), 1.)));
        assert_eq!(f.gone(0.25).collect::<Vec<_>>(), [(old[1], 0.75)]);
        // turned back on the way: from where things are drawn
        let back = Flow::new(f.drawn(&new, 0.5), &old, start).unwrap();
        assert_eq!((back.tile(0, &old[0], 0.).0, back.tile(1, &old[1], 0.)), (Rect::new(25., 0., 55., 10.), (old[1].rect, 0.5)));
        assert_eq!(back.gone(0.).collect::<Vec<_>>(), [(new[0], 0.5)]);
    }

    #[test]
    fn nothing_moves_when_nothing_changed() {
        let now = Instant::now();
        let t = [tile(1, 0., 60.), tile(2, 60., 40.)];
        assert!(Flow::new(still(&t), &t, now).is_none() && Flow::new(Vec::new(), &t, now).is_none() && Flow::new(still(&t), &[], now).is_none());
        // a folder and the small things in it are two tiles
        let rest = Tile { what: What::Rest { entries: 3, weight: 1, largest: 1, loose: Default::default() }, ..tile(1, 0., 60.) };
        assert_eq!(Flow::new(still(&t[..1]), &[rest], now).unwrap().gone(0.).count(), 1);
    }

    #[test]
    fn a_folder_grows_to_the_whole_map_and_back() {
        let z = |inward| Zoom { inward, folder: Rect::new(50., 20., 50., 30.), area: Rect::new(0., 0., 200., 90.), largest: 1 };
        let (small, whole) = (Rect::new(50., 20., 50., 30.), Rect::new(0., 0., 200., 90.));
        // in: the map before begins as it was, the map after ends as it is, and the folder's frame is the same in both all the time
        let i = z(true);
        assert_eq!((i.place(&small, true, 0.), i.place(&small, true, 1.), i.place(&whole, false, 0.), i.place(&whole, false, 1.)), (small, whole, small, whole));
        assert_eq!(i.place(&small, true, 0.5), i.place(&whole, false, 0.5));
        assert_eq!((i.inner(false, 0.), i.inner(false, 1.)), (0., 1.));
        let o = z(false);
        assert_eq!((o.place(&whole, true, 0.), o.place(&whole, true, 1.), o.place(&small, false, 0.), o.place(&small, false, 1.)), (whole, small, whole, small));
        assert_eq!((o.inner(false, 0.), o.inner(false, 1.)), (1., 0.));
        // (a folder is never half seen under a file that is not whole)
        assert!([&i, &o].iter().all(|z| (0..=50).all(|n| z.inner(true, n as f32 / 50.) == 0. || z.inner(false, n as f32 / 50.) > 0.999)));
        // two tiles side by side stay so: nothing lies over another on the way
        let (a, b) = (i.place(&Rect::new(50., 20., 20., 30.), true, 0.3), i.place(&Rect::new(70., 20., 30., 30.), true, 0.3));
        assert!((a.x + a.w - b.x).abs() < 0.01);
    }

    #[test]
    fn a_slow_computer_draws_the_largest() {
        let now = Instant::now();
        let new: Vec<_> = (0..1000).map(|i| tile(i, 0., i as f32 + 1.)).collect();
        let f = Flow::new(still(&[tile(5000, 0., 1.)]), &new, now).unwrap();
        // (one slow frame, or two, are no slow computer)
        [2, 2, 1, 2, 2].iter().for_each(|&n| f.took(ROOM * n * 3 / 5));
        assert!((0..1000).all(|i| f.draws(i)));
        f.took(ROOM * 2);
        assert_eq!((f.draws(999), f.draws(500), f.draws(499)), (true, true, false));
        // the next way, begun before this one is over, goes on with as many; after a rest all are there
        let next = |at| Flow::new(still(&[tile(5000, 0., 1.)]), &new, at).unwrap().after(Some(&f), at);
        assert_eq!((0..1000).filter(|&i| next(now + TIME / 2).draws(i)).count(), 500);
        assert!((0..1000).all(|i| next(now + TIME).draws(i)));
        (0..9).for_each(|_| f.took(ROOM * 2));
        assert_eq!((0..1000).filter(|&i| f.draws(i)).count(), FEWEST);
    }
}
