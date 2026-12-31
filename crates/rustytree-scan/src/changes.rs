//! What grew, shrank, came and went between two scans of one folder.
//!
//! Entries belong together by their names, folder by folder ([`Pairs`]). So a folder that was renamed or moved is gone in one place and
//! new in the other; nothing is guessed. A folder that could be read in only one of the scans is left out and counted: its contents
//! neither came nor went.
//!
//! What a filter leaves out of the later scan is left out here too ([`Changes::new`] takes the totals it was made with).

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::tree::{Metric, NodeId, State, Totals, Tree};

const NONE: NodeId = NodeId::MAX;

/// Which entries of the later scan are which of the earlier one.
pub struct Pairs {
    /// By the later one's number.
    was: Vec<NodeId>,
    /// What is not there any more, with the folder of the later scan it was in. Of a folder that is gone only the folder itself.
    gone: Vec<(NodeId, NodeId)>,
    /// By their place in the later scan: folders that one of the scans could not read.
    unread: Vec<bool>,
}

impl Pairs {
    /// Looks at every name: not for the window's thread.
    pub fn new(old: &Tree, new: &Tree) -> Pairs {
        let mut p = Pairs { was: vec![NONE; new.len() as usize], gone: Vec::new(), unread: vec![false; new.places() as usize] };
        p.was[0] = 0;
        let mut open = vec![(0, 0)];
        // all folders of one depth at once
        while !open.is_empty() {
            let met: Vec<Met> = open.par_iter().map(|&(o, n)| meet(old, new, o, n)).collect();
            open.clear();
            for m in met {
                if let Some(place) = m.unread {
                    p.unread[place as usize] = true;
                }
                for (o, n) in m.same {
                    p.was[n as usize] = o;
                    if new.is_dir(n) {
                        open.push((o, n));
                    }
                }
                p.gone.extend(m.gone);
            }
        }
        p
    }

    /// The entry of the earlier scan; none for one that is new.
    pub fn was(&self, id: NodeId) -> Option<NodeId> {
        self.was.get(id as usize).copied().filter(|&o| o != NONE)
    }

    fn is_unread(&self, place: u32) -> bool {
        self.unread.get(place as usize).copied().unwrap_or(false)
    }

    pub fn memory(&self) -> usize {
        self.was.capacity() * 4 + self.gone.capacity() * 8 + self.unread.capacity()
    }
}

#[derive(Default)]
struct Met {
    same: Vec<(NodeId, NodeId)>,
    gone: Vec<(NodeId, NodeId)>,
    unread: Option<u32>,
}

fn meet(old: &Tree, new: &Tree, o: NodeId, n: NodeId) -> Met {
    let mut m = Met::default();
    if old.state(o) != Some(State::Listed) || new.state(n) != Some(State::Listed) {
        // (both could not be read: nothing is known of either, and nothing is said)
        if old.state(o) != new.state(n) {
            m.unread = new.place(n);
        }
        return m;
    }
    let mut left: HashMap<&[u8], NodeId> = old.children(o).filter(|&k| !old.is_gone(k)).map(|k| (old.name_bytes(k), k)).collect();
    let mut others = Vec::new();
    for k in new.children(n) {
        match left.get(new.name_bytes(k)) {
            Some(&was) if old.is_dir(was) == new.is_dir(k) => {
                left.remove(new.name_bytes(k));
                m.same.push((was, k));
            }
            _ => others.push(k),
        }
    }
    if !others.is_empty() && !left.is_empty() {
        // a name whose case was changed is the same one to Windows
        let mut low: HashMap<String, NodeId> = left.values().map(|&k| (old.name(k).to_lowercase(), k)).collect();
        for k in others {
            let name = new.name(k).to_lowercase();
            if let Some(&was) = low.get(&name).filter(|&&w| old.is_dir(w) == new.is_dir(k)) {
                low.remove(&name);
                left.remove(old.name_bytes(was));
                m.same.push((was, k));
            }
        }
    }
    m.gone.extend(left.into_values().map(|k| (n, k)));
    // (from a map in no order: two looks at the same scans must agree)
    m.gone.sort_unstable();
    m
}

/// More or less than before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Diff {
    pub size: i64,
    pub alloc: i64,
    pub files: i64,
}

impl Diff {
    pub fn of(self, m: Metric) -> i64 {
        match m {
            Metric::Size => self.size,
            Metric::OnDisk => self.alloc,
            Metric::Files => self.files,
        }
    }

    fn add(&mut self, o: Diff) {
        self.size = self.size.saturating_add(o.size);
        self.alloc = self.alloc.saturating_add(o.alloc);
        self.files += o.files;
    }

    fn less(self, o: Diff) -> Diff {
        Diff { size: self.size.saturating_sub(o.size), alloc: self.alloc.saturating_sub(o.alloc), files: self.files - o.files }
    }
}

fn whole(t: &Tree, id: NodeId, totals: &Totals) -> Diff {
    let t = t.total(id, totals);
    Diff { size: signed(t.size), alloc: signed(t.alloc), files: t.files as i64 }
}

fn signed(v: u64) -> i64 {
    v.min(i64::MAX as u64) as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum How {
    New,
    Grown,
    Shrunk,
    Gone,
}

/// One line of what changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub how: How,
    /// In the later scan; of something [`How::Gone`] its number in the earlier one. The first file of numbered ones that are one line.
    pub node: NodeId,
    /// So many files are one line, 0 for a line that is one thing.
    pub pile: u32,
    /// By what is measured.
    pub before: u64,
    pub now: u64,
}

impl Change {
    pub fn diff(&self) -> i64 {
        signed(self.now) - signed(self.before)
    }
}

/// What changed in one folder.
#[derive(Debug, Clone, Default)]
pub struct Said {
    /// The largest changes first, as many as were asked for.
    pub list: Vec<Change>,
    /// How many there are in all.
    pub all: usize,
    /// All of them together.
    pub diff: i64,
    /// Folders that were left out because one of the scans could not read them.
    pub unread: usize,
}

/// The two scans, and by its place every folder's difference.
pub struct Changes<'a> {
    old: &'a Tree,
    new: &'a Tree,
    pairs: &'a Pairs,
    totals: &'a Totals,
    old_totals: &'a Totals,
    folders: Vec<Diff>,
}

/// How a file changed. One that the filter leaves out did not.
fn file(old: &Tree, new: &Tree, pairs: &Pairs, totals: &Totals, id: NodeId) -> Diff {
    if new.is_gone(id) || !totals.shows(new, id) {
        return Diff::default();
    }
    whole(new, id, totals).less(pairs.was(id).map_or(Diff::default(), |o| was(old, o)))
}

/// A file as it was. (Without the filter: a file larger than 1 GB that was smaller before has grown, and not from nothing.)
fn was(old: &Tree, id: NodeId) -> Diff {
    let e = old.entry(id);
    Diff { size: signed(e.size), alloc: signed(e.alloc), files: !(old.is_extra_name(id) || old.is_link(id) || old.is_dir(id)) as i64 }
}

impl<'a> Changes<'a> {
    /// `old_totals` and `totals` are those of the same filter.
    pub fn new(old: &'a Tree, old_totals: &'a Totals, new: &'a Tree, totals: &'a Totals, pairs: &'a Pairs) -> Changes<'a> {
        let places = pairs.unread.len() as u32;
        let mut folders: Vec<Diff> = (0..places).into_par_iter().map(|p| {
            let mut d = Diff::default();
            for id in new.listed(p).unwrap_or(0..0) {
                if new.is_gone(id) {
                    // (deleted from this window: what it was is gone)
                    if let Some(o) = pairs.was(id) {
                        d.add(Diff::default().less(if old.is_dir(o) { whole(old, o, old_totals) } else { gone_file(old, o, old_totals) }));
                    }
                } else if !new.is_dir(id) {
                    d.add(file(old, new, pairs, totals, id));
                }
            }
            d
        }).collect();
        for &(folder, o) in &pairs.gone {
            let d = if old.is_dir(o) { whole(old, o, old_totals) } else { gone_file(old, o, old_totals) };
            if let Some(p) = new.place(folder) {
                folders[p as usize].add(Diff::default().less(d));
            }
        }
        // (a folder's place is behind that of the one it lies in)
        for p in (1..places).rev() {
            let id = new.node_of_place(p);
            if pairs.is_unread(p) || new.is_gone(id) {
                folders[p as usize] = Diff::default();
            }
            let d = folders[p as usize];
            if let Some(up) = new.parent(id).and_then(|u| new.place(u)) {
                folders[up as usize].add(d);
            }
        }
        Changes { old, new, pairs, totals, old_totals, folders }
    }

    pub fn of(&self, id: NodeId) -> Diff {
        match self.new.place(id) {
            Some(p) => self.folders.get(p as usize).copied().unwrap_or_default(),
            None => file(self.old, self.new, self.pairs, self.totals, id),
        }
    }

    /// What changed in `view`, the largest `most` changes by `m`. Numbered files that the totals show as one are one line.
    pub fn list(&self, view: NodeId, m: Metric, most: usize) -> Said {
        let (old, new, pairs) = (self.old, self.new, self.pairs);
        // the folders that were there before, `view` and all below it
        let (mut open, mut inside, mut unread) = (vec![view], HashSet::new(), 0);
        let mut list = Vec::new();
        let push = |list: &mut Vec<Change>, how, node, pile, before: i64, now: i64| {
            if before != now {
                list.push(Change { how, node, pile, before: before.max(0) as u64, now: now.max(0) as u64 });
            }
        };
        let had = pairs.was(view).is_some();
        while let Some(f) = open.pop().filter(|_| had) {
            inside.insert(f);
            for id in new.children(f) {
                let was_id = pairs.was(id);
                if new.is_gone(id) {
                    if let Some(o) = was_id {
                        let d = if old.is_dir(o) { whole(old, o, self.old_totals) } else { gone_file(old, o, self.old_totals) };
                        push(&mut list, How::Gone, o, 0, d.of(m), 0);
                    }
                } else if new.is_dir(id) {
                    if new.place(id).is_some_and(|p| pairs.is_unread(p)) {
                        unread += 1;
                    } else if was_id.is_some() {
                        open.push(id);
                    } else {
                        push(&mut list, How::New, id, 0, 0, whole(new, id, self.totals).of(m));
                    }
                } else if self.totals.shows(new, id) && !self.totals.piles().hides(id) {
                    let pile = self.totals.pile(id);
                    // (most files of most scans, and nothing to say of them)
                    if pile.is_none() && was_id.is_some_and(|o| was(old, o).of(m) == whole(new, id, self.totals).of(m)) {
                        continue;
                    }
                    let one = [id];
                    let files = pile.map_or(&one[..], |p| &p.files);
                    let before: Vec<Diff> = files.iter().filter_map(|&k| pairs.was(k)).map(|o| was(old, o)).collect();
                    let now: i64 = files.iter().map(|&k| whole(new, k, self.totals).of(m)).sum();
                    let sum: i64 = before.iter().map(|d| d.of(m)).sum();
                    let how = if before.is_empty() { How::New } else if now > sum { How::Grown } else { How::Shrunk };
                    push(&mut list, how, id, pile.map_or(0, |p| p.files.len() as u32), sum, now);
                }
            }
        }
        if new.place(view).is_some_and(|p| pairs.is_unread(p)) {
            unread = 1;
        }
        let gone: Vec<NodeId> = pairs.gone.iter().filter(|(f, _)| inside.contains(f)).map(|g| g.1).collect();
        // (of numbered files those that are gone are one line, also when others of them are still there)
        let mut within: HashMap<NodeId, usize> = HashMap::new();
        let piles = self.old_totals.piles().list();
        if !piles.is_empty() {
            let there: HashSet<NodeId> = gone.iter().copied().filter(|&o| !old.is_dir(o)).collect();
            if !there.is_empty() {
                within = piles.iter().enumerate().flat_map(|(i, p)| p.files.iter().filter(|f| there.contains(f)).map(move |&f| (f, i))).collect();
            }
        }
        let mut sums: HashMap<usize, Change> = HashMap::new();
        for o in gone {
            let d = if old.is_dir(o) { whole(old, o, self.old_totals) } else { gone_file(old, o, self.old_totals) }.of(m);
            match within.get(&o) {
                Some(&i) => {
                    let c = sums.entry(i).or_insert(Change { how: How::Gone, node: o, pile: 0, before: 0, now: 0 });
                    c.node = c.node.min(o);
                    c.pile += 1;
                    c.before = c.before.saturating_add(d as u64);
                }
                None => push(&mut list, How::Gone, o, 0, d, 0),
            }
        }
        list.extend(sums.into_values().filter(|c| c.before > 0));
        let all = list.len();
        let key = |c: &Change| (std::cmp::Reverse(c.diff().unsigned_abs()), c.how == How::Gone, c.node);
        if all > most && most > 0 {
            list.select_nth_unstable_by_key(most - 1, key);
        }
        list.truncate(most);
        list.sort_unstable_by_key(key);
        Said { list, all, diff: self.of(view).of(m), unread }
    }
}

/// A file that is gone, if the filter would have shown it.
fn gone_file(old: &Tree, id: NodeId, totals: &Totals) -> Diff {
    if totals.shows(old, id) { was(old, id) } else { Diff::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piles::Numbered;
    use crate::{Filter, Options, Scan};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn put(d: &Path, p: &str, n: usize) {
        let p = d.join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0; n]).unwrap();
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustytree-changes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn scan(d: &Path) -> Arc<Tree> {
        Scan::start(d, Options::default()).wait().unwrap().0
    }

    fn say(old: &Tree, new: &Tree, said: &Said) -> Vec<String> {
        said.list.iter().map(|c| {
            let t = if c.how == How::Gone { old } else { new };
            format!("{:?} {} {} {}>{}", c.how, t.path(c.node).strip_prefix(t.root()).unwrap().display(), c.pile, c.before, c.now)
        }).collect()
    }

    #[test]
    fn what_came_went_grew_and_shrank_is_told() {
        let d = folder("all");
        for (p, n) in [("Films/a.mp4", 900), ("Films/b.mp4", 500), ("Old/x/1.bin", 300), ("Old/2.bin", 100), ("Same/s.txt", 50), ("turns", 20), ("Case.TXT", 5)] {
            put(&d, p, n);
        }
        let old = scan(&d);
        put(&d, "Films/a.mp4", 1500);
        put(&d, "Films/b.mp4", 490);
        put(&d, "New/deep/n.bin", 2000);
        fs::rename(d.join("Old"), d.join("Renamed")).unwrap();
        fs::remove_file(d.join("turns")).unwrap();
        put(&d, "turns/into a folder", 30);
        fs::rename(d.join("Case.TXT"), d.join("case.txt")).unwrap();
        let new = scan(&d);
        let p = Pairs::new(&old, &new);
        let (ot, nt) = (old.totals(), new.totals());
        let c = Changes::new(&old, &ot, &new, &nt, &p);
        let said = c.list(0, Metric::Size, 100);
        assert_eq!(say(&old, &new, &said), [
            "New New 0 0>2000", "Grown Films\\a.mp4 0 900>1500", "New Renamed 0 0>400", "Gone Old 0 400>0", "New turns 0 0>30", "Gone turns 0 20>0",
            "Shrunk Films\\b.mp4 0 500>490",
        ]);
        assert_eq!((said.diff, said.all, said.unread), (nt.root().size as i64 - ot.root().size as i64, 7, 0));
        assert_eq!(said.list.iter().map(Change::diff).sum::<i64>(), said.diff);
        let id = |p: &str| new.find(&d.join(p)).unwrap();
        assert_eq!([c.of(id("Films")).size, c.of(id("Films/a.mp4")).size, c.of(id("Same")).size, c.of(id("New")).size, c.of(id("case.txt")).files], [590, 600, 0, 2000, 0]);
        // in one folder, by the number of files, only the largest
        let films = c.list(id("Films"), Metric::Size, 1);
        assert_eq!((say(&old, &new, &films), films.all, films.diff), (vec!["Grown Films\\a.mp4 0 900>1500".into()], 2, 590));
        let n = c.list(0, Metric::Files, 100);
        assert_eq!((n.diff, say(&old, &new, &n)[0].as_str()), (1, "New Renamed 0 0>2"));
        // nothing is said of what is in a folder that is new itself
        assert_eq!((c.list(id("New/deep"), Metric::Size, 9).list.len(), c.of(id("New/deep")).size), (0, 2000));
        // with a filter: only what passes, on both sides
        let f = Filter::parse("ext:bin size:>250", &|_, _, _| None);
        let (ot, nt) = (old.totals_of(&f), new.totals_of(&f));
        let c = Changes::new(&old, &ot, &new, &nt, &p);
        assert_eq!(say(&old, &new, &c.list(0, Metric::Size, 9)), ["New New 0 0>2000", "New Renamed 0 0>300", "Gone Old 0 300>0"]);
        assert_eq!(c.of(0).size, 2000);
        // a file that passes only now has grown, and not from nothing
        let f = Filter::parse("size:>1000", &|_, _, _| None);
        let (ot, nt) = (old.totals_of(&f), new.totals_of(&f));
        assert!(say(&old, &new, &Changes::new(&old, &ot, &new, &nt, &p).list(0, Metric::Size, 9)).contains(&"Grown Films\\a.mp4 0 900>1500".into()));
        // deleted from the window that shows it
        new.forget(id("Films"));
        let (ot, nt) = (old.totals(), new.totals());
        let c = Changes::new(&old, &ot, &new, &nt, &p);
        let said = c.list(0, Metric::Size, 9);
        assert!(say(&old, &new, &said).contains(&"Gone Films 0 1400>0".into()));
        assert_eq!((said.diff, said.list.iter().map(Change::diff).sum::<i64>()), (nt.root().size as i64 - ot.root().size as i64, said.diff));
        // a scan and itself
        let p = Pairs::new(&old, &old);
        let c = Changes::new(&old, &ot, &old, &ot, &p).list(0, Metric::Size, 9);
        assert_eq!((c.all, c.diff), (0, 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn numbered_files_are_one_line() {
        let d = folder("numbered");
        for i in 1..=6 {
            put(&d, &format!("sky_{i:04}.jpg"), 10);
            put(&d, &format!("sea_{i:04}.jpg"), 20);
        }
        let old = scan(&d);
        for i in 7..=9 {
            put(&d, &format!("sky_{i:04}.jpg"), 10);
        }
        for i in 1..=4 {
            fs::remove_file(d.join(format!("sea_{i:04}.jpg"))).unwrap();
            put(&d, &format!("sun_{i:04}.jpg"), 5);
        }
        let new = scan(&d);
        let with = |t: &Tree| {
            let (mut totals, mut n) = (t.totals(), Numbered::default());
            n.read(t);
            let p = n.piles(t, &totals);
            totals.show_as_one(p);
            totals
        };
        let (ot, nt, p) = (with(&old), with(&new), Pairs::new(&old, &new));
        let said = Changes::new(&old, &ot, &new, &nt, &p).list(0, Metric::Size, 9);
        assert_eq!(say(&old, &new, &said), ["Gone sea_0001.jpg 4 80>0", "Grown sky_0001.jpg 9 60>90", "New sun_0001.jpg 4 0>20"]);
        assert_eq!((said.diff, said.all), (-30, 3));
        fs::remove_dir_all(&d).unwrap();
    }

    /// A folder that could be read only once neither came nor went, and the folders around it do not change by it.
    #[test]
    fn a_folder_that_was_not_read_is_left_out() {
        use crate::tree::{DIR, Entry, Worker};
        let make = |state, size| {
            let t = Tree::new(Path::new(r"X:\"));
            let mut w = Worker::default();
            let mut e = |name: &str, size, flags| Entry { size, alloc: size, flags, len: name.len() as u16, name: t.names.push(&mut w.names, name.as_bytes()).unwrap(), ..Default::default() };
            let (list, inside) = ([e("f", size, 0), e("locked", 0, DIR)], [e("big", 1 << 30, 0)]);
            t.add_listing(&mut w, 0, &list, State::Listed).unwrap();
            t.add_listing(&mut w, 1, if state == State::Listed { &inside } else { &[] }, state).unwrap();
            t
        };
        for (a, b) in [(State::Denied, State::Listed), (State::Listed, State::Denied), (State::Offline, State::Listed)] {
            let (old, new) = (make(a, 10), make(b, 15));
            let (ot, nt, p) = (old.totals(), new.totals(), Pairs::new(&old, &new));
            let said = Changes::new(&old, &ot, &new, &nt, &p).list(0, Metric::Size, 9);
            assert_eq!((said.diff, said.all, said.unread), (5, 1, 1), "{a:?} {b:?}");
        }
        let (old, new) = (make(State::Denied, 1), make(State::Denied, 1));
        let (ot, nt, p) = (old.totals(), new.totals(), Pairs::new(&old, &new));
        assert_eq!(Changes::new(&old, &ot, &new, &nt, &p).list(0, Metric::Size, 9).unread, 0);
    }
}
