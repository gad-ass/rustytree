//! The files with the same content that a search found: which of them are marked to go, and moving those to the Recycle Bin. Nothing is
//! marked to begin with, and one copy of every file stays: the last one cannot be marked, and before each move it is looked whether a
//! copy that stays is still there as it was read.

use std::cell::{Cell, RefCell};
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
use crate::putback::Writing;
use crate::queue::Lock;
use crate::recycle::{self, Answer, Asked, Checked, No, On};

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
    /// Where it is written down what of it lies in the bin.
    pub lot: Option<Arc<Writing>>,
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

/// So many files go to Windows' engine at once. It takes much longer to get ready than to move one, but all of them are looked at right
/// before, and meanwhile the bar stands still.
const TOGETHER: usize = 50;
/// The frames of a sequence, which goes whole: before each go the one that stays is looked at with all its frames.
const FRAMES: usize = 200;

/// How the files of a list go to the bin, by their places in it.
trait Way {
    /// One alone, looked at anew.
    fn one(&self, i: usize) -> Result<(), No>;
    /// Is what has to stay for this one there?
    fn still(&self, _: usize) -> Result<(), No> {
        Ok(())
    }
    /// The file, when it can go together with others. `first` of those.
    fn look(&self, _: usize, _first: bool) -> Option<Checked> {
        None
    }
    /// Asked before each go of several: the same for what [`Way::still`] does not look at for every one.
    fn still_all(&self, _: usize) -> Result<(), No> {
        Ok(())
    }
    /// See [`recycle::Run::recycle_many`].
    fn many(&self, _: &[Checked], _: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        Vec::new()
    }
}

/// Sends the files of a list, several at once where they can, and hands out what came of each when its turn comes.
struct Sending<'a, W> {
    way: &'a W,
    m: &'a Moving,
    /// What went before its turn.
    ready: HashMap<usize, Result<(), No>>,
    /// Those of them that are in [`Moving::done`] and [`Moving::sent`] already.
    counted: HashSet<usize>,
    over: bool,
}

impl<'a, W: Way> Sending<'a, W> {
    fn new(way: &'a W, m: &'a Moving) -> Self {
        Sending { way, m, ready: HashMap::new(), counted: HashSet::new(), over: false }
    }

    /// No further one is begun. (What went already is still handed out.)
    fn is_over(&self) -> bool {
        self.over || self.m.is_stopped()
    }

    fn is_ready(&self, i: usize) -> bool {
        self.ready.contains_key(&i)
    }

    /// File `i` is through. `went`: it is no longer in its place.
    fn count(&mut self, i: usize, size: u64, went: bool) {
        let before = self.counted.remove(&i);
        if !before {
            self.m.done.fetch_add(1, Relaxed);
        }
        match (before, went) {
            (false, true) => _ = self.m.sent.fetch_add(size, Relaxed),
            // (seen in the bin, and yet not all was well with it)
            (true, false) => _ = self.m.sent.fetch_sub(size, Relaxed),
            _ => {}
        }
    }

    /// What came of file `i`; it goes now, with those after it up to `end`, unless it went already. `None`: it stays, for it is over.
    /// `whole`: a stop waits until `end`.
    fn go(&mut self, i: usize, end: usize, most: usize, whole: bool) -> Option<Result<(), No>> {
        if let Some(r) = self.ready.remove(&i) {
            return Some(r);
        }
        let (way, m) = (self.way, self.m);
        let over = self.over;
        let is_over = || !whole && (over || m.is_stopped());
        let mut list: Vec<Checked> = Vec::new();
        while list.len() < most && i + list.len() < end && !is_over() {
            let k = i + list.len();
            if self.is_ready(k) || way.still(k).is_err() {
                break;
            }
            match way.look(k, list.is_empty()) {
                Some(c) if list.first().is_none_or(|f| f.id.volume == c.id.volume) => list.push(c),
                _ => break,
            }
        }
        if list.len() > 1 && !is_over() {
            if let Err(no) = way.still_all(i) {
                return Some(Err(no));
            }
            let counted = &mut self.counted;
            let came = way.many(&list, &mut |on| match on {
                On::Before(_) if is_over() => Err(None),
                // (what stays is looked at once more right before each)
                On::Before(k) => way.still(i + k).map_err(Some),
                On::Went(k) => {
                    if counted.insert(i + k) {
                        m.done.fetch_add(1, Relaxed);
                        m.sent.fetch_add(list[k].size, Relaxed);
                    }
                    Ok(())
                }
            });
            self.ready.extend(came.into_iter().enumerate().filter_map(|(k, r)| Some((i + k, r?))));
            if let Some(r) = self.ready.remove(&i) {
                return Some(r);
            }
        }
        // (those the engine did not get to come again, looked at anew; the first of them alone, so that it never stands still)
        (!is_over()).then(|| way.one(i))
    }
}

/// What the marked copies need, beside the list.
trait Hand {
    /// Can all frames of this sequence go?
    fn fits(&self, _: &Copy) -> Result<(), (NodeId, No)> {
        Ok(())
    }
    /// Is it still the file that was read?
    fn same(&self, size: u64, c: &Copy) -> bool;
    fn one(&self, size: u64, c: &Copy) -> Result<(), No>;
    fn look(&self, _: u64, _: &Copy, _first: bool) -> Option<Checked> {
        None
    }
    fn many(&self, _: &[Checked], _: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        Vec::new()
    }
}

/// A file on its way, or a frame of a sequence.
struct Step<'a> {
    of: &'a Copy,
    /// Of the whole.
    all: u64,
    stay: Rc<Vec<&'a Copy>>,
    file: Copy,
    size: u64,
    /// The first of its sequence, or a file.
    first: bool,
    /// Where the files end that may go with it: at the next sequence, or at the end of its own.
    end: usize,
}

struct Steps<'a, H> {
    list: Vec<Step<'a>>,
    hand: &'a H,
}

impl<'a, H: Hand> Steps<'a, H> {
    fn new(list: &'a [(Group, HashSet<NodeId>)], hand: &'a H) -> Self {
        let goes = |c: &Copy, marked: &HashSet<NodeId>| !c.stays() && marked.contains(&c.node);
        let key = |id: FileId| (id.volume, id.file);
        let ids = |c: &'a Copy| std::iter::once(c.id).chain(c.frames.iter().map(|f| f.id)).map(key);
        // (nothing that goes, for whatever group, is one that stays)
        let going: HashSet<(u32, u64)> = list.iter().flat_map(|(g, marked)| g.files.iter().filter(|c| goes(c, marked))).flat_map(ids).collect();
        let mut out: Vec<Step> = Vec::new();
        for (g, marked) in list {
            let stay = Rc::new(g.files.iter().filter(|c| !goes(c, marked) && ids(c).all(|id| !going.contains(&id))).collect::<Vec<_>>());
            for c in g.files.iter().filter(|c| goes(c, marked)) {
                let step = |file: Copy, size, first| Step { of: c, all: g.size, stay: stay.clone(), file, size, first, end: 0 };
                if c.frames.is_empty() {
                    out.push(step(c.clone(), g.size, true));
                }
                let frame = |f: &Frame| Copy { node: f.node, id: f.id, written: f.written, frames: Arc::default(), ..c.clone() };
                out.extend(c.frames.iter().enumerate().map(|(i, f)| step(frame(f), f.size, i == 0)));
            }
        }
        let mut end = out.len();
        for i in (0..out.len()).rev() {
            let run = !out[i].of.frames.is_empty();
            if run && (i + 1 == out.len() || out[i + 1].first) {
                end = i + 1;
            }
            out[i].end = end;
            if run && out[i].first {
                end = i;
            }
        }
        Steps { list: out, hand }
    }

    /// Before every single one: what stays is looked at anew each time.
    fn stays(&self, s: &Step) -> bool {
        // (and it has to be another file: one file seen on two ways has one id, and would go as its own copy)
        s.stay.iter().any(|o| o.is_other_than(s.of) && self.hand.same(s.all, o))
    }

    fn may(&self, s: &Step) -> Result<(), (NodeId, No)> {
        if !self.stays(s) {
            Err((s.of.node, No::Last))
        } else if !self.hand.same(s.all, s.of) {
            Err((s.of.node, No::Changed))
        } else if !s.of.frames.is_empty() {
            self.hand.fits(s.of)
        } else {
            Ok(())
        }
    }
}

impl<H: Hand> Way for Steps<'_, H> {
    fn one(&self, i: usize) -> Result<(), No> {
        // (it may have waited for others since it was looked at: what stays can be gone by now, or this one written to)
        self.still(i)?;
        self.still_all(i)?;
        let s = &self.list[i];
        if s.of.frames.is_empty() && !self.hand.same(s.all, s.of) {
            return Err(No::Changed);
        }
        self.hand.one(s.size, &s.file)
    }
    fn still(&self, i: usize) -> Result<(), No> {
        let s = &self.list[i];
        // (a thousand frames beside a thousand would be looked at a million times: see [`Way::still_all`])
        if !s.first || self.stays(s) { Ok(()) } else { Err(No::Last) }
    }
    fn still_all(&self, i: usize) -> Result<(), No> {
        let s = &self.list[i];
        if s.first || self.stays(s) { Ok(()) } else { Err(No::Last) }
    }
    fn look(&self, i: usize, first: bool) -> Option<Checked> {
        let s = &self.list[i];
        if s.of.frames.is_empty() && !self.hand.same(s.all, s.of) {
            return None;
        }
        self.hand.look(s.size, &s.file, first)
    }
    fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        self.hand.many(list, on)
    }
}

/// Moves the marked files, one group after another. A sequence goes whole: it is looked at whole before its first frame goes, a stop
/// waits for its last one, and one that fails ends it.
fn move_by(list: &[(Group, HashSet<NodeId>)], m: &Moving, hand: &impl Hand) -> Moved {
    let steps = Steps::new(list, hand);
    let mut sending = Sending::new(&steps, m);
    let mut out = Moved::default();
    let mut at = 0;
    while let Some(s) = steps.list.get(at) {
        let all = at..at + s.of.count() as usize;
        at = all.end;
        if !sending.is_ready(all.start) {
            if sending.is_over() {
                continue;
            }
            if let Err((n, no)) = steps.may(s) {
                m.done.fetch_add(s.of.count(), Relaxed);
                sending.over |= is_for_all(&no);
                out.left.push((n, no));
                continue;
            }
        }
        let run = !s.of.frames.is_empty();
        let mut failed = false;
        for i in all.clone() {
            if failed && !sending.is_ready(i) {
                // (the frames after it stay with it)
                sending.count(i, 0, false);
                continue;
            }
            let Some(r) = sending.go(i, s.end, if run { FRAMES } else { TOGETHER }, run) else { continue };
            let Step { file, size, .. } = &steps.list[i];
            let went = matches!(r, Ok(()) | Err(No::Unsure));
            sending.count(i, *size, went);
            if went {
                out.gone.push(file.node);
                // (a sequence leaves the window whole, after its last frame)
                if i + 1 == all.end && !failed {
                    steps.list[all.clone()].iter().for_each(|s| m.went(s.file.node));
                }
            }
            match r {
                Ok(()) => out.freed += if s.of.frees() { *size } else { 0 },
                Err(no) => {
                    sending.over |= is_for_all(&no);
                    out.left.push((file.node, no));
                    failed = true;
                }
            }
        }
    }
    out
}

/// What the bin and the disk say of marked copies.
struct OnDisk<'a> {
    tree: &'a Tree,
    run: RefCell<recycle::Run>,
}

impl Hand for OnDisk<'_> {
    /// A bin with room for a part of a sequence only would take that part: it is asked for all of them first.
    fn fits(&self, c: &Copy) -> Result<(), (NodeId, No)> {
        // (the search for copies read them later than the scan: `same` compares them with that)
        let all: Vec<_> = c.frames.iter().map(|f| Asked::by_id(self.tree, f.node)).collect();
        self.run.borrow_mut().check_all(&all).map(|_| ()).map_err(|(i, no)| (c.frames.get(i).map_or(c.node, |f| f.node), no))
    }
    fn same(&self, size: u64, c: &Copy) -> bool {
        dupes::is_unchanged(self.tree, size, c)
    }
    // (the scan's own id, as for a single file: where it has none nothing is deleted)
    fn one(&self, size: u64, c: &Copy) -> Result<(), No> {
        self.run.borrow_mut().recycle_file(&self.tree.path(c.node), self.tree.file_id(c.node), c.id, size)
    }
    fn look(&self, size: u64, c: &Copy, first: bool) -> Option<Checked> {
        self.run.borrow_mut().look_at_file(&self.tree.path(c.node), self.tree.file_id(c.node), c.id, size, first)
    }
    fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        self.run.borrow_mut().recycle_many(list, on)
    }
}

/// The moves of a list, with what has to be known to put it back.
fn noting(m: &Moving) -> RefCell<recycle::Run> {
    RefCell::new(recycle::Run::noted(m.lot.clone()))
}

/// Moves the marked files to the Recycle Bin. Not on the interface thread.
pub fn move_marked(tree: &Tree, list: &[(Group, HashSet<NodeId>)], m: &Moving) -> Moved {
    move_by(list, m, &OnDisk { tree, run: noting(m) })
}

/// Moves the files of a question, each looked at again like a single one.
fn each_by(list: &[(NodeId, Checked)], m: &Moving, way: &impl Way) -> Moved {
    let mut sending = Sending::new(way, m);
    let mut out = Moved::default();
    for (i, (n, c)) in list.iter().enumerate() {
        let Some(r) = sending.go(i, list.len(), TOGETHER, false) else { continue };
        let went = matches!(r, Ok(()) | Err(No::Unsure));
        sending.count(i, c.size, went);
        if went {
            out.gone.push(*n);
            m.went(*n);
        }
        match r {
            Ok(()) => out.freed += c.size,
            Err(no) => {
                sending.over |= is_for_all(&no);
                out.left.push((*n, no));
            }
        }
    }
    out
}

/// The files of a question on their way to the bin; `stay`: older versions, with those beside them that are not marked.
struct Each<'a> {
    list: &'a [(NodeId, Checked)],
    stay: Option<&'a [Stays]>,
    /// Versions of [`Stays`] with a file that goes too, by the list and the place in it: they do not stay.
    leave: HashSet<(usize, usize)>,
    seen: Seen,
    run: RefCell<recycle::Run>,
}

impl<'a> Each<'a> {
    fn new(list: &'a [(NodeId, Checked)], stay: Option<&'a [Stays]>) -> Self {
        let key = |id: FileId| (id.volume, id.file);
        let going: HashSet<(u32, u64)> = list.iter().map(|x| key(x.1.id)).collect();
        let (mut known, mut leave) = (HashSet::new(), HashSet::new());
        for s in stay.unwrap_or_default() {
            let of = Arc::as_ptr(s) as usize;
            if known.insert(of) {
                leave.extend(s.iter().enumerate().filter(|(_, v)| v.iter().any(|a| a.id.is_none_or(|id| going.contains(&key(id))))).map(|(i, _)| (of, i)));
            }
        }
        Each { list, stay, leave, seen: Seen::default(), run: RefCell::default() }
    }
}

impl Way for Each<'_> {
    fn one(&self, i: usize) -> Result<(), No> {
        self.still(i)?;
        self.run.borrow_mut().recycle(&self.list[i].1)
    }
    fn still(&self, i: usize) -> Result<(), No> {
        self.stay.map_or(Ok(()), |s| older_goes(s.get(i), &self.list[i].1, &self.seen, &self.leave))
    }
    fn look(&self, i: usize, first: bool) -> Option<Checked> {
        self.run.borrow_mut().look(&self.list[i].1, first)
    }
    fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        self.run.borrow_mut().recycle_many(list, on)
    }
}

/// Moves these files to the Recycle Bin. Not on the interface thread.
pub fn move_each(list: &[(NodeId, Checked)], m: &Moving) -> Moved {
    each_by(list, m, &Each { run: noting(m), ..Each::new(list, None) })
}

/// What of a group stays when one of its versions goes: of each version all its files, or its folder. Every version that goes has an
/// `Arc` of its own, which its files share.
pub type Stays = Arc<Vec<Arc<Vec<Asked>>>>;

/// Which version was seen to be there, all of it, for the version that is going: its [`Stays`], and the place in that.
type Seen = Cell<Option<(usize, usize)>>;

/// The same for older versions: `stay` has, for each entry, the versions beside it that are not marked. One of them has to be there, whole
/// and as it was scanned, or the entry stays too.
pub fn move_older(list: &[(NodeId, Checked)], stay: &[Stays], m: &Moving) -> Moved {
    each_by(list, m, &Each { run: noting(m), ..Each::new(list, Some(stay)) })
}

/// Whether one of the versions that stay is there. `leave`: those that do not.
fn older_goes(stay: Option<&Stays>, c: &Checked, seen: &Seen, leave: &HashSet<(usize, usize)>) -> Result<(), No> {
    let Some(stay) = stay else { return Err(No::Changed) };
    let this = Arc::as_ptr(stay) as usize;
    let is_there = |i: usize, v: &[Asked], files: usize| !v.is_empty() && !leave.contains(&(this, i)) && v.iter().all(|a| a.id != Some(c.id)) && v.iter().take(files).all(recycle::is_there);
    // (all of it before each version, and then one file of it before each further file: a thousand frames beside a thousand would be
    // looked at a million times)
    let still = seen.get().is_some_and(|(of, v)| of == this && stay.get(v).is_some_and(|s| is_there(v, s, 1)));
    if !still {
        let Some(v) = stay.iter().enumerate().position(|(i, v)| is_there(i, v, usize::MAX)) else { return Err(No::Changed) };
        seen.set(Some((this, v)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::cell::RefCell;
    use std::fs;

    /// Files that go one by one, by two closures.
    struct Alone<S, F>(S, F);
    impl<S: Fn(u64, &Copy) -> bool, F: Fn(u64, &Copy) -> Result<(), No>> Hand for Alone<S, F> {
        fn same(&self, size: u64, c: &Copy) -> bool { self.0(size, c) }
        fn one(&self, size: u64, c: &Copy) -> Result<(), No> { self.1(size, c) }
    }
    fn move_with(list: &[(Group, HashSet<NodeId>)], m: &Moving, same: impl Fn(u64, &Copy) -> bool, send: impl Fn(u64, &Copy) -> Result<(), No>) -> Moved {
        move_by(list, m, &Alone(same, send))
    }
    struct Each1<F>(F);
    impl<F: Fn(usize) -> Result<(), No>> Way for Each1<F> {
        fn one(&self, i: usize) -> Result<(), No> { self.0(i) }
    }
    fn each_with(list: &[(NodeId, Checked)], m: &Moving, send: impl Fn(usize, &Checked) -> Result<(), No>) -> Moved {
        each_by(list, m, &Each1(|i| send(i, &list[i].1)))
    }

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
        let goes = |stay: &[usize]| older_goes(Some(&stays(&stay.iter().map(std::slice::from_ref).collect::<Vec<_>>())), &list[0].1, &Seen::default(), &HashSet::new());
        assert_eq!([goes(&[3]), goes(&[]), goes(&[0])], [Ok(()), Err(No::Changed), Err(No::Changed)]);
        // a version of several files has to be there with all of them, also when the next version goes; between its files one is looked at
        let (two, next, seen) = (stays(&[&[2, 3]]), stays(&[&[2, 3]]), Seen::default());
        let with = |s: &Stays| older_goes(Some(s), &list[0].1, &seen, &HashSet::new());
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

    /// The copy that stays is there when a file's turn comes, and gone a moment later, before the file is sent.
    #[test]
    fn a_file_that_goes_alone_after_all_is_looked_at_once_more() {
        // 1: goes, 2: stays. `late`: what is no longer as it was read once the engine had its turn, or right after the first look.
        struct Hands { late: NodeId, together: bool, asked: Cell<usize>, over: Cell<bool>, sent: RefCell<Vec<NodeId>> }
        impl Hand for Hands {
            fn same(&self, _: u64, c: &Copy) -> bool {
                if c.node != self.late {
                    return true;
                }
                self.asked.set(self.asked.get() + 1);
                if self.together { !self.over.get() } else { self.asked.get() < 2 }
            }
            fn one(&self, _: u64, c: &Copy) -> Result<(), No> {
                self.sent.borrow_mut().push(c.node);
                Ok(())
            }
            fn look(&self, size: u64, c: &Copy, _: bool) -> Option<Checked> {
                self.together.then(|| Checked::for_tests(PathBuf::from(format!("{}", c.node)), c.id, size))
            }
            // (the engine ended before it got to any)
            fn many(&self, list: &[Checked], _: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
                self.over.set(true);
                list.iter().map(|_| None).collect()
            }
        }
        let group = |a: NodeId, b: NodeId| (Group { size: 10, files: vec![copy(a, 0), copy(b, 0)] }, HashSet::from([a]));
        let list = [group(1, 2), group(3, 4)];
        for (late, together, no) in [(2, false, No::Last), (2, true, No::Last), (1, false, No::Changed), (1, true, No::Changed)] {
            let (m, hand) = (Moving::of(2), Hands { late, together, asked: Cell::new(0), over: Cell::new(false), sent: RefCell::default() });
            let r = move_by(&list, &m, &hand);
            assert_eq!((r.gone, hand.sent.take(), hand.over.get()), (vec![3], vec![3], together), "{late} {together}");
            assert_eq!((r.left, m.done()), (vec![(1, no)], 2));
        }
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

    // Files that go together: Windows' own engine with a folder in the place of the bin.

    /// Twelve small files, the folder they go to, and what a question knows of them. `None` where this drive has no bin to ask about.
    #[cfg(not(feature = "trial_bin"))]
    struct Lot {
        dir: PathBuf,
        to: PathBuf,
        tree: Arc<Tree>,
        list: Vec<(NodeId, Checked)>,
    }
    #[cfg(not(feature = "trial_bin"))]
    impl Lot {
        fn new(tag: &str, text: impl Fn(usize) -> String) -> Option<Lot> {
            Lot::with(12, tag, text)
        }
        fn with(n: usize, tag: &str, text: impl Fn(usize) -> String) -> Option<Lot> {
            // (as on GitHub's machines: a window with administrator rights moves nothing, and that is as it should be)
            if crate::win::is_admin() {
                eprintln!("skipped: with administrator rights nothing is moved");
                return None;
            }
            let dir = std::env::temp_dir().join(format!("rustytree-lot-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            let (from, to) = (dir.join("from"), dir.join("to"));
            fs::create_dir_all(&from).unwrap();
            fs::create_dir_all(&to).unwrap();
            (0..n).for_each(|i| fs::write(from.join(format!("f{i:02}.txt")), text(i)).unwrap());
            let tree = Scan::start(&from, Options::default()).wait().unwrap().0;
            let list: Vec<_> = (0..n).filter_map(|i| {
                let n = tree.find(&from.join(format!("f{i:02}.txt")))?;
                Some((n, recycle::check(&tree.path(n), tree.file_id(n), false).ok()?))
            }).collect();
            recycle::ASIDE.set(Some(to.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\").into()));
            let lot = Lot { dir: from, to, tree, list };
            if lot.list.len() < n {
                eprintln!("skipped: the bin of this drive takes nothing");
                return None;
            }
            Some(lot)
        }
        fn path(&self, i: usize) -> PathBuf {
            self.dir.join(format!("f{i:02}.txt"))
        }
        fn went(&self) -> Vec<usize> {
            (0..12).filter(|i| self.to.join(format!("f{i:02}.txt")).exists()).collect()
        }
        fn all_but(i: usize) -> Vec<usize> {
            (0..12).filter(|&k| k != i).collect()
        }
    }
    #[cfg(not(feature = "trial_bin"))]
    impl Drop for Lot {
        fn drop(&mut self) {
            recycle::ASIDE.set(None);
            let _ = fs::remove_dir_all(self.dir.parent().unwrap());
        }
    }

    /// The real way, with something happening after the files were looked at (`late`), or right before one of them goes (`turn`).
    #[cfg(not(feature = "trial_bin"))]
    struct Late<'a> {
        way: Each<'a>,
        late: RefCell<Box<dyn FnMut() + 'a>>,
        turn: Box<dyn Fn(usize) -> Result<(), No> + 'a>,
        under_way: Cell<bool>,
        /// How many each go had.
        goes: RefCell<Vec<usize>>,
        alone: RefCell<Vec<usize>>,
    }
    #[cfg(not(feature = "trial_bin"))]
    impl<'a> Late<'a> {
        fn new(lot: &'a Lot, late: impl FnMut() + 'a, turn: impl Fn(usize) -> Result<(), No> + 'a) -> Self {
            Late { way: Each::new(&lot.list, None), late: RefCell::new(Box::new(late)), turn: Box::new(turn), under_way: Cell::new(false), goes: RefCell::default(), alone: RefCell::default() }
        }
    }
    #[cfg(not(feature = "trial_bin"))]
    impl Way for Late<'_> {
        fn one(&self, i: usize) -> Result<(), No> {
            self.alone.borrow_mut().push(i);
            self.way.one(i)
        }
        fn still(&self, i: usize) -> Result<(), No> {
            if self.under_way.get() { (self.turn)(i)? }
            self.way.still(i)
        }
        fn look(&self, i: usize, first: bool) -> Option<Checked> {
            self.way.look(i, first)
        }
        fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
            self.goes.borrow_mut().push(list.len());
            if self.goes.borrow().len() == 1 { (self.late.borrow_mut())() }
            self.under_way.set(true);
            let r = self.way.many(list, on);
            self.under_way.set(false);
            r
        }
    }

    #[cfg(not(feature = "trial_bin"))]
    #[test]
    fn many_files_go_together_and_a_bad_one_stays_alone() {
        let text = |i: usize| format!("file {i}");
        let hold = |p: PathBuf| {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap()
        };
        let ok = |_: usize| Ok(());
        // nothing wrong: one go
        let Some(lot) = Lot::new("all", text) else { return };
        let (m, way) = (Moving::of(12), Late::new(&lot, || (), ok));
        let r = each_by(&lot.list, &m, &way);
        assert_eq!((r.gone.len(), r.left.len(), m.done(), lot.went().len(), way.goes.take()), (12, 0, 12, 12, vec![12]));
        assert_eq!((m.sent(), r.freed, m.take_gone().len()), (r.freed, lot.list.iter().map(|x| x.1.size).sum(), 12));
        assert!((0..12).all(|i| fs::read_to_string(lot.to.join(format!("f{i:02}.txt"))).unwrap() == text(i)));
        drop(way);
        drop(lot);

        // open elsewhere before: it is tried alone, and those beside it do not wait with it
        let lot = Lot::new("held", text).unwrap();
        let (m, way, f) = (Moving::of(12), Late::new(&lot, || (), ok), hold(lot.path(5)));
        let r = each_by(&lot.list, &m, &way);
        assert_eq!((way.goes.take(), way.alone.take(), m.sent()), (vec![5, 6], vec![5], r.freed));
        assert_eq!((r.gone.len(), m.done(), lot.went()), (11, 12, Lot::all_but(5)));
        assert!(matches!(r.left[..], [(n, No::Failed(c))] if n == lot.list[5].0 && recycle::reason(c) == recycle::reason(0x8007_0020u32 as i32)), "{r:?}");
        drop((f, way));
        drop(lot);

        // the same, but only after all were looked at
        let lot = Lot::new("late", text).unwrap();
        let held = RefCell::new(None);
        let (m, way, at) = (Moving::of(12), Late::new(&lot, || _ = held.replace(Some(hold(lot.path(5)))), ok), Instant::now());
        let r = each_by(&lot.list, &m, &way);
        eprintln!("held late: {:?}", at.elapsed());
        assert_eq!((way.goes.take(), r.gone.len(), m.done(), lot.went()), (vec![12, 6], 11, 12, Lot::all_but(5)));
        assert!(matches!(r.left[..], [(n, No::Failed(c))] if n == lot.list[5].0 && recycle::reason(c) == recycle::reason(0x8007_0020u32 as i32)), "{r:?}");
        drop(way);
        drop((held, lot));

        // gone, exchanged for another one, or written to since: only that one stays as it is
        for what in ["gone", "exchanged", "written"] {
            let lot = Lot::new(what, text).unwrap();
            let p = lot.path(5);
            let late = || match what {
                "gone" => fs::rename(&p, lot.dir.join("aside")).unwrap(),
                "exchanged" => {
                    fs::rename(&p, lot.dir.join("aside")).unwrap();
                    fs::write(&p, "file 5").unwrap();
                }
                _ => fs::write(&p, "longer than before").unwrap(),
            };
            let (m, way) = (Moving::of(12), Late::new(&lot, late, ok));
            let r = each_by(&lot.list, &m, &way);
            assert_eq!((r.gone.len(), m.done(), lot.went()), (11, 12, Lot::all_but(5)), "{what}");
            assert_eq!(r.left, [(lot.list[5].0, No::Changed)], "{what}");
            assert_eq!(p.exists(), what != "gone");
        }

        // a no when its turn comes: the reason is that one's alone
        let lot = Lot::new("refused", text).unwrap();
        let (m, way) = (Moving::of(12), Late::new(&lot, || (), |i| if i == 5 { Err(No::Last) } else { Ok(()) }));
        let r = each_by(&lot.list, &m, &way);
        assert_eq!((way.goes.take(), r.left, m.done(), lot.went()), (vec![12, 6], vec![(lot.list[5].0, No::Last)], 12, Lot::all_but(5)));
        drop(way);
        drop(lot);

        // a stop while the fifth is on its way: that one still goes, no other, and nothing is said of the rest
        let lot = Lot::new("stop", text).unwrap();
        let m = Moving::of(12);
        let way = Late::new(&lot, || (), |i| {
            if i == 4 { m.stop() }
            Ok(())
        });
        let r = each_by(&lot.list, &m, &way);
        assert_eq!((way.goes.take(), way.alone.take(), r.gone.len(), r.left.len(), m.done(), lot.went()), (vec![12], vec![], 5, 0, 5, vec![0, 1, 2, 3, 4]));
        drop(way);
        drop(lot);
    }

    /// How fast they go, how long the bar stands still, and how long a stop takes, with a folder in the place of the bin.
    #[cfg(not(feature = "trial_bin"))]
    #[test]
    #[ignore = "measures, for a person to read"]
    fn how_fast_many_files_go() {
        for stop in [None, Some(0), Some(60), Some(400)] {
            let lot = Lot::with(400, "pace", |i| format!("file {i}")).unwrap();
            let (m, over) = (Moving::of(400), AtomicBool::new(false));
            std::thread::scope(|s| {
                let watch = s.spawn(|| {
                    let (from, mut last, mut done, mut still, mut stopped) = (Instant::now(), Instant::now(), 0, Duration::ZERO, None);
                    while !over.load(Relaxed) {
                        if m.done() != done {
                            (done, still, last) = (m.done(), still.max(last.elapsed()), Instant::now());
                        }
                        if stopped.is_none() && stop.is_some_and(|ms| from.elapsed().as_millis() >= ms) {
                            m.stop();
                            stopped = Some((Instant::now(), m.done()));
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    (still, stopped.map(|(at, n)| (at.elapsed(), n)))
                });
                let at = Instant::now();
                let r = move_each(&lot.list, &m);
                let took = at.elapsed();
                over.store(true, Relaxed);
                let (still, stopped) = watch.join().unwrap();
                println!("{} of 400 in {took:?} ({:.1} ms each), the bar stood still for {still:?} at most; stopped: {stopped:?}", r.gone.len(), took.as_secs_f64() * 1000. / r.gone.len().max(1) as f64);
            });
        }
    }

    /// The copy that stays is deleted by somebody after everything was looked at: the copies of the other files go, those of this one stay.
    #[cfg(not(feature = "trial_bin"))]
    #[test]
    fn a_copy_that_stays_is_looked_at_right_before_each_of_many() {
        // (three files, four copies of each: 0 to 3, 4 to 7, 8 to 11)
        let Some(lot) = Lot::new("copies", |i| format!("content {}", i / 4)) else { return };
        let node = |i: usize| lot.list[i].0;
        let copy = |i: usize| Copy { node: node(i), id: lot.list[i].1.id, ..copy(0, 0) };
        let list: Vec<_> = (0..3).map(|g| (Group { size: 9, files: (4 * g..4 * g + 4).map(copy).collect() }, HashSet::from([1, 2, 3].map(|i| node(4 * g + i))))).collect();
        struct Hands<'a>(OnDisk<'a>, &'a Lot, Cell<usize>);
        impl Hand for Hands<'_> {
            fn same(&self, size: u64, c: &Copy) -> bool {
                fs::metadata(self.0.tree.path(c.node)).is_ok_and(|m| m.len() == size)
            }
            fn one(&self, size: u64, c: &Copy) -> Result<(), No> {
                self.0.one(size, c)
            }
            fn look(&self, size: u64, c: &Copy, first: bool) -> Option<Checked> {
                self.0.look(size, c, first)
            }
            fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
                self.2.set(self.2.get() + 1);
                if self.2.get() == 1 { fs::rename(self.1.path(4), self.1.dir.join("aside")).unwrap() }
                self.0.many(list, on)
            }
        }
        let m = Moving::of(9);
        let hand = Hands(OnDisk { tree: &lot.tree, run: RefCell::default() }, &lot, Cell::new(0));
        let r = move_by(&list, &m, &hand);
        assert_eq!((lot.went(), m.done()), (vec![1, 2, 3, 9, 10, 11], 9));
        assert_eq!(r.left, [5, 6, 7].map(|i| (node(i), No::Last)));
        assert!(hand.2.get() >= 2 && [0, 5, 6, 7, 8].iter().all(|&i| lot.path(i).exists()));
    }

    #[cfg(not(feature = "trial_bin"))]
    #[test]
    fn a_sequence_goes_together_and_whole() {
        let run = |lot: &Lot, from: usize| {
            let frames: Arc<[Frame]> = (from..from + 5).map(|i| Frame { node: lot.list[i].0, id: lot.list[i].1.id, written: 0, size: lot.list[i].1.size }).collect();
            Copy { node: frames[0].node, id: frames[0].id, frames, ..copy(0, 0) }
        };
        struct Hands<'a>(OnDisk<'a>, &'a Moving, Cell<usize>, Option<PathBuf>, RefCell<Option<fs::File>>);
        impl Hand for Hands<'_> {
            fn same(&self, _: u64, _: &Copy) -> bool { true }
            fn one(&self, size: u64, c: &Copy) -> Result<(), No> { self.0.one(size, c) }
            fn look(&self, size: u64, c: &Copy, first: bool) -> Option<Checked> { self.0.look(size, c, first) }
            fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
                use std::os::windows::fs::OpenOptionsExt;
                self.2.set(self.2.get() + 1);
                self.1.stop();
                if let Some(p) = &self.3 { self.4.replace(Some(fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap())); }
                self.0.many(list, on)
            }
        }
        for held in [false, true] {
            let Some(lot) = Lot::new(if held { "frames-held" } else { "frames" }, |i| format!("frame {}", i % 5)) else { return };
            // (another sequence stays; and a file of its own stands behind, which the stop keeps)
            let list = [(Group { size: 35, files: vec![run(&lot, 0), run(&lot, 5)] }, HashSet::from([lot.list[0].0])), (Group { size: 7, files: [10, 11].map(|i| Copy { node: lot.list[i].0, id: lot.list[i].1.id, ..copy(0, 0) }).into() }, HashSet::from([lot.list[10].0]))];
            let m = Moving::of(6);
            let hand = Hands(OnDisk { tree: &lot.tree, run: RefCell::default() }, &m, Cell::new(0), held.then(|| lot.path(2)), RefCell::default());
            let r = move_by(&list, &m, &hand);
            // a stop in the middle waits for the last frame, and after one that fails no other goes
            assert_eq!((lot.went(), hand.2.get(), m.done()), (if held { vec![0, 1] } else { vec![0, 1, 2, 3, 4] }, 1, 5));
            assert_eq!((r.left.len(), m.take_gone().len(), m.sent()), if held { (1, 0, 14) } else { (0, 5, 35) });
        }
    }

    /// While several go together, how many went and how much that was say the same, and what did not go is in neither sum.
    #[test]
    fn the_size_grows_with_the_number_of_files() {
        const BAD: usize = 4;
        const ODD: usize = 8;
        // (no two are of one size, so that one taken for another is seen)
        let size = |i: usize| 10u64.pow(i as u32 % 6) + i as u64;
        let list: Vec<_> = (0..12).map(|i| (i as NodeId, Checked::for_tests(PathBuf::from(format!("{i}")), FileId { volume: 1, file: i as u64 }, size(i)))).collect();
        /// `BAD` cannot go, and `ODD` was seen in the bin and is said to have gone in part.
        struct Hands<'a>(&'a [(NodeId, Checked)], &'a Moving, RefCell<Vec<(u64, u64)>>);
        impl Way for Hands<'_> {
            fn one(&self, i: usize) -> Result<(), No> { if i == BAD { Err(No::Last) } else { Ok(()) } }
            fn look(&self, i: usize, _: bool) -> Option<Checked> { Some(self.0[i].1.clone()) }
            fn many(&self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
                let mut out: Vec<_> = list.iter().map(|_| None).collect();
                for (k, c) in list.iter().enumerate() {
                    on(On::Before(k)).unwrap();
                    self.2.borrow_mut().push((self.1.done(), self.1.sent()));
                    let i = c.id.file as usize;
                    if i == BAD {
                        out[k] = Some(Err(No::Last));
                        break;
                    }
                    on(On::Went(k)).unwrap();
                    // (told twice it counts once)
                    on(On::Went(k)).unwrap();
                    out[k] = Some(if i == ODD { Err(No::Partly) } else { Ok(()) });
                }
                out
            }
        }
        let m = Moving::of(12);
        let hands = Hands(&list, &m, RefCell::default());
        let r = each_by(&list, &m, &hands);
        // before each file: those before it, without the one that could not go
        let upto = |n: usize| (n as u64, (0..n).filter(|&i| i != BAD).map(size).sum::<u64>());
        assert_eq!(hands.2.take(), (0..12).map(upto).collect::<Vec<_>>());
        let all = (0..12).filter(|&i| i != BAD && i != ODD).map(size).sum::<u64>();
        assert_eq!((m.done(), m.sent(), r.freed, r.gone.len()), (12, all, all, 10));
        assert_eq!(r.left, [(BAD as NodeId, No::Last), (ODD as NodeId, No::Partly)]);
    }

    #[test]
    fn what_goes_too_is_no_version_that_stays() {
        let c = |n: u64| Checked::for_tests(PathBuf::from(format!(r"C:\no such folder\{n}")), FileId { volume: 1, file: n }, 1);
        let asked = |n: u64| Asked { path: c(n).path, id: Some(c(n).id), dir: false, was: None };
        let list = [(1, c(1)), (2, c(2))];
        let stay: Stays = Arc::new(vec![Arc::new(vec![asked(2)]), Arc::new(vec![asked(3)]), Arc::new(vec![asked(4), asked(1)])]);
        let e = Each::new(&list, Some(std::slice::from_ref(&stay)));
        let this = Arc::as_ptr(&stay) as usize;
        assert_eq!(e.leave, HashSet::from([(this, 0), (this, 2)]));
    }
}
