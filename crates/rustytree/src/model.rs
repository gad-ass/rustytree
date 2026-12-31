//! What the window shows of a scan: the open rows of the tree, the map's tiles, the lists. Worked out off the interface thread, also
//! while the scan runs: with millions of files even a sort is too long for a frame.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rustytree_scan::changes::{self, Change, Changes, How};
use rustytree_scan::map::{self, Look, Loose, Rect, Tile, What};
use rustytree_scan::piles::{Numbered, Pile};
use rustytree_scan::stats::{self, Sum};
use rustytree_scan::{Filter, Kind, Metric, NodeId, Total, Totals, Tree};

use crate::kept::Compare;
use crate::settings::Column;

/// So many of the largest files are listed, and so many of the largest changes.
pub const LARGEST: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Map,
    Largest,
    Types,
    /// Files with the same content: found by a search of its own (copies.rs).
    Copies,
    /// Older versions (older.rs), over a map that shows where they are.
    Older,
    /// What came, went, grew and shrank since an earlier scan, over a map that shows where.
    Changes,
}

#[derive(Clone)]
pub struct Ask {
    pub tree: Arc<Tree>,
    /// The folder shown; everything else is about what is in it.
    pub view: NodeId,
    /// Folders, and the files that stand for numbered ones.
    pub open: HashSet<NodeId>,
    /// Folders whose files are listed one by one, not as one row.
    pub open_files: HashSet<NodeId>,
    pub sort: Column,
    pub descending: bool,
    pub metric: Metric,
    pub flat: bool,
    /// Only this part of the folder is on the map.
    pub loose: Option<Loose>,
    pub area: (f32, f32),
    pub look: Look,
    pub tab: Tab,
    /// Only the files that pass it are shown and counted.
    pub filter: Option<Arc<Filter>>,
    /// Numbered files that belong together are shown as one; those of this tree found so far.
    pub as_one: bool,
    pub numbered: Arc<Mutex<Numbered>>,
    /// The earlier scan this one is held against.
    pub compare: Option<Arc<Compare>>,
    /// The map is coloured by age; what was read for that last.
    pub by_age: bool,
    pub ages: Arc<crate::shade::Memory>,
    /// The rows are in the order of what changed: the largest growth first, or last.
    pub by_change: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Row {
    /// The entry; for a row of `files`, the folder they are in.
    pub node: NodeId,
    pub depth: u16,
    pub files: bool,
    /// So many of those are links, or other names of a file that counts elsewhere: they are no files in the numbers.
    pub links: u32,
    /// All the numbered files that `node` stands for.
    pub pile: bool,
    pub total: Total,
    /// By what is measured, and the same of the folder it lies in.
    pub weight: u64,
    pub of: u64,
    /// How much more or less than in the earlier scan, by what is measured.
    pub change: i64,
}

/// A line of what changed, with its words: what is gone is in no tree that the window shows.
pub struct Changed {
    pub what: Change,
    pub name: String,
    /// The folder it is or was in, from the scanned one on.
    pub folder: String,
    pub dir: bool,
    /// The nearest folder around something that is gone.
    pub around: NodeId,
}

#[derive(Default)]
pub struct Model {
    pub root: Total,
    pub shown: Total,
    /// With a filter: the same folder without it.
    pub whole: Option<Total>,
    pub totals: Totals,
    pub rows: Vec<Row>,
    pub tiles: Vec<Tile>,
    pub scale: Scale,
    /// What the folders on the map that are not opened have most of. Looked up while drawing: read from the tree in every frame it took
    /// 10 ms and more on a map of a whole drive.
    pub kinds: HashMap<NodeId, Kind>,
    /// How deep the map goes: 1 when it shows only what lies directly in the folder.
    pub levels: u8,
    pub largest: Vec<(NodeId, u64)>,
    pub types: Vec<(Kind, Sum, Vec<(String, Sum)>)>,
    /// What changed since the earlier scan, while there is one beside this.
    pub changed: Option<Since>,
    /// How old things are, when the map is coloured by that.
    pub ages: Option<Arc<crate::shade::Ages>>,
}

pub struct Since {
    /// When the earlier scan was made.
    pub since: u64,
    pub lines: Vec<Changed>,
    /// How many changes there are in all.
    pub all: usize,
    pub diff: i64,
    /// Folders that only one of the scans could read.
    pub unread: usize,
    /// Of the map's tiles, those with more in them than before (`true`) and those with less.
    pub tiles: HashMap<map::Key, bool>,
}

impl Model {
    /// Finds out what the closed folders among `tiles` have most of, those not known yet.
    pub fn read_kinds<'a>(&mut self, tree: &Tree, tiles: impl Iterator<Item = &'a Tile>) {
        let new: Vec<NodeId> = tiles.filter(|t| t.what == What::Leaf && tree.is_dir(t.node) && !self.kinds.contains_key(&t.node)).map(|t| t.node).collect();
        self.kinds.extend(stats::main_kinds(tree, &self.totals, &new));
    }

    /// The pile that a chosen entry means; none for `alone`, the file itself.
    pub fn pile(&self, id: NodeId, alone: bool) -> Option<&Pile> {
        self.totals.pile(id).filter(|_| !alone)
    }

    pub fn name(&self, tree: &Tree, id: NodeId, alone: bool) -> String {
        self.pile(id, alone).map_or_else(|| tree.name(id).into_owned(), |p| p.name.clone())
    }

    /// To be read: that of a pile is none on the disk.
    pub fn path(&self, tree: &Tree, id: NodeId, alone: bool) -> PathBuf {
        let p = tree.path(id);
        self.pile(id, alone).map_or_else(|| p.clone(), |x| p.with_file_name(&x.name))
    }
}

impl Ask {
    fn order(&self, a: &Row, b: &Row) -> Ordering {
        let key = |r: &Row| match self.sort {
            Column::Name => 0,
            Column::Share => r.weight,
            Column::Size => r.total.size,
            Column::Disk => r.total.alloc,
            Column::Files => r.total.files as u64,
            Column::Folders => r.total.dirs as u64,
            Column::Date => r.total.mtime as u64,
        };
        if let Some(down) = self.by_change {
            let o = a.change.cmp(&b.change);
            return if down { o.reverse() } else { o }.then(key(b).cmp(&key(a))).then(a.node.cmp(&b.node));
        }
        let o = key(a).cmp(&key(b));
        // (equal ones keep one order, or the rows would jump while the scan runs)
        if self.descending { o.reverse() } else { o }.then(a.node.cmp(&b.node))
    }

    fn rows(&self, totals: &Totals, ch: Option<&Changes>, node: NodeId, depth: u16, out: &mut Vec<Row>) {
        let whole = self.metric.of(&self.tree.total(node, totals));
        let (mut list, mut files) = (Vec::new(), Vec::new());
        for id in self.tree.children(node).filter(|&id| !self.tree.is_gone(id) && totals.shows(&self.tree, id) && !totals.piles().hides(id)) {
            let total = totals.seen(&self.tree, id);
            let r = Row { node: id, depth, files: false, links: 0, pile: totals.pile(id).is_some(), total, weight: self.metric.of(&total), of: whole, change: self.change(totals, ch, id) };
            if self.tree.is_dir(id) { list.push(r) } else { files.push(r) }
        }
        let one_by_one = files.len() < 2 || list.is_empty() || self.open_files.contains(&node);
        let group = (files.len() > 1 && !list.is_empty()).then(|| {
            let mut t = Total::default();
            for f in &files {
                t.size += f.total.size;
                t.alloc += f.total.alloc;
                t.files += f.total.files;
                t.mtime = t.mtime.max(f.total.mtime);
            }
            let change = files.iter().map(|f| f.change).sum();
            let links = files.iter().filter(|f| !f.pile && (self.tree.is_link(f.node) || self.tree.is_extra_name(f.node))).count() as u32;
            Row { node, depth, files: true, links, pile: false, total: t, weight: self.metric.of(&t), of: whole, change }
        });
        match group {
            Some(g) => list.push(g),
            None => list.append(&mut files),
        }
        self.sorted(&mut list);
        for r in list {
            out.push(r);
            if r.files && one_by_one {
                self.sorted(&mut files);
                for f in files.drain(..) {
                    let f = Row { depth: depth + 1, ..f };
                    out.push(f);
                    self.numbers(totals, ch, &f, out);
                }
            } else if r.pile {
                self.numbers(totals, ch, &r, out);
            } else if !r.files && self.open.contains(&r.node) {
                self.rows(totals, ch, r.node, depth + 1, out);
            }
        }
    }

    /// How much more an entry has than in the earlier scan; of a file that stands for a pile, all of the pile.
    fn change(&self, totals: &Totals, ch: Option<&Changes>, id: NodeId) -> i64 {
        ch.map_or(0, |c| totals.pile(id).map_or_else(|| c.of(id).of(self.metric), |p| p.files.iter().map(|&f| c.of(f).of(self.metric)).sum()))
    }

    /// The files of a pile that is open, by number whatever the order of the rest: so a gap is seen. (Nor is it the order of the letters
    /// in "1, 2, 10".)
    fn numbers(&self, totals: &Totals, ch: Option<&Changes>, pile: &Row, out: &mut Vec<Row>) {
        let Some(p) = totals.pile(pile.node).filter(|_| pile.pile && self.open.contains(&pile.node)) else { return };
        let list = p.files.iter().map(|&f| {
            let total = self.tree.total(f, totals);
            Row { node: f, depth: pile.depth + 1, files: false, links: 0, pile: false, total, weight: self.metric.of(&total), of: pile.of, change: ch.map_or(0, |c| c.of(f).of(self.metric)) }
        });
        if self.sort == Column::Name && self.descending { out.extend(list.rev()) } else { out.extend(list) }
    }

    fn sorted(&self, list: &mut [Row]) {
        if self.sort != Column::Name || self.by_change.is_some() {
            return list.sort_unstable_by(|a, b| self.order(a, b));
        }
        list.sort_by_cached_key(|r| (r.files, if r.files { String::new() } else { self.tree.name(r.node).to_lowercase() }));
        if self.descending {
            list.reverse();
        }
    }

    pub fn answer(&self) -> Model {
        let t = &self.tree;
        let whole = self.filter.as_ref().map(|_| t.total(self.view, &t.totals()));
        let mut totals = self.filter.as_ref().map_or_else(|| t.totals(), |f| t.totals_of(f));
        if self.as_one {
            let mut n = self.numbered.lock().unwrap_or_else(|e| e.into_inner());
            n.read(t);
            totals.show_as_one(n.piles(t, &totals));
        }
        let shown = t.total(self.view, &totals);
        let w = self.metric.of(&shown);
        // (the pairs of another scan than this one say nothing of it)
        let compare = self.compare.as_ref().filter(|c| c.is_of(&self.tree));
        let old_totals = compare.map(|c| c.totals(self.filter.as_deref(), self.as_one));
        let ch = compare.zip(old_totals.as_ref()).map(|(c, old)| Changes::new(&c.old, old, t, &totals, &c.pairs));
        let mut m = Model { root: totals.root(), shown, whole, rows: vec![Row { node: self.view, depth: 0, files: false, links: 0, pile: false, total: shown, weight: w, of: w, change: self.change(&totals, ch.as_ref(), self.view) }], ..Default::default() };
        if self.open.contains(&self.view) {
            self.rows(&totals, ch.as_ref(), self.view, 1, &mut m.rows);
        }
        let area = Rect::new(0., 0., self.area.0, self.area.1);
        match self.tab {
            Tab::Map if self.flat => m.tiles = map::layout_files(t, &totals, self.view, area, self.metric, &self.look),
            Tab::Map if let Some(loose) = self.loose => m.tiles = map::layout_loose(t, &totals, self.view, loose, area, self.metric, &self.look),
            Tab::Map | Tab::Copies | Tab::Older | Tab::Changes => m.tiles = map::layout(t, &totals, self.view, area, self.metric, &self.look),
            Tab::Largest => m.largest = stats::largest(t, &totals, self.view, LARGEST, if self.metric == Metric::OnDisk { Metric::OnDisk } else { Metric::Size }),
            Tab::Types => {
                for (ext, kind, sum) in stats::extensions(t, &totals, self.view) {
                    let i = m.types.iter().position(|x| x.0 == kind).unwrap_or_else(|| {
                        m.types.push((kind, Sum::default(), Vec::new()));
                        m.types.len() - 1
                    });
                    let g = &mut m.types[i];
                    g.1.files += sum.files;
                    g.1.size += sum.size;
                    g.1.alloc += sum.alloc;
                    g.2.push((ext, sum));
                }
                m.types.sort_by_key(|x| std::cmp::Reverse(x.1.size));
            }
        }
        // (a folder too small to open is as strong as the largest file in it)
        let sizes = m.tiles.iter().filter(|x| x.what == What::Leaf).map(|x| totals.pile(x.node).map_or_else(|| t.total(x.node, &totals).largest, |p| p.total.size));
        m.scale = Scale::of(sizes.collect());
        m.levels = m.tiles.iter().map(|x| x.depth).max().unwrap_or(1);
        if let Some(((c, ch), old)) = compare.zip(ch.as_ref()).zip(old_totals.as_ref()) {
            m.changed = Some(self.changed(c, ch, &totals, old, &m.tiles));
        }
        drop(ch);
        if self.by_age {
            m.ages = Some(self.ages.ages(t, &totals, self.view, self.metric, &self.filter, shown));
        }
        m.totals = totals;
        let tiles = std::mem::take(&mut m.tiles);
        m.read_kinds(t, tiles.iter());
        m.tiles = tiles;
        m
    }
}

impl Ask {
    fn changed(&self, c: &Compare, ch: &Changes, totals: &Totals, old_totals: &Totals, tiles: &[Tile]) -> Since {
        let t = &*self.tree;
        // (the list is made only where it is looked at)
        let said = if self.tab == Tab::Changes { ch.list(self.view, self.metric, LARGEST) } else { changes::Said { diff: ch.of(self.view).of(self.metric), ..Default::default() } };
        let lines = said.list.into_iter().map(|what| {
            let gone = what.how == How::Gone;
            let (tree, all): (&Tree, _) = if gone { (&c.old, old_totals) } else { (t, totals) };
            let n = what.node;
            let up = tree.parent(n).map(|p| tree.path(p)).unwrap_or_default();
            let folder = up.strip_prefix(tree.root()).unwrap_or(&up).to_path_buf();
            // (of the numbered files that are gone the first may be another one than the first of all)
            let pile = if what.pile == 0 { None } else if gone { all.piles().around(tree, n).or(Some(n)).and_then(|f| all.pile(f)) } else { all.pile(n) };
            let name = pile.map_or_else(|| tree.name(n).into_owned(), |p| p.name.clone());
            let around = if gone { std::iter::successors(Some(folder.as_path()), |p| p.parent()).find_map(|p| t.find(&t.root().join(p)).filter(|&k| t.is_dir(k) && !t.is_gone(k))).unwrap_or(0) } else { n };
            Changed { dir: tree.is_dir(n), what, name, folder: folder.to_string_lossy().into_owned(), around }
        }).collect();
        // what a tile stands for: an entry with all in it, or what is too small in a folder to have a tile of its own
        let mut inside: HashMap<NodeId, i64> = HashMap::new();
        for x in tiles.iter().filter(|x| !matches!(x.what, What::Rest { .. })) {
            if let Some(p) = t.parent(x.node) {
                *inside.entry(p).or_default() += self.change(totals, Some(ch), x.node);
            }
        }
        let mut signs = HashMap::new();
        if self.tab == Tab::Changes {
            for x in tiles {
                let d = match x.what {
                    What::Folder { .. } => 0,
                    What::Leaf => self.change(totals, Some(ch), x.node),
                    What::Rest { .. } => {
                        let all: i64 = t.children(x.node).filter(|&k| !t.is_gone(k)).map(|k| ch.of(k).of(self.metric)).sum();
                        all - inside.get(&x.node).copied().unwrap_or(0)
                    }
                };
                if d != 0 {
                    signs.insert(x.key(), d > 0);
                }
            }
        }
        Since { since: c.head.when, lines, all: said.all, diff: said.diff, unread: said.unread, tiles: signs }
    }
}

/// The row an arrow key goes to from row `at`; the row of a folder's files is none of its own and is passed over. With nothing marked it
/// is the first row in sight, `first`, for either key: "up" once did nothing then.
pub fn step(rows: &[Row], at: Option<usize>, down: bool, first: usize) -> Option<usize> {
    let own = |i: &usize| !rows[*i].files;
    match at {
        // (at an end it stays there, and is brought into sight)
        Some(i) if down => (i + 1..rows.len()).find(own).or(Some(i)),
        Some(i) => (0..i.min(rows.len())).rev().find(own).or(Some(i)),
        None => {
            let first = first.min(rows.len());
            (first..rows.len()).find(own).or_else(|| (0..first).rev().find(own))
        }
    }
}

/// Which sizes the colours from green to red stand for, by the files on the map: a quarter of the way at the middle one, half at one that
/// only 15 of 100 exceed, three quarters at 3 of 100, and all of it at the largest. One giant so takes no colour from the others.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Scale(pub [u64; 5]);

impl Scale {
    pub fn of(mut sizes: Vec<u64>) -> Scale {
        sizes.retain(|&s| s > 0);
        sizes.sort_unstable();
        let at = |p: f64| sizes.get(((sizes.len().max(1) - 1) as f64 * p).ceil() as usize).copied().unwrap_or(0);
        Scale([at(0.05), at(0.5), at(0.85), at(0.97), at(1.)])
    }

    /// 0 to 1.
    pub fn at(&self, size: u64) -> f32 {
        let s = &self.0;
        if s[0] == s[4] {
            // (all alike: none of them stands out)
            return if size > s[4] { 1. } else { 0.25 };
        }
        let Some(i) = s.iter().rposition(|&x| size >= x) else { return 0. };
        let Some(&next) = s.get(i + 1) else { return 1. };
        let ln = |x: u64| (x.max(1) as f64).ln();
        ((i as f64 + (ln(size) - ln(s[i])) / (ln(next) - ln(s[i])).max(1e-9)) / 4.) as f32
    }
}

/// How strong a part of its folder is, 0 to 1. What fills a folder that is itself next to nothing in what is `shown` is not important:
/// a folder counts in full from a hundredth of it on, and not at all below a ten-thousandth.
pub fn share(weight: u64, folder: u64, shown: u64) -> f32 {
    let part = |a: u64, b: u64| (a as f64 / b.max(1) as f64).clamp(0., 1.);
    let counts = ((part(folder, shown).max(1e-9).log10() + 4.) / 2.).clamp(0., 1.);
    (part(weight, folder).sqrt() * counts) as f32
}

/// How strong a file's colour is by its size: 1 for the largest file of the whole scan, 0 for one 400 times smaller.
pub fn strength(size: u64, largest: u64) -> f32 {
    let ratio = (size.max(1) as f64 / largest.max(1) as f64).min(1.);
    (1. + ratio.ln() / 400f64.ln()).max(0.) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};

    fn ask(dir: &std::path::Path) -> Ask {
        let (tree, _) = Scan::start(dir, Options::default()).wait().unwrap();
        Ask { tree, view: 0, open: HashSet::from([0]), open_files: HashSet::new(), sort: Column::Size, descending: true, metric: Metric::Size, flat: false, loose: None, area: (600., 400.), look: Look::default(), tab: Tab::Map, filter: None, as_one: true, numbered: Default::default(), compare: None, by_age: false, ages: Default::default(), by_change: None }
    }

    #[test]
    fn ages_are_read_once_and_a_folder_sleeps_by_its_newest_file() {
        let d = std::env::temp_dir().join(format!("rustytree-ages-{}", std::process::id()));
        for (name, size, days) in [("old/a", 10, 1000), ("old/in/b", 20, 400), ("mixed/c", 40, 1000), ("mixed/d", 80, 1), ("mixed/in/e", 160, 200)] {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![0; size]).unwrap();
            let at = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(at).unwrap();
        }
        let mut a = ask(&d);
        assert!(a.answer().ages.is_none());
        a.by_age = true;
        let first = a.answer().ages.unwrap();
        // (a month, half a year, a year, two years, older, no date: "old" sleeps whole, of "mixed" only the folder in it)
        assert_eq!((first.sums, first.sleeping), ([80, 0, 160, 20, 50, 0], [0, 0, 160, 30, 0, 0]));
        // half of what is in "mixed" is from half a year ago or before
        let mixed = first.folders[&a.tree.find(&d.join("mixed")).unwrap()];
        assert_eq!((mixed.main(), (mixed.part_from(4) * 280.).round()), (2, 40.));
        // for another tab they are there already, and for another folder they are others
        a.tab = Tab::Older;
        assert!(Arc::ptr_eq(&first, &a.answer().ages.unwrap()));
        a.view = a.tree.find(&d.join("old")).unwrap();
        assert_eq!(a.answer().ages.unwrap().sums, [0, 0, 0, 20, 10, 0]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_rows_follow_what_is_open_and_the_order() {
        let d = std::env::temp_dir().join(format!("rustytree-model-{}", std::process::id()));
        for (p, n) in [("big/a.bin", 900), ("big/b.bin", 50), ("Small/c.txt", 10), ("x.txt", 5), ("y.txt", 30)] {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0; n]).unwrap();
        }
        let mut a = ask(&d);
        let names = |a: &Ask| a.answer().rows.iter().skip(1).map(|r| if r.files { format!("{} files", r.total.files) } else { a.tree.name(r.node).into_owned() }).collect::<Vec<_>>();
        assert_eq!(names(&a), ["big", "2 files", "Small"]);
        a.open_files.insert(0);
        a.open.insert(a.tree.find(&d.join("big")).unwrap());
        assert_eq!(names(&a), ["big", "a.bin", "b.bin", "2 files", "y.txt", "x.txt", "Small"]);
        (a.sort, a.descending) = (Column::Name, false);
        assert_eq!(names(&a), ["big", "a.bin", "b.bin", "Small", "2 files", "x.txt", "y.txt"]);
        // a folder shown alone: its rows, its map, its lists
        a.view = a.tree.find(&d.join("big")).unwrap();
        a.tab = Tab::Largest;
        let m = a.answer();
        assert_eq!((m.shown.size, m.root.size, m.rows.len(), m.largest.len()), (950, 995, 3, 2));
        assert_eq!((m.rows[1].weight, m.rows[1].of, m.rows[1].depth), (900, 950, 1));
        // (the lists of the clean-up lie beside the map)
        for tab in [Tab::Copies, Tab::Older] {
            a.tab = tab;
            assert!(!a.answer().tiles.is_empty(), "{tab:?}");
        }
        a.tab = Tab::Types;
        assert_eq!(a.answer().types.len(), 1);
        // with a filter only what passes has a row, and the whole is known beside it
        (a.view, a.tab, a.filter) = (0, Tab::Map, Some(Arc::new(Filter::parse("ext:txt size:>7", &|_, _, _| None))));
        let m = a.answer();
        assert_eq!((m.shown.size, m.shown.files, m.shown.dirs, m.whole.unwrap().size), (40, 2, 1, 995));
        assert_eq!(names(&a), ["Small", "y.txt"], "by name, folders first; one file alone needs no row for the files");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_closed_folder_has_the_kind_of_most_of_it() {
        let d = std::env::temp_dir().join(format!("rustytree-kinds-{}", std::process::id()));
        for (p, n) in [("in/shots/a.mp4", 900), ("in/shots/b.zip", 300), ("in/c.png", 50), ("d.txt", 700)] {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0; n]).unwrap();
        }
        let mut a = ask(&d);
        let id = |a: &Ask, n: &str| a.tree.find(&d.join(n)).unwrap();
        // only for what is drawn as one tile, and each file has its own
        assert!(a.answer().kinds.is_empty());
        a.look.deepest = 1;
        assert_eq!(a.answer().kinds, HashMap::from([(id(&a, "in"), Kind::Media)]));
        a.look.deepest = 2;
        assert_eq!(a.answer().kinds, HashMap::from([(id(&a, "in/shots"), Kind::Media)]));
        // a filter says anew what there is most of
        a.filter = Some(Arc::new(Filter::parse("ext:zip", &|_, _, _| None)));
        assert_eq!(a.answer().kinds.into_values().collect::<Vec<_>>(), [Kind::Archive]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn numbered_files_are_one_row_until_it_is_opened() {
        let d = std::env::temp_dir().join(format!("rustytree-numbered-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Sub")).unwrap();
        for (p, n) in [("Sub/c.txt", 1), ("z.txt", 3), ("sky_1.jpg", 10), ("sky_2.jpg", 40), ("sky_3.jpg", 10), ("sky_5.jpg", 10), ("sky_10.jpg", 20)] {
            std::fs::write(d.join(p), vec![0; n]).unwrap();
        }
        let mut a = ask(&d);
        let id = |a: &Ask, n: &str| a.tree.find(&d.join(n)).unwrap();
        let names = |a: &Ask| {
            let m = a.answer();
            m.rows.iter().skip(1).map(|r| match m.totals.pile(r.node).filter(|_| r.pile) {
                Some(p) => format!("{} {}", p.name, r.total.files),
                None if r.files => format!("{} files", r.total.files),
                None => a.tree.name(r.node).into_owned(),
            }).collect::<Vec<_>>()
        };
        // the numbers of files are those on the disk
        assert_eq!(names(&a), ["6 files", "Sub"]);
        a.open_files.insert(0);
        assert_eq!(names(&a), ["6 files", "sky_[1–10].jpg 5", "z.txt", "Sub"]);
        a.open.insert(id(&a, "sky_1.jpg"));
        assert_eq!(names(&a), ["6 files", "sky_[1–10].jpg 5", "sky_1.jpg", "sky_2.jpg", "sky_3.jpg", "sky_5.jpg", "sky_10.jpg", "z.txt", "Sub"]);
        // by name: by their numbers, both ways
        (a.sort, a.descending) = (Column::Name, false);
        assert_eq!(names(&a)[3..8], ["sky_1.jpg", "sky_2.jpg", "sky_3.jpg", "sky_5.jpg", "sky_10.jpg"]);
        a.descending = true;
        assert!(names(&a).windows(2).any(|w| w == ["sky_10.jpg", "sky_5.jpg"]));
        let m = a.answer();
        let (row, first) = (m.rows.iter().find(|r| r.pile).unwrap(), id(&a, "sky_1.jpg"));
        assert_eq!((row.node, row.total.size, m.shown.size, m.shown.files), (first, 90, 94, 7));
        assert_eq!(m.totals.pile(first).map(|p| (p.missing, p.hidden)), Some((5, 0)));
        assert_eq!((m.totals.piles().around(&a.tree, id(&a, "sky_3.jpg")), m.totals.piles().around(&a.tree, first)), (Some(first), None));
        // one tile, and one line among the largest
        assert_eq!(m.tiles.iter().filter(|t| t.node == first).count(), 1);
        assert!(!m.tiles.iter().any(|t| t.node == id(&a, "sky_2.jpg")));
        a.tab = Tab::Largest;
        assert_eq!(a.answer().largest[0], (first, 90));
        // what a filter hides is not missing
        a.filter = Some(Arc::new(Filter::parse("size:>15", &|_, _, _| None)));
        let m = a.answer();
        let p = m.totals.pile(id(&a, "sky_2.jpg")).unwrap();
        assert_eq!((p.files.len(), p.total.size, p.missing, p.hidden), (2, 60, 5, 3));
        // switched off, each is a file as it was
        (a.as_one, a.filter, a.tab) = (false, None, Tab::Map);
        let m = a.answer();
        assert_eq!((m.rows.iter().filter(|r| r.pile).count(), m.rows.len()), (0, 9));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn beside_an_earlier_scan_the_rows_the_list_and_the_map_say_what_changed() {
        let d = std::env::temp_dir().join(format!("rustytree-since-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let put = |p: &str, n: usize| {
            let p = d.join("in").join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0; n]).unwrap();
        };
        [("Films/a.mp4", 9000), ("Films/b.mp4", 5000), ("Old/x.bin", 3000), ("Same/s.txt", 4000), ("t.txt", 10), ("u.txt", 10)].iter().for_each(|x| put(x.0, x.1));
        let mut a = ask(&d.join("in"));
        crate::kept::keep(&d.join("scans"), &a.tree, 1000).unwrap();
        std::fs::remove_dir_all(d.join("in/Old")).unwrap();
        [("Films/a.mp4", 16_000), ("Films/b.mp4", 4000), ("New/n.bin", 2000), ("u.txt", 15)].iter().for_each(|x| put(x.0, x.1));
        a.tree = Scan::start(d.join("in"), Options::default()).wait().unwrap().0;
        assert!(a.answer().changed.is_none());
        let kept = crate::kept::earlier(&d.join("scans"), &rustytree_scan::saved::Head::of(&a.tree, 2000));
        a.compare = Some(Arc::new(Compare::read(&kept[0], &a.tree).unwrap()));
        a.tab = Tab::Changes;
        a.open_files.insert(0);
        a.by_change = Some(true);
        let m = a.answer();
        let rows: Vec<_> = m.rows.iter().skip(1).map(|r| (if r.files { "files".into() } else { a.tree.name(r.node).into_owned() }, r.change)).collect();
        assert_eq!(rows, [("Films".into(), 6000), ("New".into(), 2000), ("files".into(), 5), ("u.txt".into(), 5), ("t.txt".into(), 0), ("Same".into(), 0)].map(|x: (String, i64)| x));
        assert_eq!(m.rows[0].change, 5005);
        let c = m.changed.as_ref().unwrap();
        assert_eq!((c.since, c.diff, c.all, c.unread), (1000, 5005, 5, 0));
        assert_eq!(c.lines.iter().map(|l| (l.name.as_str(), l.folder.as_str(), l.what.how, l.what.diff(), l.dir)).collect::<Vec<_>>(), [
            ("a.mp4", "Films", How::Grown, 7000, false), ("Old", "", How::Gone, -3000, true), ("New", "", How::New, 2000, true), ("b.mp4", "Films", How::Shrunk, -1000, false), ("u.txt", "", How::Grown, 5, false),
        ]);
        assert_eq!(c.lines[1].around, 0);
        let on = |p: &str| c.tiles.get(&(a.tree.find(&d.join("in").join(p)).unwrap(), false)).copied();
        assert_eq!((on("Films/a.mp4"), on("Films/b.mp4"), on("Same/s.txt"), on("Films")), (Some(true), Some(false), None, None));
        // on another tab only the sum and the rows, and beside another scan nothing at all
        a.tab = Tab::Map;
        assert_eq!(a.answer().changed.map(|c| (c.lines.len(), c.diff)), Some((0, 5005)));
        a.tree = Scan::start(d.join("in"), Options::default()).wait().unwrap().0;
        assert!(a.answer().changed.is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_arrows_go_both_ways() {
        let rows: Vec<Row> = [false, false, true, false, true].into_iter().enumerate().map(|(i, files)| Row { node: i as NodeId, depth: 1, files, links: 0, pile: false, total: Total::default(), weight: 0, of: 0, change: 0 }).collect();
        let go = |at, down, first| step(&rows, at, down, first);
        assert_eq!([go(Some(0), true, 0), go(Some(1), true, 0), go(Some(3), true, 0)], [Some(1), Some(3), Some(3)]);
        assert_eq!([go(Some(3), false, 0), go(Some(1), false, 0), go(Some(0), false, 0)], [Some(1), Some(0), Some(0)]);
        // nothing marked: what is in sight, not the top of the list, and "up" as well as "down"
        for down in [true, false] {
            assert_eq!([go(None, down, 0), go(None, down, 2), go(None, down, 4), go(None, down, 99)], [Some(0), Some(3), Some(3), Some(3)]);
        }
        assert_eq!(step(&[], None, false, 0), None);
    }

    #[test]
    fn a_colour_is_as_strong_as_the_file_is_large() {
        assert_eq!((strength(1000, 1000), strength(0, 1000), strength(1, 0)), (1., 0., 1.));
        // one giant leaves the others their colours, and equal files none
        let mut sizes: Vec<u64> = (1..=100).map(|i| i * 1000).collect();
        sizes.push(1 << 40);
        let s = Scale::of(sizes);
        assert_eq!((s.at(1 << 40), s.at(0), s.at(s.0[1]), s.at(s.0[3])), (1., 0., 0.25, 0.75));
        assert!(s.at(90_000) > 0.5 && s.at(60_000) > s.at(20_000) && s.at(99_000) < 0.8);
        assert_eq!((Scale::of(vec![5; 9]).at(5), Scale::of(Vec::new()).at(0)), (0.25, 0.25));
        // the only file of a tiny folder is nothing; half of a large one is something
        assert_eq!((share(10, 10, 1_000_000), share(100, 100, 1000), share(25, 100, 1000)), (0., 1., 0.5));
        assert!(strength(500, 1000) > strength(100, 1000) && strength(2, 1000) == 0.);
    }
}
