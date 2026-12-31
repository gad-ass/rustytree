//! The treemap: folders inside folders, as deep as there is something to see.
//!
//! The row layout is squarified (Bruls, Huizing, van Wijk), as in rustyfiles' `crates/rf-core/src/treemap.rs` (MIT, (c) 2026 Özer
//! Güzel), without the inner loop over a row: the weights come sorted, so a row's largest and smallest are its ends.
//!
//! A drive has millions of files and a map some thousand visible tiles. A folder's entries are therefore looked at once, those too
//! small to be seen are joined into one tile ([`What::Rest`]) before anything is sorted, and a folder that is drawn as a plain tile is
//! never opened. The number of tiles is bounded by the map's area, not by the drive.

use crate::tree::{Metric, NodeId, Totals, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn area(&self) -> f32 {
        self.w * self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// How far a point lies from it; nothing inside.
    fn far(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = ((self.x - x).max(x - self.x - self.w).max(0.), (self.y - y).max(y - self.y - self.h).max(0.));
        dx.hypot(dy)
    }

    /// Smaller by `left`, `top`, `right`, `bottom`, never below nothing.
    fn less(&self, l: f32, t: f32, r: f32, b: f32) -> Rect {
        Rect { x: self.x + l, y: self.y + t, w: (self.w - l - r).max(0.), h: (self.h - t - b).max(0.) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A file, the numbered files it stands for ([`Totals::pile`]), or a folder too small to show what is in it.
    Leaf,
    /// A folder with its contents drawn inside; `header` when there is a strip for its name.
    Folder { header: bool },
    /// What of the folder `node` is one tile: so many files, what they weigh, the largest of them, and how to show them alone.
    Rest { entries: u32, weight: u64, largest: NodeId, loose: Loose },
}

/// The part of a folder that is one tile on the map ([`What::Rest`]), so that a map can show it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Loose {
    /// Files that weigh less than this; `u64::MAX`: all of them, numbered ones too.
    below: u64,
    /// Whatever weighs less than this, folders too: what was too small to be seen.
    dust: u64,
}

impl Loose {
    fn has(&self, tree: &Tree, totals: &Totals, id: NodeId, weight: u64) -> bool {
        weight < self.dust || weight < self.below && !tree.is_dir(id) && (self.below == u64::MAX || totals.pile(id).is_none())
    }
}

/// What makes it the same tile in another map: the file or folder, and whether it is that or the small things in it.
pub type Key = (NodeId, bool);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub node: NodeId,
    pub rect: Rect,
    /// 1 for what lies directly in the folder the map shows.
    pub depth: u8,
    pub what: What,
}

impl Tile {
    pub fn key(&self) -> Key {
        (self.node, matches!(self.what, What::Rest { .. }))
    }

    /// Where the pointer means this tile: a folder only on the strip with its name (`header` high), all else is what lies in it.
    fn own(&self, header: f32) -> Option<Rect> {
        match self.what {
            What::Leaf | What::Rest { .. } => Some(self.rect),
            What::Folder { header: true } => Some(Rect { h: self.rect.h.min(header), ..self.rect }),
            What::Folder { header: false } => None,
        }
    }
}

/// Sizes in pixels.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// The smallest tile, on a side.
    pub least: f32,
    /// A folder's name strip, and how large the folder must be to have one.
    pub header: f32,
    pub header_from: (f32, f32),
    /// How large a folder must be to show its contents.
    pub open_from: (f32, f32),
    pub deepest: u8,
    /// Files that would be smaller than this on a side are one tile when a folder has [`MANY`] of them; 0: only those smaller than
    /// `least`. Infinite: all files of a folder, from two on.
    pub join: f32,
    /// The space between tiles: 1 is the usual one, 0 none.
    pub gaps: f32,
    /// One pixel of the screen: 0.8 at 125%. All edges lie on whole ones, or some of the lines between tiles would be lost.
    pub pixel: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { least: 3., header: 20., header_from: (54., 44.), open_from: (34., 24.), deepest: 40, join: 0., gaps: 1., pixel: 1. }
    }
}

/// So many small files in a folder are one tile; one or two are still told apart.
pub const MANY: usize = 3;

/// The space around a tile: wide between the outer folders, a hair line deep inside.
fn gap(depth: u8) -> f32 {
    match depth {
        0 | 1 => 1.5,
        2 | 3 => 1.,
        _ => 0.5,
    }
}

/// `gap` on both sides of a line, in whole pixels of the screen: what the tile before it gives and what the one after it. All lines of
/// a depth are equally wide, and any gap at all is at least one pixel.
fn apart(gap: f32, pixel: f32) -> (f32, f32) {
    if gap <= 0. {
        return (0., 0.);
    }
    let all = (2. * gap / pixel).round().max(1.);
    let after = (all / 2.).floor();
    ((all - after) * pixel, after * pixel)
}

/// Lays out what is in `folder`. The tiles come outside in: a folder before its contents, so drawing them in order is right, and the
/// last one under a point is the one that is seen there ([`hit`]).
pub fn layout(tree: &Tree, totals: &Totals, folder: NodeId, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    lay(tree, totals, folder, None, area, metric, look)
}

/// The same for what one tile of a map stood for: one by one, however small, as far as there is something to see.
pub fn layout_loose(tree: &Tree, totals: &Totals, folder: NodeId, loose: Loose, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    lay(tree, totals, folder, Some(loose), area, metric, look)
}

fn lay(tree: &Tree, totals: &Totals, folder: NodeId, only: Option<Loose>, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    let mut l = Layout { tree, totals, metric, look, tiles: Vec::new(), pool: Vec::new() };
    l.fill(folder, only, area, 1);
    l.tiles
}

/// All files below `folder` side by side, largest first, whatever folder they are in; those too small to be seen are one tile, last.
pub fn layout_files(tree: &Tree, totals: &Totals, folder: NodeId, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    let whole = tree.weight(folder, totals, metric);
    if whole == 0 || area.area() <= 0. {
        return Vec::new();
    }
    let small = (whole as f64 * (look.least * look.least) as f64 / area.area() as f64).ceil() as u64;
    let (mut items, mut rest, mut few, mut open) = (Vec::new(), 0u64, 0u32, vec![folder]);
    let mut largest = (0u64, folder);
    while let Some(f) = open.pop() {
        for id in tree.children(f) {
            // (a folder with less in it than one visible tile has nothing to show: it is counted whole)
            match totals.weight(tree, id, metric) {
                0 => {}
                w if w < small => (rest, few, largest) = (rest + w, few + totals.pile(id).map_or_else(|| tree.total(id, totals), |p| p.total).files, largest.max((w, id))),
                _ if tree.is_dir(id) => open.push(id),
                w => items.push((w, id)),
            }
        }
    }
    items.sort_unstable_by(|a, b| b.cmp(a));
    let joined = items.len();
    if few > 0 {
        items.push((rest, folder));
    }
    let mut tiles = Vec::with_capacity(items.len());
    let (before, after) = apart(look.gaps, look.pixel);
    squarify(&items, area, look.pixel, |k, r| {
        let r = r.less(after, after, before, before);
        if r.w >= 1. && r.h >= 1. {
            let what = if k == joined { What::Rest { entries: few, weight: rest, largest: largest.1, loose: Loose { below: 0, dust: small } } } else { What::Leaf };
            tiles.push(Tile { node: items[k].1, rect: r, depth: depth(tree, items[k].1, folder), what });
        }
    });
    tiles
}

/// How deep an entry lies below `folder`: 1 for what is directly in it, and for the folder's own joined tile.
fn depth(tree: &Tree, id: NodeId, folder: NodeId) -> u8 {
    let (mut n, mut d) = (id, 0u8);
    while n != folder {
        d = d.saturating_add(1);
        match tree.parent(n) {
            Some(p) => n = p,
            None => break,
        }
    }
    d.max(1)
}

/// The tile seen at a point.
pub fn hit(tiles: &[Tile], x: f32, y: f32) -> Option<&Tile> {
    tiles.iter().rev().find(|t| t.rect.contains(x, y))
}

/// Wider than any space between two tiles, with the edges of the folders around them.
const BETWEEN: f32 = 16.;

/// The tile the pointer means. Between tiles it stays on the one it `was` on, else it takes the nearest file in that folder: the lines
/// are a pixel or two wide, and the folder under them would light up at every step from file to file. A folder is meant only on its
/// name; one without a name on the map never, but for its files; one with nothing drawn in it is one place, and meant all over. At the
/// edge of the map, or between two folders, with a name nearest and none lit yet, nothing is meant.
pub fn aim(tiles: &[Tile], x: f32, y: f32, header: f32, was: Option<Key>) -> Option<&Tile> {
    let far = |t: &Tile| t.own(header).map(|r| r.far(x, y));
    let under = tiles.iter().rposition(|t| t.rect.contains(x, y));
    if let Some(t) = under.map(|i| &tiles[i]).filter(|t| t.own(header).is_some_and(|r| r.contains(x, y))) {
        return Some(t);
    }
    // (a name is held on to only beside it, on the way to the next name; below it the files begin)
    let holds = |t: &Tile| t.own(header).is_some_and(|r| r.far(x, y) <= BETWEEN && (!matches!(t.what, What::Folder { .. }) || y >= r.y && y < r.y + r.h));
    if let Some(t) = was.and_then(|w| tiles.iter().find(|t| t.key() == w && holds(t))) {
        return Some(t);
    }
    let is_folder = |t: &&Tile| matches!(t.what, What::Folder { .. });
    let nearest = |a: &&Tile, b: &&Tile| far(a).unwrap_or(f32::MAX).total_cmp(&far(b).unwrap_or(f32::MAX));
    let Some(i) = under else { return tiles.iter().min_by(nearest).filter(|t| !is_folder(t)) };
    // (what is in a folder comes right after it, and is deeper)
    tiles[i + 1..].iter().take_while(|t| t.depth > tiles[i].depth).filter(|t| !is_folder(t)).min_by(nearest).or(Some(&tiles[i]))
}

struct Layout<'a> {
    tree: &'a Tree,
    totals: &'a Totals,
    metric: Metric,
    look: &'a Look,
    tiles: Vec<Tile>,
    /// Buffers of folders that are done, for the next ones.
    pool: Vec<Vec<(u64, NodeId)>>,
}

impl Layout<'_> {
    fn fill(&mut self, folder: NodeId, only: Option<Loose>, area: Rect, depth: u8) {
        let least = self.look.least;
        let has = |id, w| only.is_none_or(|o| o.has(self.tree, self.totals, id, w));
        let whole = match only {
            None => self.tree.weight(folder, self.totals, self.metric),
            Some(_) => self.tree.children(folder).into_iter().map(|id| (id, self.totals.weight(self.tree, id, self.metric))).filter(|x| has(x.0, x.1)).map(|x| x.1).sum(),
        };
        if whole == 0 || area.w < least || area.h < least {
            return;
        }
        // what gets less than the smallest tile's area is joined
        let small = (whole as f64 * (least * least) as f64 / area.area() as f64).ceil() as u64;
        let mut items = self.pool.pop().unwrap_or_default();
        items.clear();
        let (mut rest, mut few, mut largest) = (0u64, 0u32, (0u64, folder));
        let files = |id| self.totals.pile(id).map_or_else(|| self.tree.total(id, self.totals), |p| p.total).files;
        for id in self.tree.children(folder) {
            match self.totals.weight(self.tree, id, self.metric) {
                0 => {}
                w if !has(id, w) => {}
                w if w < small => (rest, few, largest) = (rest + w, few + files(id), largest.max((w, id))),
                w => items.push((w, id)),
            }
        }
        items.sort_unstable_by(|a, b| b.cmp(a));
        let mut joined = items.len();
        let mut loose = Loose { below: 0, dust: small };
        // (what is shown alone was opened to be seen one by one)
        if self.look.join > 0. && only.is_none() {
            let all = self.look.join.is_infinite();
            loose.below = if all { u64::MAX } else { (whole as f64 * (self.look.join * self.look.join) as f64 / area.area() as f64) as u64 };
            let joins = |&(w, id): &(u64, NodeId)| loose.has(self.tree, self.totals, id, w);
            if items.iter().rev().take_while(|i| i.0 < loose.below).filter(|i| joins(i)).count() >= if all { 2 } else { MANY } {
                items.retain(|i| {
                    let goes = joins(i);
                    if goes {
                        (rest, few, largest) = (rest + i.0, few + files(i.1), largest.max(*i));
                    }
                    !goes
                });
                // (it can be the largest there: in its place by weight all tiles keep their shape)
                joined = items.partition_point(|i| i.0 >= rest);
            } else {
                loose.below = 0;
            }
        }
        if few > 0 {
            // (the dust alone comes last, whatever its weight: it is the part nobody looks for)
            items.insert(joined, (rest, folder));
        }
        let (before, after) = apart(gap(depth) * self.look.gaps, self.look.pixel);
        squarify(&items, area, self.look.pixel, |k, r| {
            let r = r.less(after, after, before, before);
            if r.w < 1. || r.h < 1. {
                return;
            }
            let (_, id) = items[k];
            if few > 0 && k == joined {
                self.tiles.push(Tile { node: folder, rect: r, depth, what: What::Rest { entries: few, weight: rest, largest: largest.1, loose } });
                return;
            }
            let open = depth < self.look.deepest && r.w >= self.look.open_from.0 && r.h >= self.look.open_from.1 && !self.tree.children(id).is_empty();
            if !open {
                self.tiles.push(Tile { node: id, rect: r, depth, what: What::Leaf });
                return;
            }
            let header = r.w >= self.look.header_from.0 && r.h >= self.look.header_from.1;
            self.tiles.push(Tile { node: id, rect: r, depth, what: What::Folder { header } });
            let side = if depth < 3 { 3. } else { 2. };
            self.fill(id, None, r.less(side, if header { self.look.header } else { side }, side, side), depth + 1);
        });
        self.pool.push(items);
    }
}

/// Gives every weight (largest first) its rectangle in `area`, areas in proportion, shapes near squares. The rectangles fill the area,
/// with their edges on whole pixels (0: wherever they fall).
pub fn squarify(items: &[(u64, NodeId)], area: Rect, pixel: f32, mut out: impl FnMut(usize, Rect)) {
    let sum: f64 = items.iter().map(|i| i.0 as f64).sum();
    if sum <= 0. || area.w <= 0. || area.h <= 0. {
        return;
    }
    // (f64: a long row of small tiles must not drift)
    let scale = area.w as f64 * area.h as f64 / sum;
    let (mut x, mut y, mut w, mut h) = (area.x as f64, area.y as f64, area.w as f64, area.h as f64);
    // (one edge is worked out the same way for both tiles at it, so it lands on the same pixel)
    let pixel = pixel as f64;
    let snap = |v: f64| if pixel > 0. { (v / pixel).round() * pixel } else { v };
    let mut i = 0;
    while i < items.len() {
        let side = w.min(h);
        // how far from a square the worst tile of a row is
        let worst = |sum: f64, max: f64, min: f64| (side * side * max / (sum * sum)).max(sum * sum / (side * side * min));
        let max = items[i].0 as f64 * scale;
        let (mut row, mut min, mut j) = (max, max, i + 1);
        while let Some(next) = items.get(j).map(|n| n.0 as f64 * scale) {
            // (the joined small ones come last and may be larger than the row's first)
            let (top, low) = (max.max(next), min.min(next));
            if worst(row + next, top, low) > worst(row, max, min) {
                break;
            }
            (row, min, j) = (row + next, low, j + 1);
        }
        let last = j == items.len();
        let across = w >= h;
        let (long, short) = if across { (h, w) } else { (w, h) };
        let thick = if last { short } else { (row / long).min(short) };
        let mut at = 0.;
        for (k, item) in items[i..j].iter().enumerate() {
            let len = if i + k + 1 == j { (long - at).max(0.) } else { item.0 as f64 * scale / row * long };
            let end = at + len;
            let (l, t, r, b) = if across { (x, y + at, x + thick, y + end) } else { (x + at, y, x + end, y + thick) };
            let (l, t, r, b) = (snap(l), snap(t), snap(r), snap(b));
            out(i + k, Rect::new(l as f32, t as f32, (r - l) as f32, (b - t) as f32));
            at = end;
        }
        if across {
            (x, w) = (x + thick, (w - thick).max(0.));
        } else {
            (y, h) = (y + thick, (h - thick).max(0.));
        }
        i = j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(w: &[u64], a: Rect) -> Vec<Rect> {
        let items: Vec<_> = w.iter().map(|&w| (w, 0)).collect();
        let mut out = vec![Rect::default(); w.len()];
        squarify(&items, a, 0., |k, r| out[k] = r);
        out
    }

    #[test]
    fn the_rectangles_fill_the_area_in_proportion() {
        let many: Vec<u64> = (1..=700).rev().collect();
        for (w, a) in [(&[6, 6, 4, 3, 2, 2, 1][..], Rect::new(0., 0., 600., 400.)), (&[1], Rect::new(5., 5., 50., 80.)), (&many, Rect::new(0., 0., 1000., 600.)),
            (&[9, 5, 1, 40], Rect::new(10., 20., 300., 700.))] {
            let r = rects(w, a);
            let sum: u64 = w.iter().sum();
            for (r, &w) in r.iter().zip(w) {
                let want = a.area() * w as f32 / sum as f32;
                assert!((r.area() - want).abs() <= want * 0.002 + 0.1, "{r:?} should have {want}");
                assert!(r.x >= a.x - 0.01 && r.y >= a.y - 0.01 && r.x + r.w <= a.x + a.w + 0.02 && r.y + r.h <= a.y + a.h + 0.02);
            }
            for (i, p) in r.iter().enumerate() {
                for q in &r[i + 1..] {
                    let (ow, oh) = ((p.x + p.w).min(q.x + q.w) - p.x.max(q.x), (p.y + p.h).min(q.y + q.h) - p.y.max(q.y));
                    assert!(ow <= 0.01 || oh <= 0.01, "{p:?} over {q:?}");
                }
            }
        }
        assert!(rects(&[6, 6, 4, 3, 2, 2, 1], Rect::new(0., 0., 600., 400.)).iter().all(|r| (r.w / r.h).max(r.h / r.w) < 4.));
        assert_eq!(rects(&[1, 2], Rect::new(0., 0., 0., 9.)), [Rect::default(); 2]);
    }

    /// The files `first..` in `area`, with the usual lines between them.
    fn files(first: NodeId, w: &[u64], area: Rect, depth: u8) -> Vec<Tile> {
        let (before, after) = apart(gap(depth), 1.);
        let items: Vec<_> = w.iter().map(|&w| (w, 0)).collect();
        let mut out = Vec::new();
        squarify(&items, area, 1., |k, r| out.push(Tile { node: first + k as NodeId, rect: r.less(after, after, before, before), depth, what: What::Leaf }));
        out
    }

    /// Two folders side by side: 1 with files and the folder 2 in it, 3 with files. All have a strip with their name.
    fn two_folders() -> Vec<Tile> {
        let folder = |node, rect, depth| Tile { node, rect, depth, what: What::Folder { header: true } };
        let mut t = vec![folder(1, Rect::new(1., 1., 398., 298.), 1)];
        t.extend(files(10, &[9, 7, 5, 4, 3, 2, 2, 1], Rect::new(4., 21., 392., 175.), 2));
        t.push(folder(2, Rect::new(5., 197., 390., 98.), 2));
        t.extend(files(30, &[6, 5, 3], Rect::new(8., 217., 384., 75.), 3));
        t.push(folder(3, Rect::new(402., 1., 197., 298.), 1));
        t.extend(files(50, &[4, 4, 2, 1], Rect::new(405., 21., 191., 275.), 2));
        t
    }

    /// Goes from point to point as the pointer does, a pixel at a time, and says what it was on.
    fn walk(tiles: &[Tile], points: impl Iterator<Item = (f32, f32)>) -> Vec<Key> {
        let (mut was, mut all) = (None, Vec::new());
        for (x, y) in points {
            was = aim(tiles, x, y, 20., was).map(Tile::key);
            all.extend(was);
        }
        all
    }

    #[test]
    fn from_file_to_file_no_folder_lights_up() {
        let t = two_folders();
        let on = |x: f32, y: f32| t.iter().any(|t| matches!(t.what, What::Folder { .. }) && t.own(20.).unwrap().contains(x, y));
        let mut lines = 0;
        for y in (22..196).chain(218..292) {
            let row = || (6..394).map(|x| (x as f32, y as f32));
            // (the tile that is drawn there would be the folder, on every line between two files)
            lines += row().filter(|&(x, y)| matches!(hit(&t, x, y).unwrap().what, What::Folder { .. })).count();
            let seen = walk(&t, row());
            assert_eq!(seen.len(), 388);
            assert!(seen.iter().all(|k| k.0 >= 10), "row {y}: {seen:?}");
            // nothing comes twice: a tile that is left does not light up again
            let mut turns = seen.clone();
            turns.dedup();
            let all: std::collections::HashSet<_> = turns.iter().collect();
            assert_eq!(all.len(), turns.len(), "row {y}: {turns:?}");
        }
        assert!(lines > 500, "{lines}");
        // down through both folders, and with every point by itself: a folder is on its name, or a line beside it
        for x in 0..600 {
            let mut was = None;
            for y in 0..300 {
                let (x, y) = (x as f32, y as f32);
                let alone = aim(&t, x, y, 20., None);
                assert!(alone.is_none_or(|t| t.node >= 10 || on(x, y)), "{x} {y}: {alone:?}");
                // (nothing at all only at the edge of the map and between the two folders)
                assert!(alone.is_some() || hit(&t, x, y).is_none(), "{x} {y}");
                was = aim(&t, x, y, 20., was).map(Tile::key);
                let Some(now) = t.iter().find(|t| Some(t.key()) == was) else { continue };
                assert!(now.own(20.).unwrap().far(x, y) <= BETWEEN, "{x} {y}: {now:?}");
            }
        }
    }

    #[test]
    fn a_folder_is_meant_on_its_name() {
        let mut t = two_folders();
        let seen = walk(&t, (1..599).map(|x| (x as f32, 10.)));
        // from one name to the other nothing else lights up
        assert!(seen.iter().all(|k| k.0 == 1 || k.0 == 3) && seen.contains(&(1, false)) && seen.contains(&(3, false)));
        // without a name on the map its files are meant everywhere, and nothing at all when the map is empty
        t[0].what = What::Folder { header: false };
        assert!(walk(&t, (2..398).map(|x| (x as f32, 10.))).iter().all(|k| k.0 >= 10));
        assert!(aim(&[], 5., 5., 20., Some((1, false))).is_none());
        // nothing is drawn in this one
        assert_eq!(aim(&t[..1], 50., 150., 20., None).unwrap().node, 1);
        // the small things in a folder are a tile like any other, and not the folder
        t[2].what = What::Rest { entries: 7, weight: 7, largest: 1, loose: Loose::default() };
        t[2].node = 1;
        let r = t[2].rect;
        assert_eq!(aim(&t, r.x + 3., r.y + 3., 20., None).unwrap().key(), (1, true));
    }

    #[test]
    fn a_tile_that_moved_away_is_let_go() {
        let t = two_folders();
        let r = t[1].rect;
        let (x, y) = (r.x + r.w + 0.5, r.y + 5.);
        assert_eq!(aim(&t, x, y, 20., Some(t[1].key())).unwrap().node, t[1].node);
        let mut later = t.clone();
        later[1].rect.w -= 40.;
        assert_ne!(aim(&later, x, y, 20., Some(t[1].key())).unwrap().node, t[1].node);
    }
}
