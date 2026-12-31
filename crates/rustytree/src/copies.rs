//! The files with the same content that a search found: which of them are marked to go, and moving those to the Recycle Bin. Nothing is
//! marked to begin with, and one copy of every file stays: the last one cannot be marked, and before each move it is looked whether a
//! copy that stays is still there as it was read.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use rustytree_scan::dupes::{self, Copy, Found, Frame, Group, Memory, Running, Whose};
use rustytree_scan::{FileId, NodeId, Totals, Tree, frames};

use crate::folders::{Sought, Things};
use crate::lang::say;
use crate::older::Ticked;
use crate::queue::Lock;
use crate::recycle::{self, Asked, Checked, No};

pub enum State {
    /// Not searched yet, or stopped before anything was found.
    Before,
    Searching(Running, Instant),
    Done(Found),
}

/// The parts of programs, which a search only counts.
pub enum Parts {
    Unread,
    Searching(Running),
    /// Their groups stand behind the user's.
    Read,
}

/// A line of the list: a group's heading, or one of its files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Line {
    Head(usize),
    File(usize, usize),
}

/// Files on their way to the bin.
#[derive(Default)]
pub struct Moving {
    stop: AtomicBool,
    done: AtomicU64,
    /// How much of it that was.
    sent: AtomicU64,
    pub all: u64,
    /// What moves, where it is a single thing.
    pub name: Option<String>,
    /// How much all of it is.
    pub size: u64,
    since: OnceLock<Instant>,
    /// Those that went and are still in the window.
    gone: Mutex<Vec<NodeId>>,
}

impl Moving {
    pub fn of(all: u64) -> Moving {
        Moving { all, ..Default::default() }
    }

    pub fn sized(self, size: u64) -> Moving {
        Moving { size, ..self }
    }

    pub fn named(self, name: Option<String>) -> Moving {
        Moving { name, ..self }
    }

    /// Until then it waits for those before it.
    pub fn begin(&self) {
        _ = self.since.set(Instant::now());
    }

    pub fn seconds(&self) -> u64 {
        self.since.get().map_or(0, |s| s.elapsed().as_secs())
    }

    /// How long the rest takes at the pace so far; `None` while that says nothing yet.
    pub fn left(&self) -> Option<Duration> {
        time_left(self.since.get()?.elapsed(), self.done(), self.all)
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    pub fn done(&self) -> u64 {
        self.done.load(Relaxed)
    }

    /// How much went so far.
    pub fn sent(&self) -> u64 {
        self.sent.load(Relaxed)
    }

    fn went(&self, n: NodeId) {
        self.gone.lock().unwrap_or_else(|e| e.into_inner()).push(n);
    }

    /// Those that went since it was asked last.
    pub fn take_gone(&self) -> Vec<NodeId> {
        std::mem::take(&mut *self.gone.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// By the number of things, for in the bin a large file goes as fast as a small one.
fn time_left(gone: Duration, done: u64, all: u64) -> Option<Duration> {
    (done >= 5 && gone >= Duration::from_secs(3) && all > done).then(|| gone.mul_f64((all - done) as f64 / done as f64))
}

/// What the groups listed come to: added up once and not for every picture of the window, for there may be a hundred thousand of them.
#[derive(Default)]
pub struct Sums {
    /// The user's groups, and what could be freed in them.
    pub groups: u64,
    pub wasted: u64,
    /// The marked files, and what is free without them.
    pub marked: (u64, u64),
    /// How many are marked in the groups that have any.
    by_group: HashMap<usize, usize>,
    /// The files that stand out on the map: the marked ones, else all of the list.
    on_map: Option<Rc<HashSet<NodeId>>>,
    programs: Option<(u64, u64)>,
    /// `None` with nothing in the field over the list.
    pub sought: Option<Sought>,
}

pub struct Copies {
    pub state: State,
    /// The folder searched.
    pub folder: NodeId,
    /// The smallest file it looked at, and the smallest that is listed.
    min: u64,
    floor: u64,
    /// What the searches in this scan have read.
    memory: Arc<Memory>,
    /// What was marked before this search: it is again, where it is still found.
    marked_before: HashSet<NodeId>,
    pub parts: Parts,
    /// They are listed. Folded again they are neither marked nor moved.
    pub parts_open: bool,
    /// How many of the groups found are the user's.
    own: usize,
    marks: HashSet<NodeId>,
    /// Those marked one by one, by which came first; and so many were.
    by_hand: HashMap<NodeId, u64>,
    presses: u64,
    /// The one of each group that stays, as last asked for.
    pub stay: Stay,
    /// For each group whether it is listed: with a filter those with a file that passes, whole, for what a copy is shows only beside the
    /// others. What is not listed is neither marked nor moved.
    listed: Vec<bool>,
    /// For each group whether its files are listed under it.
    open: Vec<bool>,
    pub lines: Vec<Line>,
    /// The group of every file listed.
    group_of: HashMap<NodeId, usize>,
    /// Another one whenever the list is.
    stamp: u64,
    places: RefCell<HashMap<usize, Rc<Vec<String>>>>,
    names: RefCell<HashMap<usize, (String, usize)>>,
    /// Forgotten whenever the list or a mark changes.
    sums: RefCell<Option<Rc<Sums>>>,
    /// Another one whenever the map has other colours for them: with the groups, what is marked, and what no button marks.
    tint: RefCell<Option<Rc<()>>>,
    /// What came of the last action.
    pub note: Option<String>,
    /// Copies of this search went to the bin.
    pub moved: bool,
    /// What is on its way to the bin: it has no mark and gets none, and it is none of the copies that stay.
    lock: Rc<Lock>,
    /// What the field over the list found, by the first entry of a copy; `None` with nothing in the field. It is about the lines alone:
    /// what is marked stays so, listed or not.
    hits: Option<Rc<HashSet<NodeId>>>,
    /// In the folders where no button marks anything.
    spared: Rc<HashSet<NodeId>>,
}

/// What a search found and what was chosen in it, to find it again after another scan.
pub struct FoundNow {
    found: Found,
    folder: NodeId,
    min: u64,
    floor: u64,
    own: usize,
    /// The parts of programs were read, and are listed.
    parts: (bool, bool),
    open: Vec<bool>,
    marks: HashSet<NodeId>,
    stay: Stay,
}

/// The same with the place of every file.
pub struct Noted {
    was: FoundNow,
    folder: PathBuf,
    files: HashMap<NodeId, (PathBuf, String)>,
}

impl FoundNow {
    /// Not on the interface thread.
    pub fn write_down(self, tree: &Tree) -> Noted {
        let mut folders: HashMap<NodeId, PathBuf> = HashMap::new();
        let files = self.found.groups.iter().flat_map(|g| &g.files).flat_map(|c| std::iter::once(c.node).chain(c.nodes())).filter_map(|n| {
            let up = tree.parent(n)?;
            Some((n, (folders.entry(up).or_insert_with(|| tree.path(up)).clone(), tree.name(n).into_owned())))
        }).collect();
        Noted { folder: tree.path(self.folder), files, was: self }
    }
}

impl Noted {
    /// Looks for it in another scan. A file is the same when it has the size, the time and, where the scan knows it, the id it was read
    /// with; right before a move each one is looked at anyway. Not on the interface thread.
    pub fn find(&self, tree: &Tree) -> Option<FoundNow> {
        let folder = tree.find(&self.folder)?;
        let mut folders: HashMap<&PathBuf, HashMap<String, NodeId>> = HashMap::new();
        let totals = Totals::default();
        let mut find = |n: NodeId, id: FileId, size: u64, written: u64| {
            let (up, name) = self.files.get(&n)?;
            let names = folders.entry(up).or_insert_with(|| tree.find(up).map(|f| tree.children(f).map(|c| (tree.name(c).into_owned(), c)).collect()).unwrap_or_default());
            let now = *names.get(name)?;
            let total = tree.total(now, &totals);
            let same = !tree.is_dir(now) && !tree.is_gone(now) && total.size == size && is_time(total.mtime, written) && tree.file_id(now).is_none_or(|i| i == id);
            same.then_some(now)
        };
        let mut nodes: HashMap<NodeId, NodeId> = HashMap::new();
        let mut was = self.was.found.clone();
        let (mut own, mut open) = (0, Vec::new());
        let mut groups = Vec::new();
        for (at, mut g) in std::mem::take(&mut was.groups).into_iter().enumerate() {
            g.files = g.files.into_iter().filter_map(|c| {
                let frames = c.frames.iter().map(|f| Some(Frame { node: find(f.node, f.id, f.size, f.written)?, ..f.clone() })).collect::<Option<Vec<_>>>()?;
                let node = if frames.is_empty() { find(c.node, c.id, g.size, c.written)? } else { frames[0].node };
                nodes.insert(c.node, node);
                Some(Copy { node, frames: frames.into(), ..c })
            }).collect();
            // (alone it is no copy any more)
            if g.files.len() > 1 {
                own += usize::from(at < self.was.own);
                open.push(self.was.open.get(at) == Some(&true));
                groups.push(g);
            }
        }
        was.groups = groups;
        let marks = self.was.marks.iter().filter_map(|n| nodes.get(n).copied()).collect();
        Some(FoundNow { found: was, folder, own, open, marks, ..self.was })
    }
}

/// Whether the scan's time of a file (in seconds, as far as it is kept) is that of the FILETIME it was read with.
fn is_time(scanned: u32, written: u64) -> bool {
    scanned == 0 || scanned == rustytree_scan::unix(written as i64)
}

impl Default for Copies {
    fn default() -> Self {
        Copies { state: State::Before, folder: 0, min: 0, floor: 0, memory: Arc::default(), marked_before: HashSet::new(), parts: Parts::Unread, parts_open: false, own: 0, marks: HashSet::new(), by_hand: HashMap::new(), presses: 0, stay: Stay::default(), listed: Vec::new(), open: Vec::new(), lines: Vec::new(), group_of: HashMap::new(), stamp: 0, places: RefCell::default(), names: RefCell::default(), sums: RefCell::default(), tint: RefCell::default(), note: None, moved: false, lock: Rc::default(), hits: None, spared: Rc::default() }
    }
}

/// Where the files of a group lie, in words that show how they differ: what all of the paths begin with is left out.
fn apart(folders: &[Vec<String>], root: &str) -> Vec<String> {
    let first = folders.first().map_or(&[][..], |f| &f[..]);
    let common = folders.iter().map(|f| f.iter().zip(first).take_while(|(a, b)| a == b).count()).min().unwrap_or(0);
    folders.iter().map(|f| {
        // (one that lies where the paths part has the name of that folder)
        let from = if f.len() == common { common.saturating_sub(1) } else { common };
        match f[from..].join("\\") {
            s if s.is_empty() => root.to_string(),
            s => s,
        }
    }).collect()
}

/// Whether it is marked. (A frame stays, also where the mark is that of its whole sequence.)
fn has_mark(marks: &HashSet<NodeId>, c: &Copy) -> bool {
    !c.in_run && marks.contains(&c.node)
}

fn is_going(lock: &Lock, c: &Copy) -> bool {
    !lock.is_empty() && c.nodes().any(|n| lock.has(n))
}

/// Whether this one may be marked: nobody needs it where it is, it is not on its way already, and another copy stays unmarked.
fn may_mark(g: &Group, marks: &HashSet<NodeId>, lock: &Lock, c: &Copy) -> bool {
    !c.stays() && !is_going(lock, c) && g.files.iter().any(|o| o.node != c.node && !has_mark(marks, o) && !is_going(lock, o))
}

/// Which copy of a file stays.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stay {
    /// The one the others were most likely made of: a copy is younger than what it was copied from, and what a browser fetched is there to be
    /// put somewhere else.
    #[default]
    Original,
    /// By when they were last written to.
    Newest,
    Oldest,
}

impl Stay {
    /// The one of these that stays; of two alike the first.
    fn of<'a>(self, copies: impl DoubleEndedIterator<Item = &'a Copy>) -> Option<&'a Copy> {
        match self {
            Stay::Original => copies.min_by_key(|c| (c.fetched, c.made, c.written)),
            Stay::Newest => copies.rev().max_by_key(|c| c.written),
            Stay::Oldest => copies.min_by_key(|c| c.written),
        }
    }

    /// Puts the one that [`of`](Self::of) takes behind all others, before it the one it would take without that, and so on.
    fn sort_last(self, copies: &mut [&Copy]) {
        copies.reverse();
        match self {
            Stay::Original => copies.sort_by_key(|c| std::cmp::Reverse((c.fetched, c.made, c.written))),
            Stay::Newest => copies.sort_by_key(|c| c.written),
            Stay::Oldest => copies.sort_by_key(|c| std::cmp::Reverse(c.written)),
        }
    }
}

/// The copies to go when one of the user's own stays: the one that `stay` says, or one with other names, which would free nothing, or a
/// frame of a sequence. A
/// copy that Windows or a program needs does not count as that one: it lies where it can be cleaned away without a word. And what is part
/// of a program does not go this way at all: every program needs its own. (While some are `marked` it is one of the others that stays.)
/// What lies in a folder that is `spared` stays as well, and the one that stays anyway is none the less there.
fn all_but_one(g: &Group, stay: Stay, lock: &Lock, spared: &HashSet<NodeId>, marked: impl Fn(&Copy) -> bool) -> Vec<NodeId> {
    // (what is on its way already is as good as gone)
    let there = |c: &&Copy| !is_going(lock, c);
    let going: Vec<&Copy> = g.files.iter().filter(there).filter(|c| c.frees() && !c.part).collect();
    let stays = match stay {
        _ if g.files.iter().filter(there).any(|c| c.is_first_to_stay() && !c.part) => None,
        _ => stay.of(going.iter().copied().filter(|c| !marked(c))).or_else(|| stay.of(going.iter().copied())),
    };
    let stays = stays.map(|c| c.node);
    going.iter().map(|c| c.node).filter(|n| Some(*n) != stays && !spared.contains(n)).collect()
}

impl Copies {
    /// Forgets the search.
    pub fn reset(&mut self) {
        *self = Copies { stamp: self.stamp + 1, ..Default::default() };
    }

    /// All copies found, for whoever looks where they lie.
    pub fn things(&self) -> Things {
        self.found().into_iter().flat_map(|f| &f.groups).flat_map(|g| &g.files).map(|c| (c.node, vec![c.node])).collect()
    }

    /// Lists only the groups with one of these in them. No mark comes or goes with it.
    pub fn narrow(&mut self, hits: Option<Rc<HashSet<NodeId>>>) {
        self.hits = hits;
        // (the map goes on to show all of them)
        let tint = self.tint.take();
        self.lay();
        self.tint = RefCell::new(tint);
    }

    /// Everything is added up anew when it is asked for.
    fn changed(&self) {
        self.sums.take();
        self.tint.take();
    }

    /// As long as it is the same one the map needs no other colours.
    pub fn tint(&self) -> Rc<()> {
        self.tint.borrow_mut().get_or_insert_default().clone()
    }

    /// In these no button marks anything. What is marked in them was marked by hand and stays so.
    pub fn spare(&mut self, spared: HashSet<NodeId>) {
        self.spared = Rc::new(spared);
        self.changed();
    }

    /// Somebody has just said that nothing is to be marked there.
    pub fn unmark_spared(&mut self) {
        let spared = self.spared.clone();
        self.marks.retain(|n| !spared.contains(n));
        self.by_hand.retain(|n, _| !spared.contains(n));
        self.changed();
    }

    pub fn is_spared(&self, c: &Copy) -> bool {
        self.spared.contains(&c.node)
    }

    fn is_hit(&self, c: &Copy) -> bool {
        self.hits.as_ref().is_none_or(|h| h.contains(&c.node))
    }

    /// The groups in the list.
    fn shown(&self) -> impl Iterator<Item = (usize, &Group)> {
        self.groups().filter(|(_, g)| g.files.iter().any(|c| self.is_hit(c)))
    }

    /// Of a group what was found and may go, as long as one copy stays: when all of them were found the one that the last button keeps.
    fn found_to_mark(&self, g: &Group) -> Vec<NodeId> {
        let mut of: Vec<&Copy> = g.files.iter().filter(|c| self.is_hit(c) && c.frees() && !c.part && !self.is_spared(c) && !self.is_marked(c)).collect();
        // (the last of them is the one that stays, of two alike the first, as with the button)
        self.stay.sort_last(&mut of);
        let mut marks: HashSet<NodeId> = g.files.iter().filter(|c| self.is_marked(c)).map(|c| c.node).collect();
        of.into_iter().filter(|c| may_mark(g, &marks, &self.lock, c) && marks.insert(c.node)).map(|c| c.node).collect()
    }

    pub fn mark_found(&mut self) {
        let these: Vec<NodeId> = self.shown().flat_map(|(_, g)| self.found_to_mark(g)).collect();
        self.marks.extend(these);
        self.changed();
    }

    pub fn unmark_found(&mut self) {
        let these: Vec<NodeId> = self.shown().flat_map(|(_, g)| &g.files).filter(|c| self.is_hit(c)).map(|c| c.node).collect();
        these.iter().for_each(|n| _ = (self.marks.remove(n), self.by_hand.remove(n)));
        self.changed();
    }

    fn sought(&self, marked: u64) -> Option<Sought> {
        self.hits.as_ref()?;
        let shown: Vec<&Group> = self.shown().map(|x| x.1).collect();
        let seen: u64 = shown.iter().flat_map(|g| &g.files).filter(|c| self.is_marked(c)).map(|c| c.count()).sum();
        Some(Sought {
            groups: (shown.len(), self.groups().count()),
            hidden: marked.saturating_sub(seen),
            marks: shown.iter().any(|g| !self.found_to_mark(g).is_empty()),
            unmarks: shown.iter().flat_map(|g| &g.files).any(|c| self.is_hit(c) && self.is_marked(c)),
        })
    }

    /// These are on their way to the bin, or not any more.
    pub fn lock(&mut self, lock: Rc<Lock>) {
        self.lock = lock;
        if !self.lock.is_empty() {
            let going: Vec<NodeId> = self.found().into_iter().flat_map(|f| &f.groups).flat_map(|g| &g.files).filter(|c| self.is_going(c)).map(|c| c.node).collect();
            going.iter().for_each(|n| _ = (self.marks.remove(n), self.by_hand.remove(n)));
        }
        self.changed();
    }

    pub fn is_going(&self, c: &Copy) -> bool {
        is_going(&self.lock, c)
    }

    /// Whether one of a group is on its way.
    pub fn some_go(&self, group: usize) -> bool {
        !self.lock.is_empty() && self.found().and_then(|f| f.groups.get(group)).is_some_and(|g| g.files.iter().any(|c| self.is_going(c)))
    }

    /// Marks these again, as far as one copy still stays: they did not go.
    pub fn mark_these(&mut self, nodes: &HashSet<NodeId>) {
        let again: Vec<(usize, usize)> = self.groups().flat_map(|(g, x)| x.files.iter().enumerate().filter(|(_, c)| c.nodes().any(|n| nodes.contains(&n))).map(move |(i, _)| (g, i))).collect();
        for (g, i) in again {
            self.set(g, i, true);
        }
    }

    /// Another scan is on the screen, where the same number is another file.
    pub fn forget_what_was_read(&mut self) {
        (self.memory, self.marked_before) = (Arc::default(), HashSet::new());
    }

    /// `afresh`: what was read in this scan is read again.
    pub fn search(&mut self, tree: Arc<Tree>, folder: NodeId, min: u64, afresh: bool) {
        let memory = if afresh { Arc::default() } else { self.memory.clone() };
        let marked_before = if self.found().is_some() { std::mem::take(&mut self.marks) } else { std::mem::take(&mut self.marked_before) };
        let run = Running::start(tree, folder, min, Whose::Own, |p| recycle::kept(p).is_some(), recycle::is_fetched, memory.clone());
        *self = Copies { state: State::Searching(run, Instant::now()), folder, min, floor: min, memory, marked_before, stay: self.stay, stamp: self.stamp + 1, lock: self.lock.clone(), ..Default::default() };
    }

    /// What was found, for [`take_back`](Self::take_back); `None` before a search and while one runs.
    pub fn found_now(&self) -> Option<FoundNow> {
        let State::Done(found) = &self.state else { return None };
        let parts = matches!(self.parts, Parts::Read);
        let mut found = found.clone();
        if !parts {
            found.groups.truncate(self.own);
        }
        Some(FoundNow { found, folder: self.folder, min: self.min, floor: self.floor, own: self.own, parts: (parts, parts && self.parts_open), open: self.open.clone(), marks: self.marks.clone(), stay: self.stay })
    }

    pub fn take_back(&mut self, b: FoundNow) {
        let marks = b.marks;
        let parts = if b.parts.0 { Parts::Read } else { Parts::Unread };
        *self = Copies { listed: b.found.groups.iter().map(|g| g.size >= b.floor).collect(), state: State::Done(b.found), folder: b.folder, min: b.min, floor: b.floor, own: b.own, open: b.open, parts, parts_open: b.parts.1, stay: b.stay, stamp: self.stamp + 1, lock: self.lock.clone(), ..Default::default() };
        // (one by one: a group of which only marked ones are left keeps one)
        let again: Vec<(usize, usize)> = self.groups().flat_map(|(g, x)| x.files.iter().enumerate().filter(|(_, c)| marks.contains(&c.node)).map(move |(i, _)| (g, i))).collect();
        for (g, i) in again {
            self.set(g, i, true);
        }
        self.note = Some(say("Found before this scan. Search again for new files.").into());
        self.lay();
    }

    /// Where to search: a changed size is about the folder searched, and a new search about the one shown.
    pub fn folder_or(&self, shown: NodeId, afresh: bool) -> NodeId {
        if afresh || matches!(self.state, State::Before) { shown } else { self.folder }
    }

    /// Lists only files of this size and more. True when smaller ones than those looked at are asked for: then it takes another search.
    pub fn list_from(&mut self, floor: u64) -> bool {
        if matches!(self.state, State::Before) {
            return false;
        }
        self.floor = floor;
        floor < self.min
    }

    /// Takes what the search found when it has ended. True when none is running.
    pub fn look(&mut self) -> bool {
        let State::Searching(r, _) = &self.state else { return true };
        let Some(f) = r.take() else { return false };
        self.take(f);
        true
    }

    fn take(&mut self, f: Found) {
        self.listed = f.groups.iter().map(|g| g.size >= self.floor).collect();
        self.open = vec![false; f.groups.len()];
        self.own = f.groups.len();
        self.state = if f.cancelled && f.groups.is_empty() { State::Before } else { State::Done(f) };
        let before = std::mem::take(&mut self.marked_before);
        let again: Vec<(usize, usize)> = self.groups().flat_map(|(g, x)| x.files.iter().enumerate().filter(|(_, c)| before.contains(&c.node)).map(move |(i, _)| (g, i))).collect();
        for (g, i) in again {
            self.set(g, i, true);
        }
        self.lay();
    }

    /// Lists the parts of programs, or folds them again. True when they have to be read first.
    pub fn toggle_parts(&mut self, tree: Arc<Tree>) -> bool {
        self.parts_open = !self.parts_open;
        if !self.parts_open {
            // (one that is still running is stopped)
            if matches!(self.parts, Parts::Searching(_)) {
                self.parts = Parts::Unread;
            }
            self.keep_marks();
        }
        let begins = self.parts_open && matches!(self.parts, Parts::Unread);
        if begins {
            self.parts = Parts::Searching(Running::start(tree, self.folder, self.min, Whose::Parts, |p| recycle::kept(p).is_some(), recycle::is_fetched, self.memory.clone()));
        }
        self.lay();
        begins
    }

    /// Takes what that search found when it has ended. True when none is running.
    pub fn look_at_parts(&mut self) -> bool {
        let Parts::Searching(r) = &self.parts else { return true };
        let Some(f) = r.take() else { return false };
        self.take_parts(f);
        true
    }

    fn take_parts(&mut self, f: Found) {
        let State::Done(all) = &mut self.state else { return };
        if f.cancelled {
            (self.parts, self.parts_open) = (Parts::Unread, false);
        } else {
            self.parts = Parts::Read;
            self.listed.extend(f.groups.iter().map(|g| g.size >= self.floor));
            self.open.extend(f.groups.iter().map(|_| false));
            all.skipped += f.skipped;
            all.groups.extend(f.groups);
        }
        self.lay();
    }

    pub fn sums(&self) -> Rc<Sums> {
        self.sums.borrow_mut().get_or_insert_with(|| {
            let (groups, wasted) = self.own_groups().fold((0, 0), |a, g| (a.0 + 1, a.1 + g.wasted()));
            let mut s = Sums { groups, wasted, programs: self.add_programs(), ..Default::default() };
            for (i, g) in self.groups().filter(|_| !self.marks.is_empty()) {
                for c in g.files.iter().filter(|c| self.is_marked(c)) {
                    s.marked.0 += c.count();
                    s.marked.1 += if c.frees() { g.size } else { 0 };
                    *s.by_group.entry(i).or_default() += 1;
                }
            }
            // (on the map also those on their way)
            let all = s.marked.0 == 0 && self.lock.is_empty();
            let on_map: HashSet<NodeId> = self.groups().flat_map(|(_, g)| &g.files).filter(|c| all || self.is_marked(c) || self.is_going(c)).flat_map(Copy::nodes).collect();
            s.on_map = (!on_map.is_empty()).then(|| Rc::new(on_map));
            s.sought = self.sought(s.marked.0);
            Rc::new(s)
        }).clone()
    }

    /// How many parts of programs may be copies, and what they take; once they were read, those that are. `None`: nothing to say of them.
    pub fn of_programs(&self) -> Option<(u64, u64)> {
        self.sums().programs
    }

    fn add_programs(&self) -> Option<(u64, u64)> {
        let f = self.found()?;
        let is_read = matches!(self.parts, Parts::Read);
        let read = || f.groups.iter().skip(self.own).filter(|g| g.size >= self.floor).fold((0, 0), |a, g| (a.0 + g.files.len() as u64, a.1 + g.files.len() as u64 * g.size));
        let unread = || match self.floor > self.min {
            true => f.part_sizes.iter().filter(|&&s| s >= self.floor).fold((0, 0), |a, s| (a.0 + 1, a.1 + s)),
            false => f.parts,
        };
        Some(if is_read { read() } else { unread() }).filter(|p| is_read || p.0 > 0)
    }

    /// The line at which they begin.
    pub fn first_part(&self) -> Option<usize> {
        self.lines.iter().position(|l| matches!(l, Line::Head(g) if *g >= self.own))
    }

    /// The files that stand out on the map, those of a sequence too: the marked ones, and while there are none all of the list.
    /// `None` before the search and when it found nothing.
    pub fn on_map(&self) -> Option<Rc<HashSet<NodeId>>> {
        self.sums().on_map.clone()
    }

    fn keep_marks(&mut self) {
        let left: HashSet<NodeId> = self.groups().flat_map(|(_, g)| &g.files).filter(|c| !c.stays()).map(|c| c.node).collect();
        self.marks.retain(|n| left.contains(n));
        self.changed();
    }

    /// Lists only the groups with a file that `passes`, and of the size asked for.
    pub fn sift(&mut self, passes: impl Fn(NodeId) -> bool) {
        let State::Done(f) = &self.state else { return };
        let listed: Vec<bool> = f.groups.iter().map(|g| g.size >= self.floor && g.files.iter().any(|c| c.nodes().any(&passes))).collect();
        // (asked for with every new picture of the map)
        if listed == self.listed {
            return;
        }
        self.listed = listed;
        self.keep_marks();
        self.lay();
    }

    /// The groups listed, by their numbers in what was found.
    pub fn groups(&self) -> impl Iterator<Item = (usize, &Group)> {
        self.found().into_iter().flat_map(|f| f.groups.iter().enumerate()).filter(|(i, _)| self.listed.get(*i) == Some(&true) && (*i < self.own || self.parts_open))
    }

    /// Those of the user.
    pub fn own_groups(&self) -> impl Iterator<Item = &Group> {
        self.groups().filter(|(i, _)| *i < self.own).map(|(_, g)| g)
    }

    /// Whether the search found any of the user's, listed or not.
    pub fn has_own(&self) -> bool {
        self.own > 0
    }

    fn lay(&mut self) {
        let files = |g: usize, x: &Group| if self.is_open(g) { x.files.len() } else { 0 };
        self.lines = self.shown().flat_map(|(g, x)| std::iter::once(Line::Head(g)).chain((0..files(g, x)).map(move |i| Line::File(g, i)))).collect();
        // (a frame may be in the group of its sequence and in one of its own: the sequence says more)
        let (runs, files): (Vec<_>, Vec<_>) = self.groups().flat_map(|(g, x)| x.files.iter().map(move |c| (c, g))).partition(|(c, _)| !c.frames.is_empty());
        self.group_of = files.into_iter().chain(runs).flat_map(|(c, g)| c.nodes().map(move |n| (n, g))).collect();
        self.places.take();
        self.names.take();
        self.changed();
        self.stamp += 1;
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn is_open(&self, group: usize) -> bool {
        self.open.get(group) == Some(&true)
    }

    pub fn open(&mut self, group: usize, on: bool) {
        if self.is_open(group) != on && let Some(o) = self.open.get_mut(group) {
            *o = on;
            self.lay();
        }
    }

    pub fn group_of(&self, n: NodeId) -> Option<usize> {
        self.group_of.get(&n).copied()
    }

    /// Opens the group of a file, and says at which line the file stands.
    pub fn show(&mut self, n: NodeId) -> Option<usize> {
        let g = self.group_of(n)?;
        self.open(g, true);
        let i = self.found()?.groups.get(g)?.files.iter().position(|c| c.nodes().any(|x| x == n))?;
        self.lines.iter().position(|l| *l == Line::File(g, i))
    }

    /// What a group is called: the shortest of its files' names (`film.mp4`, and not `film (1).mp4`).
    pub fn name(&self, tree: &Tree, group: usize) -> String {
        self.named(tree, group).0
    }

    /// How many different names its files have.
    pub fn names_in(&self, tree: &Tree, group: usize) -> usize {
        self.named(tree, group).1
    }

    fn named(&self, tree: &Tree, group: usize) -> (String, usize) {
        self.names.borrow_mut().entry(group).or_insert_with(|| {
            let names: Vec<String> = self.found().and_then(|f| f.groups.get(group)).into_iter().flat_map(|g| &g.files).map(|c| name_of(tree, c)).collect();
            (names.iter().min_by_key(|n| n.chars().count()).cloned().unwrap_or_default(), names.iter().collect::<HashSet<_>>().len())
        }).clone()
    }

    /// Where a file of a group lies, seen beside the others.
    pub fn place(&self, tree: &Tree, group: usize, file: usize) -> String {
        let all = self.places.borrow_mut().entry(group).or_insert_with(|| {
            let folder = |n| tree.parent(n).map(|p| tree.path(p)).map(|p| p.strip_prefix(tree.root()).unwrap_or(&p).iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
            let folders: Vec<Vec<String>> = self.found().and_then(|f| f.groups.get(group)).into_iter().flat_map(|g| &g.files).map(|c| folder(c.node)).collect();
            let root = tree.root().file_name().unwrap_or(tree.root().as_os_str()).to_string_lossy();
            Rc::new(apart(&folders, &root))
        }).clone();
        all.get(file).cloned().unwrap_or_default()
    }

    /// How many files of a group are marked.
    pub fn marked_in(&self, group: usize) -> usize {
        self.sums().by_group.get(&group).copied().unwrap_or(0)
    }

    pub fn found(&self) -> Option<&Found> {
        if let State::Done(f) = &self.state { Some(f) } else { None }
    }

    pub fn is_marked(&self, c: &Copy) -> bool {
        has_mark(&self.marks, c)
    }

    /// [`toggle`](Self::toggle) to a state.
    pub fn set(&mut self, group: usize, file: usize, on: bool) -> bool {
        let Some(c) = self.found().and_then(|f| f.groups.get(group)?.files.get(file)) else { return true };
        c.stays() || self.is_marked(c) == on || self.toggle(group, file)
    }

    /// Takes the mark off the copy this file is, or is a part of.
    pub fn unmark(&mut self, n: NodeId) {
        let at = self.group_of(n).and_then(|g| Some((g, self.found()?.groups.get(g)?.files.iter().position(|c| c.nodes().any(|x| x == n))?)));
        if let Some((g, i)) = at {
            self.set(g, i, false);
        }
    }

    /// Marks a file or takes its mark off. False when it is the last copy, which stays.
    pub fn toggle(&mut self, group: usize, file: usize) -> bool {
        let Some(g) = self.found().and_then(|f| f.groups.get(group)) else { return true };
        let Some(c) = g.files.get(file) else { return true };
        let (n, may, on) = (c.node, may_mark(g, &self.marks, &self.lock, c), has_mark(&self.marks, c));
        self.changed();
        if on { self.marks.remove(&n) } else { may && self.mark(n) }
    }

    fn mark(&mut self, n: NodeId) -> bool {
        self.presses += 1;
        self.by_hand.insert(n, self.presses);
        self.marks.insert(n)
    }

    /// Marks a file whose box was pressed. When all its other copies are marked it changes places with the one marked last, which stays
    /// instead: so one of them always does.
    pub fn press(&mut self, group: usize, file: usize) {
        if self.set(group, file, true) || self.found().and_then(|f| f.groups.get(group)?.files.get(file)).is_some_and(|c| self.is_going(c)) {
            return;
        }
        let Some(g) = self.found().and_then(|f| f.groups.get(group)) else { return };
        let marked = || g.files.iter().filter(|c| self.is_marked(c));
        // (a button marks them all at once: then the one it would have kept next)
        let last = marked().filter_map(|c| Some((*self.by_hand.get(&c.node)?, c.node))).max().map(|x| x.1);
        let last = last.or_else(|| self.stay.of(g.files.iter().filter(|c| self.is_marked(c))).map(|c| c.node));
        let (Some(last), Some(n)) = (last, g.files.get(file).map(|c| c.node)) else { return };
        self.marks.remove(&last);
        self.mark(n);
        self.changed();
    }

    /// What the box of a group marks.
    fn all_in(&self, group: usize) -> Vec<NodeId> {
        self.found().and_then(|f| f.groups.get(group)).map_or_else(Vec::new, |g| all_but_one(g, self.stay, &self.lock, &self.spared, |_| false))
    }

    /// The copies of a group that are not the one that stays: what could go beside what is marked in it, and what is on its way.
    pub fn leaves(&self, group: usize) -> Vec<NodeId> {
        let going = self.found().and_then(|f| f.groups.get(group)).into_iter().flat_map(|g| &g.files).filter(|c| self.is_going(c)).map(|c| c.node);
        self.spare_in(group).into_iter().chain(going).collect()
    }

    fn spare_in(&self, group: usize) -> Vec<NodeId> {
        self.found().and_then(|f| f.groups.get(group)).map_or_else(Vec::new, |g| all_but_one(g, self.stay, &self.lock, &self.spared, |c| self.is_marked(c)))
    }

    /// The box of a group. `None` where it has none: nothing in it may go. (Whichever stays: with as many marked there is no more to mark.)
    pub fn ticked(&self, group: usize) -> Option<Ticked> {
        let all = self.all_in(group).len();
        (all > 0).then(|| match self.marked_in(group) {
            0 => Ticked::No,
            n if n >= all => Ticked::All,
            _ => Ticked::Part,
        })
    }

    pub fn set_group(&mut self, group: usize, on: bool) {
        let ids: Vec<NodeId> = self.found().and_then(|f| f.groups.get(group)).into_iter().flat_map(|g| &g.files).map(|c| c.node).collect();
        ids.iter().for_each(|n| _ = (self.marks.remove(n), self.by_hand.remove(n)));
        if on {
            self.marks.extend(self.all_in(group));
        }
        self.changed();
    }

    pub fn mark_only(&mut self, group: usize) {
        self.clear();
        self.set_group(group, true);
    }

    /// Lets go of a group and of all that are listed after it.
    pub fn unmark_from(&mut self, group: usize) {
        let below: Vec<usize> = self.groups().map(|(i, _)| i).filter(|&i| i >= group).collect();
        below.into_iter().for_each(|i| self.set_group(i, false));
    }

    /// Marks all but one of every group, and says how many parts of programs were left out.
    pub fn mark_all(&mut self, stay: Stay) -> u64 {
        self.stay = stay;
        self.by_hand.clear();
        self.marks = self.groups().flat_map(|(_, g)| all_but_one(g, stay, &self.lock, &self.spared, |_| false)).collect();
        self.changed();
        self.groups().flat_map(|(_, g)| &g.files).filter(|c| c.part && c.frees()).count() as u64
    }

    pub fn clear(&mut self) {
        self.marks.clear();
        self.by_hand.clear();
        self.changed();
    }

    /// The marked files, and what is free without them.
    pub fn marked(&self) -> (u64, u64) {
        self.sums().marked
    }

    /// The groups with something marked (or `only` this one), and the files of it: of a sequence all.
    pub fn to_move(&self, only: Option<usize>) -> Vec<(Group, HashSet<NodeId>)> {
        let of = |g: &Group| g.files.iter().filter(|c| self.is_marked(c)).flat_map(Copy::nodes).collect::<HashSet<_>>();
        // (what goes before them is none of those that stay)
        let left = |g: &Group| Group { files: g.files.iter().filter(|c| !self.is_going(c)).cloned().collect(), ..g.clone() };
        self.groups().filter(|(i, _)| only.is_none_or(|o| o == *i)).map(|(_, g)| (g, of(g))).filter(|x| !x.1.is_empty()).map(|(g, of)| (left(g), of)).collect()
    }

    /// How many files that is, and what it frees.
    pub fn marked_for(&self, only: Option<usize>) -> (u64, u64) {
        let Some(g) = only else { return self.marked() };
        let marked = self.found().and_then(|f| f.groups.get(g)).into_iter().flat_map(|g| g.files.iter().filter(|c| self.is_marked(c)).map(|c| (c.count(), if c.frees() { g.size } else { 0 })));
        marked.fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }

    /// Leaves out the files that were deleted meanwhile, here or elsewhere in the window; a file without copies is none to list.
    pub fn drop_gone(&mut self, tree: &Tree) {
        let gone = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| tree.is_gone(n));
        if let State::Done(f) = &mut self.state {
            f.groups.iter_mut().for_each(|g| g.files.retain(|c| !c.nodes().any(gone)));
            // (what is listed stays so)
            let mut listed = std::mem::take(&mut self.listed).into_iter().zip(std::mem::take(&mut self.open)).enumerate();
            let own = std::mem::take(&mut self.own);
            f.groups.retain(|g| {
                let ((at, (on, open)), stays) = (listed.next().unwrap_or((own, (true, false))), g.files.len() > 1);
                if stays {
                    self.own += usize::from(at < own);
                    self.listed.push(on);
                    self.open.push(open);
                }
                stays
            });
            let left: HashSet<NodeId> = f.groups.iter().flat_map(|g| &g.files).map(|c| c.node).collect();
            self.marks.retain(|n| left.contains(n));
            self.lay();
        }
    }
}

/// What a copy is called: a sequence `storm_[0001–0240].jpg`.
pub fn name_of(tree: &Tree, c: &Copy) -> String {
    if c.frames.is_empty() {
        return tree.name(c.node).into_owned();
    }
    let names: Vec<_> = c.nodes().map(|n| tree.name(n)).collect();
    let all: Vec<&str> = names.iter().map(|n| n.as_ref()).collect();
    frames::members(all[0], &all).or_else(|| frames::cache_members(all[0], &all)).map_or_else(|| all[0].to_string(), |s| s.label())
}

/// What came of moving the marked files.
#[derive(Debug, Default)]
pub struct Moved {
    /// No longer in their places.
    pub gone: Vec<NodeId>,
    pub freed: u64,
    /// Those that are, or that the bin was not seen to have, and why.
    pub left: Vec<(NodeId, No)>,
}

/// The next file would fare no better.
fn is_for_all(no: &No) -> bool {
    matches!(no, No::Off | No::Admin | No::NoPlaces | No::NoBin | No::BinOff | No::BinUnknown | No::BinFull { .. })
}

/// Moves the marked files, one after another. `same`: is it still the file that was read? `send` moves one. A sequence goes whole: it is
/// looked at whole before its first frame goes, a stop waits for its last one, and one that fails ends it.
#[cfg(test)]
fn move_with(list: &[(Group, HashSet<NodeId>)], m: &Moving, same: impl Fn(u64, &Copy) -> bool, send: impl Fn(u64, &Copy) -> Result<(), No>) -> Moved {
    move_by(list, m, |_| Ok(()), same, send)
}

/// [`move_with`], and `fits`: can all frames of this sequence go?
fn move_by(list: &[(Group, HashSet<NodeId>)], m: &Moving, fits: impl Fn(&Copy) -> Result<(), (NodeId, No)>, same: impl Fn(u64, &Copy) -> bool, send: impl Fn(u64, &Copy) -> Result<(), No>) -> Moved {
    let mut out = Moved::default();
    for (g, marked) in list {
        let (going, stay): (Vec<&Copy>, Vec<&Copy>) = g.files.iter().partition(|c| !c.stays() && marked.contains(&c.node));
        for c in going {
            if m.stop.load(Relaxed) {
                return out;
            }
            // (before every single one: what stays is looked at anew each time)
            // (and it has to be another file: one file seen on two ways has one id, and would go as its own copy)
            let may = if !stay.iter().any(|s| s.is_other_than(c) && same(g.size, s)) {
                Err((c.node, No::Last))
            } else if !same(g.size, c) {
                Err((c.node, No::Changed))
            } else if !c.frames.is_empty() {
                fits(c)
            } else {
                Ok(())
            };
            if let Err((n, no)) = may {
                m.done.fetch_add(c.count(), Relaxed);
                let end = is_for_all(&no);
                out.left.push((n, no));
                if end {
                    return out;
                }
                continue;
            }
            let one = |f: &Frame| (f.size, Copy { node: f.node, id: f.id, written: f.written, frames: Arc::default(), ..c.clone() });
            let files: Vec<(u64, Copy)> = if c.frames.is_empty() { vec![(g.size, c.clone())] } else { c.frames.iter().map(one).collect() };
            for (i, (size, f)) in files.iter().enumerate() {
                let r = send(*size, f);
                m.done.fetch_add(1, Relaxed);
                if matches!(r, Ok(()) | Err(No::Unsure)) {
                    out.gone.push(f.node);
                    // (a sequence leaves the window whole, after its last frame)
                    m.sent.fetch_add(*size, Relaxed);
                    if i + 1 == files.len() {
                        files.iter().for_each(|(_, f)| m.went(f.node));
                    }
                }
                match r {
                    Ok(()) => out.freed += if c.frees() { *size } else { 0 },
                    Err(no) => {
                        let end = is_for_all(&no);
                        out.left.push((f.node, no));
                        if end {
                            return out;
                        }
                        // (the frames after it stay with it)
                        m.done.fetch_add((files.len() - 1 - i) as u64, Relaxed);
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Moves the marked files to the Recycle Bin. Not on the interface thread.
pub fn move_marked(tree: &Tree, list: &[(Group, HashSet<NodeId>)], m: &Moving) -> Moved {
    // (a bin with room for a part of a sequence only would take that part: it is asked for all of them first)
    let run = std::cell::RefCell::new(recycle::Run::default());
    let fits = |c: &Copy| {
        // (the search for copies read them later than the scan: `same` compares them with that)
        let all: Vec<_> = c.frames.iter().map(|f| Asked::by_id(tree, f.node)).collect();
        run.borrow_mut().check_all(&all).map(|_| ()).map_err(|(i, no)| (c.frames.get(i).map_or(c.node, |f| f.node), no))
    };
    move_by(list, m, fits, |size, c| dupes::is_unchanged(tree, size, c), |size, c| {
        // (the scan's own id, as for a single file: where it has none nothing is deleted)
        run.borrow_mut().recycle_file(&tree.path(c.node), tree.file_id(c.node), c.id, size)
    })
}

/// Moves the files of a question one after another, each looked at again like a single one.
fn each_with(list: &[(NodeId, Checked)], m: &Moving, send: impl Fn(usize, &Checked) -> Result<(), No>) -> Moved {
    let mut out = Moved::default();
    for (i, (n, c)) in list.iter().enumerate() {
        if m.stop.load(Relaxed) {
            break;
        }
        let r = send(i, c);
        m.done.fetch_add(1, Relaxed);
        if matches!(r, Ok(()) | Err(No::Unsure)) {
            out.gone.push(*n);
            m.sent.fetch_add(c.size, Relaxed);
            m.went(*n);
        }
        match r {
            Ok(()) => out.freed += c.size,
            Err(no) => {
                let end = is_for_all(&no);
                out.left.push((*n, no));
                if end {
                    break;
                }
            }
        }
    }
    out
}

/// Moves these files to the Recycle Bin. Not on the interface thread.
pub fn move_each(list: &[(NodeId, Checked)], m: &Moving) -> Moved {
    let run = std::cell::RefCell::new(recycle::Run::default());
    each_with(list, m, |_, c| run.borrow_mut().recycle(c))
}

/// What of a group stays when one of its versions goes: of each version all its files, or its folder. Every version that goes has an
/// `Arc` of its own, which its files share.
pub type Stays = Arc<Vec<Arc<Vec<Asked>>>>;

/// Which version was seen to be there, all of it, for the version that is going: its [`Stays`], and the place in that.
type Seen = std::cell::Cell<Option<(usize, usize)>>;

/// The same for older versions: `stay` has, for each entry, the versions beside it that are not marked. One of them has to be there, whole
/// and as it was scanned, or the entry stays too.
pub fn move_older(list: &[(NodeId, Checked)], stay: &[Stays], m: &Moving) -> Moved {
    let (seen, run) = (Seen::default(), std::cell::RefCell::new(recycle::Run::default()));
    each_with(list, m, |i, c| older_goes(stay.get(i), c, &seen, |c| run.borrow_mut().recycle(c)))
}

fn older_goes(stay: Option<&Stays>, c: &Checked, seen: &Seen, send: impl Fn(&Checked) -> Result<(), No>) -> Result<(), No> {
    let Some(stay) = stay else { return Err(No::Changed) };
    let is_there = |v: &[Asked], files: usize| !v.is_empty() && v.iter().all(|a| a.id != Some(c.id)) && v.iter().take(files).all(recycle::is_there);
    let this = Arc::as_ptr(stay) as usize;
    // (all of it before each version, and then one file of it before each further file: a thousand frames beside a thousand would be
    // looked at a million times)
    let still = seen.get().is_some_and(|(of, v)| of == this && stay.get(v).is_some_and(|v| is_there(v, 1)));
    if !still {
        let Some(v) = stay.iter().position(|v| is_there(v, usize::MAX)) else { return Err(No::Changed) };
        seen.set(Some((this, v)));
    }
    send(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::cell::RefCell;
    use std::fs;

    fn copy(node: NodeId, written: u64) -> Copy {
        Copy { node, id: FileId { volume: 1, file: node as u64 }, written, made: written, fetched: false, names: 1, kept: false, part: false, in_run: false, frames: Arc::default() }
    }

    fn with(groups: Vec<Group>) -> Copies {
        let mut c = Copies::default();
        c.take(Found { groups, ..Default::default() });
        c
    }

    fn sorted(c: &Copies) -> Vec<NodeId> {
        let mut m: Vec<_> = c.marks.iter().copied().collect();
        m.sort_unstable();
        m
    }

    #[test]
    fn nothing_is_marked_at_first_and_the_last_copy_never_is() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 5)] }]);
        assert!(c.marks.is_empty() && c.marked() == (0, 0) && c.to_move(None).is_empty());
        assert_eq!(c.lines, [Line::Head(0)]);
        assert!(c.toggle(0, 0) && c.toggle(0, 1));
        assert!(!c.toggle(0, 2));
        assert_eq!((sorted(&c), c.marked()), (vec![1, 2], (2, 20)));
        // one is let go: then the third can be marked
        assert!(c.toggle(0, 0) && c.toggle(0, 2));
        assert_eq!(sorted(&c), [2, 3]);
        c.clear();
        assert!(c.marks.is_empty());
    }

    #[test]
    fn a_press_on_the_last_copy_changes_places_with_the_one_marked_last() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 9, files: vec![copy(3, 5), copy(4, 9), copy(5, 7), copy(6, 1)] }]);
        c.press(0, 0);
        c.press(0, 1);
        assert_eq!(sorted(&c), [2]);
        c.press(0, 0);
        assert_eq!(sorted(&c), [1]);
        // by the order of the presses, not of the list; nothing is let go while another one still stays
        for i in [2, 0] {
            c.press(1, i);
        }
        assert_eq!(sorted(&c), [1, 3, 5]);
        c.press(1, 3);
        c.press(1, 1);
        assert_eq!(sorted(&c), [1, 3, 4, 5]);
        // after a button, that kept the newest: the next newest
        c.mark_all(Stay::Newest);
        assert_eq!(sorted(&c), [1, 3, 5, 6]);
        c.press(1, 1);
        assert_eq!(sorted(&c), [1, 3, 4, 6]);
        // what has to stay is not marked and moves nothing; drawing over a box still marks no last copy
        let mut c = with(vec![Group { size: 10, files: vec![Copy { kept: true, ..copy(1, 5) }, copy(2, 9)] }]);
        c.press(0, 1);
        c.press(0, 0);
        assert_eq!(sorted(&c), [2]);
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9)] }]);
        assert!(c.set(0, 0, true) && !c.set(0, 1, true));
    }

    #[test]
    fn numbered_files_go_one_by_one() {
        let d = std::env::temp_dir().join(format!("rustytree-each-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for i in 1..=5 {
            fs::write(d.join(format!("a_{i}.jpg")), vec![0; i]).unwrap();
        }
        let (tree, _) = Scan::start(&d, Options::default()).wait().unwrap();
        // (looked at only: nothing of this test goes to the bin)
        let list: Vec<(NodeId, Checked)> = (1..=5).filter_map(|i| {
            let n = tree.find(&d.join(format!("a_{i}.jpg")))?;
            Some((n, recycle::check(&tree.path(n), tree.file_id(n), false).ok()?))
        }).collect();
        if list.len() < 5 {
            eprintln!("skipped: the bin of this drive takes nothing");
            return fs::remove_dir_all(&d).unwrap();
        }
        let of = |i: usize| list[i].0;
        // one that is in use stays, the others go on
        let m = Moving::of(5);
        let r = each_with(&list, &m, |_, c| if c.size == 2 { Err(No::Failed(5)) } else { Ok(()) });
        assert_eq!((r.gone, r.freed, r.left.len(), m.done()), (vec![of(0), of(2), of(3), of(4)], 13, 1, 5));
        // a bin that is full ends it, and so does "stop"
        let r = each_with(&list, &Moving::of(5), |_, c| if c.size == 2 { Err(No::BinFull { size: 1, room: 0 }) } else { Ok(()) });
        assert_eq!((r.gone, r.left.len()), (vec![of(0)], 1));
        let m = Moving::of(5);
        let r = each_with(&list, &m, |_, c| {
            if c.size == 3 { m.stop() }
            Ok(())
        });
        assert_eq!((r.gone.len(), r.left.len()), (3, 0));
        // all together: one that changed stops the question
        let mut asked: Vec<_> = list.iter().map(|(n, _)| Asked::of(&tree, *n)).collect();
        assert_eq!(recycle::check_all(&asked, &[]).unwrap().iter().map(|c| c.size).sum::<u64>(), 15);
        let whole = asked.clone();
        asked[3].id = asked[2].id;
        assert_eq!(recycle::check_all(&asked, &[]), Err((3, No::Changed)));
        // an older version goes only while one that stays is there as it was scanned
        let stays = |v: &[&[usize]]| Stays::new(v.iter().map(|v| Arc::new(v.iter().map(|&i| whole[i].clone()).collect())).collect());
        let goes = |stay: &[usize]| older_goes(Some(&stays(&stay.iter().map(std::slice::from_ref).collect::<Vec<_>>())), &list[0].1, &Seen::default(), |_| Ok(()));
        assert_eq!([goes(&[3]), goes(&[]), goes(&[0])], [Ok(()), Err(No::Changed), Err(No::Changed)]);
        // a version of several files has to be there with all of them, also when the next version goes; between its files one is looked at
        let (two, next, seen) = (stays(&[&[2, 3]]), stays(&[&[2, 3]]), Seen::default());
        let with = |s: &Stays| older_goes(Some(s), &list[0].1, &seen, |_| Ok(()));
        assert_eq!(with(&two), Ok(()));
        fs::write(d.join("a_4.jpg"), "changed").unwrap();
        assert_eq!([goes(&[3]), goes(&[3, 4])], [Err(No::Changed), Ok(())]);
        assert_eq!([with(&two), with(&next)], [Ok(()), Err(No::Changed)]);
        fs::remove_file(d.join("a_5.jpg")).unwrap();
        assert_eq!(goes(&[3, 4]), Err(No::Changed));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_was_found_is_found_again_after_another_scan() {
        let d = std::env::temp_dir().join(format!("rustytree-copies-again-{}", std::process::id()));
        fs::create_dir_all(d.join("b")).unwrap();
        let write = |n: &str, what: &str| fs::write(d.join(n), what).unwrap();
        for (names, what) in [(["1", "2", "b/3"], "same"), (["4", "5", "b/6"], "other"), (["7", "8", "b/9"], "third")] {
            names.iter().for_each(|n| write(n, what));
        }
        let scan = || Scan::start(&d, Options::default()).wait().unwrap().0;
        let tree = scan();
        let group = |names: [&str; 3]| {
            let files: Vec<Copy> = names.iter().map(|n| {
                let node = tree.find(&d.join(n)).unwrap();
                let l = recycle::check(&tree.path(node), tree.file_id(node), false);
                let written = fs::metadata(d.join(n)).map(|m| std::os::windows::fs::MetadataExt::last_write_time(&m)).unwrap();
                Copy { id: l.map(|l| l.id).unwrap_or(FileId { volume: 0, file: 0 }), ..copy(node, written) }
            }).collect();
            Group { size: fs::metadata(d.join(names[0])).unwrap().len(), files }
        };
        let mut c = with(vec![group(["1", "2", "b/3"]), group(["4", "5", "b/6"]), group(["7", "8", "b/9"])]);
        c.folder = 0;
        if c.found().is_some_and(|f| f.groups.iter().flat_map(|g| &g.files).any(|f| f.id.file == 0)) {
            eprintln!("skipped: the bin of this drive takes nothing");
            return fs::remove_dir_all(&d).unwrap();
        }
        for (g, i) in [(0, 0), (0, 2), (1, 1), (1, 2), (2, 0)] {
            assert!(c.set(g, i, true));
        }
        let noted = c.found_now().unwrap().write_down(&tree);
        // one of the first group is gone, the one that stays of the second was written to, and two of the third are other files now
        fs::remove_file(d.join("1")).unwrap();
        write("4", "another length");
        for n in ["7", "8"] {
            write(n, "neither");
        }
        write("0", "a new one moves the numbers of the others");
        let tree = scan();
        let mut c = Copies::default();
        c.take_back(noted.find(&tree).unwrap());
        let names = |c: &Copies| c.groups().map(|(_, g)| g.files.iter().map(|f| tree.name(f.node).into_owned()).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(names(&c), [["2", "3"], ["5", "6"]]);
        // both that are left of the second were marked: one of them stays all the same
        let mut marked: Vec<_> = c.marks.iter().map(|&n| tree.name(n).into_owned()).collect();
        marked.sort_unstable();
        assert_eq!(marked, ["3", "5"]);
        assert!(c.note.is_some() && c.groups().all(|(g, _)| g < c.own));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_went_is_handed_on_once() {
        let m = Moving::of(3);
        m.went(4);
        m.went(7);
        assert_eq!((m.take_gone(), m.take_gone()), (vec![4, 7], vec![]));
    }

    #[test]
    fn marking_all_leaves_one_of_each() {
        let (linked, kept) = (Copy { names: 2, ..copy(5, 1) }, Copy { kept: true, ..copy(8, 1) });
        let groups = vec![
            Group { size: 30, files: vec![copy(1, 5), copy(2, 9), copy(3, 5), copy(4, 9)] },
            // a file with other names stays: it frees nothing
            Group { size: 20, files: vec![linked.clone(), copy(6, 7), copy(7, 8)] },
            Group { size: 10, files: vec![kept.clone(), copy(9, 7)] },
            Group { size: 10, files: vec![Copy { node: 10, ..linked }, Copy { node: 11, ..kept.clone() }] },
            // the one that Windows needs is not the user's: one of the user's two stays too, and an only one always (the third group)
            Group { size: 10, files: vec![Copy { node: 12, ..kept }, copy(13, 5), copy(14, 9)] },
        ];
        let mut c = with(groups);
        for (newest, all) in [(Stay::Newest, [1, 3, 4, 6, 7, 13]), (Stay::Oldest, [2, 3, 4, 6, 7, 14])] {
            c.mark_all(newest);
            assert_eq!(sorted(&c), all);
            assert!(c.found().unwrap().groups.iter().all(|g| g.files.iter().any(|x| !x.kept && !c.is_marked(x))));
            assert_eq!(c.marked(), (6, 3 * 30 + 2 * 20 + 10));
        }
        // the one that Windows needs cannot be marked by hand either, the one with other names can
        c.clear();
        assert!(!c.toggle(3, 1) && c.toggle(3, 0));
        assert_eq!(c.marked(), (1, 0));
    }

    #[test]
    fn what_is_on_its_way_is_no_copy_that_stays() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }]);
        c.mark_all(Stay::Oldest);
        c.lock(Lock::for_tests(&[2]));
        assert_eq!(sorted(&c), [3]);
        // the newest is on its way: the next one stays
        c.mark_all(Stay::Newest);
        assert_eq!(sorted(&c), [1]);
        assert!(!c.set(0, 2, true) && !c.toggle(0, 1));
        c.press(0, 1);
        assert_eq!(sorted(&c), [1]);
        // and it is none of those that a move counts on
        let all = c.to_move(None);
        assert_eq!((all[0].0.files.iter().map(|c| c.node).collect::<Vec<_>>(), &all[0].1), (vec![1, 3], &HashSet::from([1])));
        // it did not go after all
        c.lock(Rc::default());
        c.mark_these(&HashSet::from([2]));
        assert_eq!(sorted(&c), [1, 2]);
    }

    #[test]
    fn looking_for_something_only_narrows_the_list() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }, Group { size: 10, files: vec![copy(4, 1), copy(5, 2)] }]);
        let look = |c: &mut Copies, n: &[NodeId]| {
            c.narrow(Some(Rc::new(n.iter().copied().collect())));
            c.sums().sought.unwrap()
        };
        c.stay = Stay::Newest;
        // all three were found: one of them stays
        assert_eq!(look(&mut c, &[1, 2, 3]), Sought { groups: (1, 2), hidden: 0, marks: true, unmarks: false });
        assert_eq!(c.lines, [Line::Head(0)]);
        c.mark_found();
        assert_eq!(sorted(&c), [1, 3]);
        assert_eq!(look(&mut c, &[4]), Sought { groups: (1, 2), hidden: 2, marks: true, unmarks: false });
        c.mark_found();
        assert_eq!((sorted(&c), c.marked().0), (vec![1, 3, 4], 3));
        c.unmark_found();
        assert_eq!(sorted(&c), [1, 3]);
        assert_eq!(look(&mut c, &[]), Sought { groups: (0, 2), hidden: 2, marks: false, unmarks: false });
        c.narrow(None);
        assert_eq!((c.sums().sought, c.lines.len(), sorted(&c)), (None, 2, vec![1, 3]));
    }

    #[test]
    fn no_button_marks_in_a_folder_that_is_spared() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }, Group { size: 10, files: vec![copy(4, 1), copy(5, 2)] }]);
        c.spare(HashSet::from([3, 4]));
        c.mark_all(Stay::Newest);
        assert_eq!((sorted(&c), c.ticked(1)), (vec![1], None), "the newest stays all the same");
        c.set_group(1, true);
        c.narrow(Some(Rc::new(HashSet::from([4]))));
        c.mark_found();
        assert_eq!(sorted(&c), [1]);
        c.narrow(None);
        c.mark_all(Stay::Oldest);
        assert_eq!(sorted(&c), [2, 5]);
        // a hand does
        assert!(c.set(0, 2, true));
        assert_eq!(sorted(&c), [2, 3, 5]);
        c.unmark_spared();
        assert_eq!(sorted(&c), [2, 5]);
    }

    #[test]
    fn the_box_of_a_group_leaves_the_one_that_was_asked_for() {
        let part = Copy { part: true, ..copy(20, 1) };
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }, Group { size: 20, files: vec![copy(4, 1), copy(5, 2)] }, Group { size: 10, files: vec![part.clone(), Copy { node: 21, ..part }] }]);
        c.stay = Stay::Newest;
        assert_eq!([0, 1, 2].map(|g| c.ticked(g)), [Some(Ticked::No), Some(Ticked::No), None]);
        c.set_group(0, true);
        assert_eq!((sorted(&c), c.ticked(0)), (vec![1, 3], Some(Ticked::All)));
        c.set(0, 0, false);
        assert_eq!(c.ticked(0), Some(Ticked::Part));
        c.mark_all(Stay::Oldest);
        assert_eq!(sorted(&c), [2, 3, 5]);
        c.unmark_from(1);
        assert_eq!(sorted(&c), [2, 3]);
        c.mark_only(1);
        assert_eq!(sorted(&c), [5]);
        // from the menu of a group only its own marks go
        assert!(c.set(0, 0, true));
        assert_eq!((c.to_move(None).len(), c.marked_for(None)), (2, (2, 50)));
        let one = c.to_move(Some(1));
        assert_eq!((one.len(), &one[0].1, c.marked_for(Some(1)), c.to_move(Some(2)).len()), (1, &HashSet::from([5]), (1, 20), 0));
        c.mark_all(c.stay);
        assert_eq!(sorted(&c), [2, 3, 5]);
    }

    #[test]
    fn the_original_stays_and_of_what_was_fetched_the_other_one() {
        let at = |node, made, written| Copy { made, ..copy(node, written) };
        let fetched = |c: Copy| Copy { fetched: true, ..c };
        let mut c = with(vec![
            // the first to be there, whatever was written to later; the fetched one was there before it and is no original
            Group { size: 40, files: vec![at(1, 5, 9), at(2, 4, 9), at(3, 6, 1), fetched(at(4, 1, 1))] },
            // nothing but fetched ones; two of the same moment: the one written to first, and then the first of the list
            Group { size: 30, files: vec![fetched(at(5, 7, 2)), fetched(at(6, 3, 2))] },
            Group { size: 20, files: vec![at(7, 5, 8), at(8, 5, 6), at(9, 5, 6)] },
        ]);
        assert_eq!(c.stay, Stay::Original);
        let spare = |c: &Copies| (0..3).map(|g| c.spare_in(g)).collect::<Vec<_>>();
        assert_eq!(spare(&c), [vec![1, 3, 4], vec![5], vec![7, 9]]);
        c.mark_all(Stay::Original);
        assert_eq!(sorted(&c), [1, 3, 4, 5, 7, 9]);
        // the one that would stay is marked by hand: then the next one stays, and the map says so
        c.clear();
        c.press(0, 1);
        assert_eq!(c.spare_in(0), [2, 3, 4]);
        c.set_group(0, true);
        c.press(0, 1);
        assert_eq!((sorted(&c), c.spare_in(0)), (vec![2, 3, 4], vec![2, 3, 4]));
    }

    #[test]
    fn the_original_is_none_that_is_on_its_way() {
        let at = |node, made| Copy { made, ..copy(node, 5) };
        let mut c = with(vec![Group { size: 10, files: vec![at(1, 1), at(2, 2), at(3, 3)] }, Group { size: 10, files: vec![at(4, 1), at(5, 2)] }]);
        c.lock(Lock::for_tests(&[1, 4]));
        // the next one is the original now, and with only one left nothing is spare
        c.mark_all(Stay::Original);
        assert_eq!((sorted(&c), c.spare_in(0), c.spare_in(1)), (vec![3], vec![3], vec![]));
        // the map shows it with those that go
        assert_eq!((c.leaves(0), c.leaves(1)), (vec![3, 1], vec![4]));
        // marked by hand it is another one that stays, but never the one on its way
        c.clear();
        assert!(c.set(0, 1, true));
        assert_eq!((c.leaves(0), c.set(1, 1, true)), (vec![2, 1], false));
        // all found: again the original stays
        c.clear();
        c.narrow(Some(Rc::new(HashSet::from([1, 2, 3, 4, 5]))));
        c.mark_found();
        assert_eq!(sorted(&c), [3]);
        c.lock(Rc::default());
        c.clear();
        c.mark_found();
        assert_eq!(sorted(&c), [2, 3, 5]);
    }

    #[test]
    fn the_original_and_what_no_button_marks_both_stay() {
        let at = |node, made| Copy { made, ..copy(node, 5) };
        let mut c = with(vec![Group { size: 10, files: vec![at(1, 1), at(2, 2), at(3, 3)] }, Group { size: 10, files: vec![at(4, 1), at(5, 2)] }]);
        c.spare(HashSet::from([2, 4]));
        c.mark_all(Stay::Original);
        assert_eq!((sorted(&c), c.leaves(0), c.leaves(1)), (vec![3, 5], vec![3], vec![5]));
        // the original goes by hand: the spared one is what stays then
        c.clear();
        assert!(c.set(0, 0, true));
        assert_eq!(c.leaves(0), [1, 3]);
        // and with the lock too
        c.clear();
        c.lock(Lock::for_tests(&[1]));
        c.mark_all(Stay::Original);
        assert_eq!((sorted(&c), c.leaves(0)), (vec![3, 5], vec![3, 1]));
    }

    #[test]
    fn the_map_has_other_colours_only_when_something_else_stays_or_goes() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }]);
        let mut was = c.tint();
        let mut is_new = |c: &Copies| !Rc::ptr_eq(&std::mem::replace(&mut was, c.tint()), &c.tint());
        assert!(!is_new(&c));
        // the field over the list is about the list alone
        c.narrow(Some(Rc::new(HashSet::from([1]))));
        assert_eq!((is_new(&c), c.leaves(0)), (false, vec![2, 3]));
        c.narrow(None);
        assert!(!is_new(&c));
        c.set(0, 0, true);
        assert!(is_new(&c));
        c.spare(HashSet::from([3]));
        assert!(is_new(&c));
        c.lock(Lock::for_tests(&[2]));
        assert!(is_new(&c));
        c.mark_all(Stay::Newest);
        assert!(is_new(&c));
    }

    /// A sequence of three frames whose first one is `node`.
    fn run(node: NodeId, written: u64) -> Copy {
        Copy { frames: (node..node + 3).map(|n| Frame { node: n, id: copy(n, 0).id, written, size: 10 }).collect(), ..copy(node, written) }
    }

    #[test]
    fn a_sequence_is_marked_and_moved_whole() {
        let mut c = with(vec![Group { size: 30, files: vec![run(1, 5), run(4, 9)] }]);
        assert_eq!((c.group_of(6), c.show(5)), (Some(0), Some(2)));
        c.mark_all(Stay::Newest);
        assert_eq!((sorted(&c), c.marked(), c.marked_in(0)), (vec![1], (3, 30), 1));
        assert!(!c.toggle(0, 1));
        let list = c.to_move(None);
        assert_eq!(list[0].1, HashSet::from([1, 2, 3]));
        let go = |m: &Moving, same: &dyn Fn(&Copy) -> bool, bad: NodeId| move_with(&list, m, |_, c| same(c), |size, c| {
            assert_eq!(size, 10);
            m.stop();
            if c.node == bad { Err(No::Failed(5)) } else { Ok(()) }
        });
        // (a stop in the middle leaves no half of it)
        let m = Moving::of(3);
        let r = go(&m, &|_| true, 0);
        assert_eq!((r.gone, r.freed, m.done()), (vec![1, 2, 3], 30, 3));
        // not one frame goes when it or the one that stays has changed; and none after one that failed
        assert_eq!([4, 1].map(|n| go(&Moving::of(3), &|c| c.node != n, 0)).map(|r| (r.gone.len(), r.left)), [(0, vec![(1, No::Last)]), (0, vec![(1, No::Changed)])]);
        let m = Moving::of(3);
        let r = go(&m, &|_| true, 2);
        assert_eq!((r.gone, r.left, m.done()), (vec![1], vec![(2, No::Failed(5))], 3));
        // two that share a file are no copies of each other
        let mut half = run(4, 9);
        half.frames = half.frames.iter().cloned().map(|f| if f.node == 5 { Frame { id: copy(2, 0).id, ..f } } else { f }).collect();
        let list = [(Group { size: 30, files: vec![run(1, 5), half] }, HashSet::from([1, 2, 3]))];
        assert!(move_with(&list, &Moving::of(3), |_, _| true, |_, _| Ok(())).gone.is_empty());
    }

    #[test]
    fn no_button_and_no_hand_marks_a_frame_of_a_sequence() {
        // the first frame of the sequences 1 to 3 and 4 to 6 lies there alone too (7 and 8)
        let frame = |n| Copy { in_run: true, ..copy(n, 5) };
        let mut c = with(vec![Group { size: 30, files: vec![run(1, 5), run(4, 9)] }, Group { size: 10, files: vec![frame(1), frame(4), copy(7, 1), copy(8, 9)] }]);
        for (newest, all) in [(Stay::Newest, [1, 7, 8]), (Stay::Oldest, [4, 7, 8])] {
            c.mark_all(newest);
            assert_eq!((sorted(&c), c.marked(), c.marked_in(1)), (all.to_vec(), (5, 50), 2));
            assert_eq!(c.to_move(None)[1].1, HashSet::from([7, 8]));
        }
        assert!(!c.toggle(1, 0) && c.set(1, 0, true) && !c.is_marked(&frame(1)));
        assert_eq!((c.group_of(1), c.group_of(7)), (Some(0), Some(1)));
        // left out of the question by one of its files, a sequence stays whole; what has no copies has no mark to lose
        c.unmark(5);
        c.unmark(99);
        assert_eq!((sorted(&c), c.marked_for(None).0), (vec![7, 8], 2));
        c.unmark(7);
        assert_eq!(sorted(&c), [8]);
    }

    #[test]
    fn marking_all_leaves_the_parts_of_programs() {
        // (each group's files with the time they were written, numbered through)
        let mut node = 0;
        let mut group = |size, files: &[(&str, u64)]| {
            let of = |&(path, written): &(&str, u64)| {
                node += 1;
                Copy { part: rustytree_scan::parts::is_part(std::path::Path::new(path)), ..copy(node, written) }
            };
            Group { size, files: files.iter().map(of).collect() }
        };
        let mut groups = vec![
            // 1 to 4, the same library in four programs: each needs its own
            group(50, &[(r"C:\Users\Anna\AppData\Local\Paint\core.dll", 5), (r"D:\film\.venv\Lib\core.dll", 7), (r"D:\web\node_modules\x\core.dll", 9), (r"D:\Tools\core.dll", 8)]),
            // 5 and 6, a picture and the one a program keeps of it: neither goes, for the picture is the only one of the user's own
            group(40, &[(r"C:\Users\Anna\Pictures\church.jpg", 5), (r"C:\Users\Anna\AppData\Roaming\Chat\church.jpg", 9)]),
            // 7 to 9, two of the user's own: one of them goes
            group(30, &[(r"D:\Photos\sea.jpg", 5), (r"D:\Photos copy\sea.jpg", 7), (r"C:\Users\Anna\AppData\Roaming\Chat\sea.jpg", 9)]),
            // 10 and 11, without a program
            group(20, &[(r"D:\Films\holiday.mp4", 5), (r"E:\Backup\holiday.mp4", 7)]),
        ];
        // 12 to 14: a program's file with other names frees nothing, and is not the one to stay either
        let mut linked = group(10, &[(r"D:\Tools\.cache\a.bin", 1), (r"D:\a.bin", 5), (r"D:\b.bin", 7)]);
        linked.files[0].names = 2;
        groups.push(linked);
        let mut c = with(groups);
        for (newest, all) in [(Stay::Newest, [7, 10, 13]), (Stay::Oldest, [8, 11, 14])] {
            assert_eq!(c.mark_all(newest), 6);
            assert_eq!(sorted(&c), all);
            assert!(c.to_move(None).iter().all(|(g, going)| g.files.iter().all(|x| !x.part || !going.contains(&x.node))));
        }
        // whoever knows better marks them by hand, and one stays then too
        c.clear();
        assert!(c.toggle(0, 0) && c.toggle(0, 1) && c.toggle(0, 2) && !c.toggle(0, 3));
    }

    #[test]
    fn places_say_how_the_copies_differ() {
        let of = |all: &[&str]| apart(&all.iter().map(|p| p.split('/').filter(|s| !s.is_empty()).map(String::from).collect()).collect::<Vec<_>>(), "Demo");
        assert_eq!(of(&["Videos/Family", "Backup/Old laptop"]), ["Videos\\Family", "Backup\\Old laptop"]);
        assert_eq!(of(&["work/film/a/lib", "work/film/b/lib"]), ["a\\lib", "b\\lib"]);
        // one folder in the other, both files in one folder, and one at the very top
        assert_eq!(of(&["work/film", "work/film/old"]), ["film", "old"]);
        assert_eq!(of(&["Downloads", "Downloads"]), ["Downloads", "Downloads"]);
        assert_eq!(of(&["", "Backup"]), ["Demo", "Backup"]);
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn a_group_opens_under_its_heading() {
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }]);
        assert_eq!(c.lines, [Line::Head(0), Line::Head(1)]);
        let stamp = c.stamp();
        // a file chosen on the map opens its group
        assert_eq!((c.show(4), c.group_of(4), c.show(9)), (Some(3), Some(1), None));
        assert_eq!(c.lines, [Line::Head(0), Line::Head(1), Line::File(1, 0), Line::File(1, 1)]);
        assert!(c.is_open(1) && !c.is_open(0) && c.stamp() != stamp);
        // what is folded is marked all the same, and the heading says how many
        c.mark_all(Stay::Newest);
        assert_eq!((sorted(&c), c.marked_in(0), c.marked_in(1)), (vec![1, 3], 1, 1));
        // the filter hides the first one: the second is still open; the same list again changes nothing
        c.sift(|n| n == 3);
        let stamp = c.stamp();
        c.sift(|n| n == 3);
        assert_eq!((c.lines.len(), c.stamp(), c.group_of(1)), (3, stamp, None));
        c.open(1, false);
        assert_eq!(c.lines, [Line::Head(1)]);
    }

    #[test]
    fn the_parts_of_programs_stand_behind_the_users_files_and_can_be_folded() {
        let d = std::env::temp_dir().join(format!("rustytree-app-fold-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        (1..8).for_each(|i| fs::write(d.join(format!("{i}")), "x").unwrap());
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let part = |n| Copy { part: true, ..copy(n, 5) };
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }]);
        assert_eq!(c.of_programs(), None);
        if let State::Done(f) = &mut c.state {
            f.parts = (9, 900);
        }
        c.lay();
        assert_eq!((c.of_programs(), c.first_part()), (Some((9, 900)), None));
        c.parts_open = true;
        c.take_parts(Found { groups: vec![Group { size: 10, files: vec![part(5), part(6), part(7)] }], skipped: 2, ..Default::default() });
        assert_eq!((c.lines.len(), c.first_part(), c.of_programs(), c.found().unwrap().skipped), (3, Some(2), Some((3, 30)), 2));
        assert_eq!((c.own_groups().count(), c.groups().count()), (2, 3));
        // marked by hand, and folded: what cannot be seen is not moved
        assert!(c.toggle(2, 0) && c.toggle(0, 0));
        assert_eq!(c.marked(), (2, 40));
        assert!(!c.toggle_parts(tree.clone()));
        assert_eq!((c.lines.len(), sorted(&c), c.to_move(None).len(), c.group_of(5)), (2, vec![1], 1, None));
        // open again nothing is read a second time; a group of the user's that is gone does not make a part one of theirs
        assert!(!c.toggle_parts(tree.clone()));
        if let State::Done(f) = &mut c.state {
            f.groups[0].files.truncate(1);
        }
        c.drop_gone(&tree);
        assert_eq!((c.own_groups().count(), c.first_part(), c.of_programs()), (1, Some(1), Some((3, 30))));
        // a search that was stopped leaves them unread
        let mut c = with(vec![]);
        c.parts_open = true;
        c.take_parts(Found { cancelled: true, ..Default::default() });
        assert!(!c.parts_open && matches!(c.parts, Parts::Unread) && !c.has_own());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_group_that_the_filter_hides_is_neither_marked_nor_moved() {
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }, Group { size: 10, files: vec![copy(5, 5), copy(6, 9)] }]);
        c.mark_all(Stay::Newest);
        assert_eq!((sorted(&c), c.marked()), (vec![1, 3, 5], (3, 60)));
        // one copy passes: its group is listed whole, and the marks of the others are gone
        c.sift(|n| n == 4 || n == 6);
        assert_eq!((sorted(&c), c.marked(), c.to_move(None).len()), (vec![3, 5], (2, 30), 2));
        assert_eq!(c.lines, [Line::Head(1), Line::Head(2)]);
        c.mark_all(Stay::Oldest);
        assert_eq!(sorted(&c), [4, 6]);
        // without the filter they are back, unmarked
        c.sift(|_| true);
        assert_eq!((c.lines.len(), sorted(&c)), (3, vec![4, 6]));
    }

    #[test]
    fn a_larger_smallest_size_only_hides_and_a_smaller_one_asks_for_a_search() {
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }]);
        c.min = 15;
        assert!(!c.list_from(25));
        c.sift(|_| true);
        assert_eq!((c.lines.clone(), c.sums().groups), (vec![Line::Head(0)], 1));
        assert!(!c.list_from(15));
        c.sift(|_| true);
        assert_eq!(c.lines.len(), 2);
        assert!(c.list_from(1) && !Copies::default().list_from(1));
        // what was marked is so again after that search, and one of each stays also when more was marked
        c.marked_before = HashSet::from([1, 3, 4, 99]);
        c.take(Found { groups: vec![Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }, Group { size: 5, files: vec![copy(1, 5), copy(7, 9)] }], ..Default::default() });
        assert_eq!(sorted(&c), [1, 3]);
        assert_eq!(c.marked(), (2, 25));
    }

    #[test]
    fn what_is_added_up_follows_every_change() {
        let d = std::env::temp_dir().join(format!("rustytree-app-sums-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        (1..8).for_each(|i| fs::write(d.join(format!("{i}")), "x").unwrap());
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9), copy(3, 7)] }, Group { size: 20, files: vec![copy(4, 5), copy(5, 9)] }]);
        // (added up anew, without what is kept)
        let is_right = |c: &Copies| {
            let kept = c.sums();
            c.sums.take();
            let new = c.sums();
            let marked = |g: usize| c.found().unwrap().groups[g].files.iter().filter(|x| c.is_marked(x)).count();
            let by_group = c.groups().all(|(g, _)| c.marked_in(g) == marked(g));
            by_group && (kept.groups, kept.wasted, kept.marked, kept.programs, &kept.by_group) == (new.groups, new.wasted, new.marked, new.programs, &new.by_group)
        };
        let steps: [(&str, &dyn Fn(&mut Copies)); 10] = [
            ("found", &|_| ()), ("all marked", &|c| _ = c.mark_all(Stay::Newest)), ("one taken off", &|c| _ = c.toggle(0, 0)), ("the filter", &|c| c.sift(|n| n == 5)), ("no filter", &|c| c.sift(|_| true)),
            ("the smallest size", &|c| { c.list_from(25); c.sift(|_| true) }), ("back", &|c| { c.list_from(0); c.sift(|_| true) }), ("marked again", &|c| _ = c.mark_all(Stay::Oldest)),
            ("one is in the bin", &|c| { tree.forget(1); c.drop_gone(&tree) }), ("none marked", &|c| c.clear()),
        ];
        for (what, step) in steps {
            // (what is asked for between two steps must not be there after the second)
            c.sums();
            step(&mut c);
            assert!(is_right(&c), "{what}");
        }
        assert_eq!((c.sums().groups, c.sums().wasted, c.marked()), (2, 50, (0, 0)));
        // on the map: all of the list, then only the marked ones, and nothing where nothing is listed
        let on = |c: &Copies| { let mut v: Vec<_> = c.on_map().iter().flat_map(|s| s.iter().copied()).collect(); v.sort(); v };
        assert_eq!(on(&c), [2, 3, 4, 5]);
        c.toggle(1, 0);
        assert_eq!(on(&c), [4]);
        c.clear();
        c.sift(|_| false);
        assert!(c.on_map().is_none() && Copies::default().on_map().is_none());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_copy_that_stays_is_looked_at_before_every_move() {
        let list = [(Group { size: 10, files: vec![copy(1, 0), copy(2, 0), copy(3, 0)] }, HashSet::from([1, 2]))];
        let sent = RefCell::new(Vec::new());
        let run = |same: &dyn Fn(&Copy) -> bool| {
            let m = move_with(&list, &Moving::default(), |_, c| same(c), |_, c| {
                sent.borrow_mut().push(c.node);
                Ok(())
            });
            assert_eq!(m.gone, sent.take());
            m
        };
        assert_eq!(run(&|_| true).gone, [1, 2]);
        // the copy to stay is not what it was: nothing goes
        let m = run(&|c| c.node != 3);
        assert!(m.gone.is_empty() && m.left == [(1, No::Last), (2, No::Last)]);
        // it changes after the first was moved
        let m = run(&|c| c.node != 3 || sent.borrow().is_empty());
        assert!(m.gone == [1] && m.left == [(2, No::Last)] && m.freed == 10);
        // one of those to go changed: only that one is left
        let m = run(&|c| c.node != 1);
        assert!(m.gone == [2] && m.left == [(1, No::Changed)] && m.freed == 10);
    }

    #[test]
    fn one_file_seen_on_two_ways_is_no_copy_of_itself() {
        let twice = Copy { id: copy(1, 0).id, ..copy(2, 0) };
        let go = |files: Vec<Copy>| move_with(&[(Group { size: 10, files }, HashSet::from([1]))], &Moving::default(), |_, _| true, |_, _| Ok(()));
        let m = go(vec![copy(1, 0), twice.clone()]);
        assert!(m.gone.is_empty() && m.left == [(1, No::Last)]);
        // with a real copy beside them it can go
        assert_eq!(go(vec![copy(1, 0), twice, copy(3, 0)]).gone, [1]);
    }

    /// The folder of one copy is exchanged for a junction to the folder of the other: from then on both paths lead to one file.
    #[test]
    fn a_folder_that_became_a_link_to_the_other_copy_takes_nothing_along() {
        let d = std::env::temp_dir().join(format!("rustytree-app-junction-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        for f in [&a, &b] {
            fs::create_dir_all(f).unwrap();
            fs::write(f.join("x.txt"), "the same in both").unwrap();
        }
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let found = dupes::find(&tree, 0, 1, Whose::Own, |_| false, |_| false, |_| false, &AtomicBool::new(false), &dupes::Progress::default(), &Memory::default());
        assert_eq!(found.groups[0].files.len(), 2);
        fs::rename(&b, d.join("b aside")).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&b).arg(&a).output().unwrap();
        assert!(made.status.success() && b.join("x.txt").exists());
        let node = |p: &std::path::Path| tree.find(&p.join("x.txt")).unwrap();
        for (goes, no) in [(node(&a), No::Last), (node(&b), No::Changed)] {
            let m = move_marked(&tree, &[(found.groups[0].clone(), HashSet::from([goes]))], &Moving::default());
            assert!(m.gone.is_empty() && m.left == [(goes, no)], "{m:?}");
        }
        assert_eq!(fs::read_to_string(a.join("x.txt")).unwrap(), "the same in both");
        // (the link alone: what it leads to is removed after it)
        fs::remove_dir(&b).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_bin_that_takes_nothing_ends_it_and_so_does_a_stop() {
        let list = [(Group { size: 10, files: (1..6).map(|n| copy(n, 0)).collect() }, HashSet::from([1, 2, 3, 4]))];
        let go = |no: No| move_with(&list, &Moving::default(), |_, _| true, |_, c| if c.node == 2 { Err(no.clone()) } else { Ok(()) });
        assert_eq!(go(No::Failed(-5)).gone, [1, 3, 4]);
        let m = go(No::BinFull { size: 1, room: 0 });
        assert_eq!((m.gone.len(), m.left.len()), (1, 1));
        let stopped = Moving::default();
        stopped.stop();
        assert!(move_with(&list, &stopped, |_, _| true, |_, _| Ok(())).gone.is_empty());
    }

    /// The window is closed while files go to the bin, with a move that only pretends: the program ends after the file that is on its
    /// way, whole, and does not begin the next.
    #[test]
    fn a_window_closed_in_the_middle_waits_for_one_file_only() {
        use std::sync::atomic::AtomicUsize;
        let moving = Arc::new(Moving::of(4));
        let (begun, whole) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let busy = recycle::Busy::new();
        let work = std::thread::spawn({
            let (m, begun, whole) = (moving.clone(), begun.clone(), whole.clone());
            move || {
                let _busy = busy;
                let list = [(Group { size: 10, files: (1..6).map(|n| copy(n, 0)).collect() }, HashSet::from([1, 2, 3, 4]))];
                move_with(&list, &m, |_, _| true, |_, _| {
                    begun.fetch_add(1, Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    whole.fetch_add(1, Relaxed);
                    Ok(())
                })
            }
        });
        while begun.load(Relaxed) == 0 {
            std::thread::yield_now();
        }
        moving.stop();
        assert_eq!(whole.load(Relaxed), 0);
        recycle::wait_until_done();
        assert_eq!((begun.load(Relaxed), whole.load(Relaxed)), (1, 1));
        assert_eq!(work.join().unwrap().gone.len(), 1);
    }

    /// Everything but the move itself, on real files: what is found, what is still the same, and what the window lists afterwards.
    #[test]
    fn real_copies_from_the_search_to_what_is_left_of_them() {
        let d = std::env::temp_dir().join(format!("rustytree-app-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("b")).unwrap();
        let all = ["a.txt", "b/a.txt", "b/c.txt"].map(|p| d.join(p));
        all.iter().for_each(|p| fs::write(p, "the same in all three").unwrap());
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let mut c = Copies::default();
        c.search(tree.clone(), 0, 1, false);
        let from = Instant::now();
        while !c.look() {
            assert!(from.elapsed().as_secs() < 20, "it never ends");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // (the folder for temporary files lies where programs keep theirs: they are counted, and read once they are asked for)
        assert!(!c.has_own() && c.lines.is_empty() && c.of_programs() == Some((3, 63)) && c.on_map().is_none());
        assert!(c.toggle_parts(tree.clone()));
        while !c.look_at_parts() {
            assert!(from.elapsed().as_secs() < 20, "it never ends");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!((c.found().unwrap().groups[0].files.len(), c.of_programs(), c.first_part()), (3, Some((3, 63)), Some(0)));
        // (by hand, for no button marks them)
        assert_eq!((c.mark_all(Stay::Newest), c.marked()), (3, (0, 0)));
        assert!(c.toggle(0, 1) && c.toggle(0, 2) && !c.toggle(0, 0));
        let list = c.to_move(None);
        assert_eq!(list[0].1.len(), 2);
        // the one that stays was changed: not one goes
        let stay = list[0].0.files.iter().find(|x| !c.is_marked(x)).unwrap();
        fs::write(tree.path(stay.node), "another text by now").unwrap();
        let m = move_marked(&tree, &list, &Moving::default());
        assert!(m.gone.is_empty() && m.left.len() == 2 && m.left.iter().all(|l| l.1 == No::Last), "{m:?}");
        assert!(all.iter().all(|p| p.exists()));
        // a folder deleted elsewhere in the window takes its files off the list, and a file alone is no copy
        tree.forget(tree.find(&d.join("b")).unwrap());
        c.drop_gone(&tree);
        assert!(c.found().unwrap().groups.is_empty() && c.lines.is_empty() && c.marked() == (0, 0));
        fs::remove_dir_all(&d).unwrap();
    }
}
