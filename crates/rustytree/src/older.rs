//! Things that were saved again under a higher version number, as the window lists them, and which of their versions are marked to go.
//! Nothing is marked to begin with. A button marks all but the newest ones, but nothing of a group in which something does not fit
//! together (`rustytree_scan::versions`): there a person has to look. One version of each group always stays.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use rustytree_scan::versions::{self, Contents, Group, Warning};
use rustytree_scan::{NodeId, State, Totals, Tree};

use crate::cloud::Here;
use crate::folders::{Sought, Things};
use crate::lang::say;
use crate::queue::Lock;
use crate::recycle;
use crate::text;

/// A line of the list. The numbers are those of a group, and of a version or a warning in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// Over the groups that somebody should look at, by what does not fit in them: how many there are of this kind.
    Reason(Reason, usize),
    Head(usize),
    Warning(usize, usize),
    Version(usize, usize),
    /// In a version that is a folder and unfolded: one of its largest files, and then what else there is.
    Inside(usize, usize, usize),
    More(usize, usize),
    /// So many groups have nothing older than what is kept.
    Quiet(usize),
    /// What is left out of the search.
    LeftOut,
}

/// What does not fit in a group, for the headings of the list, in the order they stand there.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Reason {
    Unfinished,
    Holds,
    OtherNumber,
    OtherNames,
    OlderIsNewer,
    SameTime,
    Twice,
    Unread,
    Synced,
}

impl Reason {
    /// The first thing that does not fit: a group stands under one heading only. `None` when nothing speaks against it.
    fn of(g: &Group<NodeId>) -> Option<Reason> {
        g.warnings.iter().find_map(|w| Some(match w {
            Warning::Unfinished { .. } => Reason::Unfinished,
            Warning::Holds { .. } => Reason::Holds,
            Warning::OtherNumber { .. } => Reason::OtherNumber,
            Warning::OtherNames { .. } => Reason::OtherNames,
            Warning::OlderIsNewer { .. } => Reason::OlderIsNewer,
            Warning::SameTime => Reason::SameTime,
            Warning::Twice { .. } => Reason::Twice,
            Warning::Unread { .. } => Reason::Unread,
            Warning::Synced { .. } => Reason::Synced,
            // (they say nothing against a group: `Warning::blocks`)
            Warning::Missing { .. } | Warning::OwnNumbers { .. } => return None,
        }))
    }

    pub fn words(self) -> &'static str {
        match self {
            Reason::Unfinished => say("The newest looks unfinished"),
            Reason::Holds => say("Files of another version inside"),
            Reason::OtherNumber => say("Another number in the file names"),
            Reason::OtherNames => say("Other file names than before"),
            Reason::OlderIsNewer => say("An older one was changed later"),
            Reason::SameTime => say("All were saved at the same time"),
            Reason::Twice => say("Two have the same number"),
            Reason::Unread => say("Not everything could be read"),
            Reason::Synced => say("Synced with the cloud"),
        }
    }
}

/// The box of a group: how much is marked of what would be marked in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ticked {
    No,
    Part,
    All,
}

impl From<bool> for Ticked {
    fn from(on: bool) -> Ticked {
        if on { Ticked::All } else { Ticked::No }
    }
}

/// A group, and which of its versions Windows, a program or the account needs.
pub struct Found {
    group: Group<NodeId>,
    kept: Vec<bool>,
    /// Of each version that is a folder.
    contents: Vec<Option<Contents<NodeId>>>,
}

/// So many of the largest files of a folder are listed.
const INSIDE: usize = 5;

/// Searches the whole tree. What is in a cloud too (`here`) is for somebody to look at: gone here it is gone there, and for whoever it is
/// shared with. Not on the interface thread.
pub fn search(tree: &Tree, here: &Here) -> Vec<Found> {
    let needed = |ids: &[NodeId]| ids.iter().any(|&n| recycle::kept(&tree.path(n)).is_some());
    let synced = |mut g: Group<NodeId>| {
        let with = g.versions.iter().flat_map(|v| &v.ids).find_map(|&n| here.of_entry(tree, n));
        g.warnings.extend(with.map(|s| Warning::Synced { with: s.to_string() }));
        g
    };
    versions::in_tree(tree).into_iter().map(synced).map(|g| Found {
        kept: g.versions.iter().map(|v| needed(&v.ids)).collect(),
        contents: g.versions.iter().map(|v| v.is_dir.then(|| v.ids.first().map(|&n| versions::contents(tree, n, INSIDE))).flatten()).collect(),
        group: g,
    }).collect()
}

/// What somebody chose in the list, by the numbers of the scan it was chosen in.
pub struct Chosen {
    marks: Vec<(Name<NodeId>, Vec<NodeId>, Vec<Warning>)>,
    /// The groups unfolded, the one whose places the map shows, and those chosen by hand: by their newest versions.
    open: Vec<Name<NodeId>>,
    /// The versions unfolded.
    inside: Vec<Name<NodeId>>,
    shown: Option<Name<NodeId>>,
    by_hand: Vec<Name<NodeId>>,
    checking: bool,
    keep: usize,
}

/// A version: the folder it is in, its name, and whether it is a folder.
type Name<F> = (F, String, bool);

/// The same by path, so that another scan can find it, where every entry has another number.
pub struct Noted {
    /// With what is in each ([`print_of`]) and what did not fit in its group.
    marks: Vec<(Name<PathBuf>, Option<u64>, Vec<Warning>)>,
    open: Vec<Name<PathBuf>>,
    inside: Vec<Name<PathBuf>>,
    shown: Option<Name<PathBuf>>,
    by_hand: Vec<Name<PathBuf>>,
    checking: bool,
    keep: usize,
}

/// What of it is still there and still the same, by the numbers of the new scan.
pub struct Back {
    marks: Vec<NodeId>,
    lost: usize,
    open: Vec<NodeId>,
    inside: Vec<NodeId>,
    shown: Option<NodeId>,
    by_hand: Vec<NodeId>,
    checking: bool,
    keep: usize,
}

/// All versions of what was found, each by its first entry.
pub fn things(found: &[Found]) -> Things {
    found.iter().flat_map(|f| &f.group.versions).filter_map(|v| Some((*v.ids.first()?, v.ids.clone()))).collect()
}

/// One number for all that is in a version: the name, size and time of every file, all levels down. `None` where a folder in it was not
/// read: then nobody can say that it is the same.
fn print_of(tree: &Tree, ids: &[NodeId]) -> Option<u64> {
    let (all, mut sum) = (Totals::default(), 0u64);
    let mut open: Vec<(NodeId, u64)> = ids.iter().map(|&n| (n, 0)).collect();
    while let Some((n, above)) = open.pop() {
        if tree.is_gone(n) {
            continue;
        }
        let t = tree.total(n, &all);
        let mut h = std::hash::DefaultHasher::new();
        (above, tree.name_bytes(n), tree.is_dir(n), t.size, t.mtime).hash(&mut h);
        let h = h.finish();
        // (a sum, for a folder lists its files in no order)
        sum = sum.wrapping_add(h);
        if tree.is_dir(n) {
            if tree.state(n) != Some(State::Listed) {
                return None;
            }
            open.extend(tree.children(n).map(|c| (c, h)));
        }
    }
    Some(sum)
}

impl Chosen {
    /// Writes it down by path. Not on the interface thread.
    pub fn write_down(self, tree: &Tree) -> Noted {
        let name = |(f, name, dir): Name<NodeId>| (tree.path(f), name, dir);
        Noted {
            marks: self.marks.into_iter().map(|(n, ids, w)| (name(n), print_of(tree, &ids), w)).collect(),
            open: self.open.into_iter().map(name).collect(),
            inside: self.inside.into_iter().map(name).collect(),
            shown: self.shown.map(name),
            by_hand: self.by_hand.into_iter().map(name).collect(),
            checking: self.checking,
            keep: self.keep,
        }
    }
}

impl Noted {
    /// Looks for it in another scan and what was found there. A mark comes back only on a version that holds the very same files, is not the
    /// newest one now, and has nothing beside it that did not fit already when it was marked. Not on the interface thread.
    pub fn find(&self, tree: &Tree, found: &[Found]) -> Back {
        let mut at: HashMap<(NodeId, &str, bool), (usize, usize)> = HashMap::new();
        for (g, f) in found.iter().enumerate() {
            for (i, v) in f.group.versions.iter().enumerate() {
                if let Some(p) = v.ids.first().and_then(|&n| tree.parent(n)) {
                    at.insert((p, &v.name, v.is_dir), (g, i));
                }
            }
        }
        let mut folders: HashMap<&PathBuf, Option<NodeId>> = HashMap::new();
        let all = self.marks.iter().map(|m| &m.0).chain(&self.open).chain(&self.inside).chain(&self.shown).chain(&self.by_hand);
        all.for_each(|n| _ = folders.entry(&n.0).or_insert_with(|| tree.find(&n.0)));
        let find = |n: &Name<PathBuf>| at.get(&(folders.get(&n.0).copied().flatten()?, n.1.as_str(), n.2)).copied();
        // (the newest version of its group now)
        let group = |n: &Name<PathBuf>| found[find(n)?.0].group.versions.first()?.ids.first().copied();
        let marks: Vec<NodeId> = self.marks.iter().filter_map(|(n, print, warnings)| {
            let (g, i) = find(n)?;
            let (group, kept) = (&found[g].group, found[g].kept.get(i));
            let v = &group.versions[i];
            let fits = group.warnings.iter().filter(|w| w.blocks()).all(|w| warnings.contains(w));
            let same = print.is_some() && print_of(tree, &v.ids) == *print;
            (fits && same && kept == Some(&false) && v.number != group.versions[0].number).then(|| v.ids.first().copied()).flatten()
        }).collect();
        Back {
            lost: self.marks.len() - marks.len(),
            marks,
            open: self.open.iter().filter_map(group).collect(),
            inside: self.inside.iter().filter_map(|n| find(n).and_then(|(g, i)| found[g].group.versions[i].ids.first().copied())).collect(),
            shown: self.shown.as_ref().and_then(group),
            by_hand: self.by_hand.iter().filter_map(group).collect(),
            checking: self.checking,
            keep: self.keep,
        }
    }
}

/// A version on its way to the bin, and what of its group stays, version by version: that has to be there still when it goes.
pub struct Going {
    /// For the question.
    pub name: String,
    pub ids: Vec<NodeId>,
    pub is_dir: bool,
    pub stay: Arc<Vec<Vec<NodeId>>>,
    /// What does not fit in its group, for the question too.
    pub doubt: String,
}

#[derive(Default)]
pub struct Older {
    found: Vec<Found>,
    /// The tree shown was searched.
    pub done: bool,
    /// By the first entry of a version.
    marks: HashSet<NodeId>,
    /// The button marked all groups: another number to keep then means all of them again, but for those let go by hand since.
    by_button: bool,
    let_go: HashSet<NodeId>,
    /// The groups where somebody chose only some of the older versions: another number to keep takes marks off there and puts none on.
    chosen_by_hand: HashSet<NodeId>,
    /// The number that the list was last laid out for.
    keep: usize,
    listed: Vec<usize>,
    /// So many of those are sure; the doubtful ones follow them, by what does not fit.
    sure: usize,
    quiet: usize,
    pub lines: Vec<Line>,
    /// The groups whose versions are listed, by the first entry of the newest one.
    open: HashSet<NodeId>,
    /// The one opened last: the map shows where its versions are.
    chosen: Option<NodeId>,
    /// Somebody asked for the groups to be looked at, and which kinds of them are folded.
    checking: bool,
    folded: HashSet<Reason>,
    /// The versions that are folders and whose files are listed, by their first entry.
    inside: HashSet<NodeId>,
    group_of: HashMap<NodeId, usize>,
    /// Another one whenever the groups are.
    stamp: u64,
    pub note: Option<String>,
    /// What is on its way to the bin: it has no mark and gets none, and it is none of the versions that stay.
    lock: Rc<Lock>,
    /// What the field over the list found, by the first entry of a version; `None` with nothing in the field. It is about the lines alone:
    /// what is marked stays so, listed or not.
    hits: Option<Rc<HashSet<NodeId>>>,
    /// In the folders where no button marks anything, by the first entry of a version.
    spared: Rc<HashSet<NodeId>>,
    /// Forgotten whenever the list or a mark changes.
    sums: RefCell<Option<Rc<Sums>>>,
}

/// What the groups listed come to when so many versions stay: added up once and not for every picture of the window.
pub struct Sums {
    keep: usize,
    pub frees: (u64, u64),
    pub marked: (u64, u64, u64),
    /// How many versions the button marks, and their size; `None` when they all are marked.
    pub to_mark: Option<(u64, u64)>,
    /// All entries marked, for the map; `None` when nothing is.
    pub on_map: Option<Rc<HashSet<NodeId>>>,
    /// `None` with nothing in the field over the list.
    pub sought: Option<Sought>,
}

impl Older {
    /// All versions found, for whoever looks where they lie.
    pub fn things(&self) -> Things {
        things(&self.found)
    }

    /// Lists only the groups with one of these in them. No mark comes or goes with it.
    pub fn narrow(&mut self, hits: Option<Rc<HashSet<NodeId>>>) {
        self.aim(hits);
        self.fold();
    }

    /// The same for something that is listed only after this.
    pub fn aim(&mut self, hits: Option<Rc<HashSet<NodeId>>>) {
        self.hits = hits;
        self.sums.take();
    }

    /// In these no button marks anything. What is marked in them was marked by hand and stays so.
    pub fn spare(&mut self, spared: HashSet<NodeId>) {
        self.stamp += u64::from(*self.spared != spared);
        self.spared = Rc::new(spared);
        self.sums.take();
    }

    /// Somebody has just said that nothing is to be marked there.
    pub fn unmark_spared(&mut self) {
        self.marks.retain(|n| !self.spared.contains(n));
        self.sums.take();
    }

    pub fn is_spared(&self, g: usize, v: usize) -> bool {
        self.first(g, v).is_some_and(|n| self.spared.contains(&n))
    }

    fn is_hit(&self, g: usize, v: usize) -> bool {
        self.hits.as_ref().is_none_or(|h| self.first(g, v).is_some_and(|n| h.contains(&n)))
    }

    fn has_hit(&self, g: usize) -> bool {
        self.hits.is_none() || (0..self.group(g).map_or(0, |g| g.versions.len())).any(|v| self.is_hit(g, v))
    }

    /// What was found of a group, the marked ones or those that its box would mark.
    fn found_in(&self, g: usize, keep: Option<usize>) -> Vec<NodeId> {
        let hit = |n: &NodeId| self.hits.as_ref().is_none_or(|h| h.contains(n));
        match keep {
            // (where something does not fit it has no box until somebody looks into it)
            Some(keep) if self.ticked(g, keep).is_some() => self.older_in(g, keep).into_iter().filter(|n| hit(n) && !self.marks.contains(n)).collect(),
            Some(_) => Vec::new(),
            None => (0..self.group(g).map_or(0, |g| g.versions.len())).filter_map(|v| self.first(g, v)).filter(|n| hit(n) && self.marks.contains(n)).collect(),
        }
    }

    /// Marks of what was found the versions that the button would mark.
    pub fn mark_found(&mut self, keep: usize) {
        for g in self.in_view().to_vec() {
            let these = self.found_in(g, Some(keep));
            if !these.is_empty() {
                self.marks.extend(these);
                self.remember(g);
            }
        }
        self.sums.take();
    }

    pub fn unmark_found(&mut self) {
        for g in self.in_view().to_vec() {
            let these = self.found_in(g, None);
            if !these.is_empty() {
                these.iter().for_each(|n| _ = self.marks.remove(n));
                self.remember(g);
            }
        }
        self.sums.take();
    }

    fn sought(&self, keep: usize) -> Option<Sought> {
        self.hits.as_ref()?;
        let shown: Vec<usize> = self.in_view().iter().copied().filter(|&g| self.has_hit(g)).collect();
        let marked: usize = shown.iter().map(|&g| self.marked_in(g)).sum();
        Some(Sought {
            groups: (shown.len(), self.in_view().len()),
            hidden: self.marked().0.saturating_sub(marked as u64),
            marks: shown.iter().any(|&g| !self.found_in(g, Some(keep)).is_empty()),
            unmarks: shown.iter().any(|&g| !self.found_in(g, None).is_empty()),
        })
    }

    /// These are on their way to the bin, or not any more.
    pub fn lock(&mut self, lock: Rc<Lock>) {
        self.stamp += u64::from(!(self.lock.is_empty() && lock.is_empty()));
        self.lock = lock;
        if !self.lock.is_empty() {
            let lock = self.lock.clone();
            self.marks.retain(|&n| !lock.has(n));
        }
        self.sums.take();
    }

    pub fn is_going(&self, g: usize, v: usize) -> bool {
        !self.lock.is_empty() && self.group(g).and_then(|g| g.versions.get(v)).is_some_and(|v| v.ids.iter().any(|&n| self.lock.has(n)))
    }

    /// Whether one of a group is on its way.
    pub fn some_go(&self, g: usize) -> bool {
        !self.lock.is_empty() && (0..self.group(g).map_or(0, |g| g.versions.len())).any(|v| self.is_going(g, v))
    }

    /// Marks these again, as far as one version still stays: they did not go.
    pub fn mark_these(&mut self, nodes: &HashSet<NodeId>) {
        for g in self.listed.clone() {
            for v in 0..self.group(g).map_or(0, |g| g.versions.len()) {
                if self.first(g, v).is_some_and(|n| nodes.contains(&n)) {
                    self.set(g, v, true);
                }
            }
        }
    }

    /// The versions older than the `keep` newest numbers, by their places: [`Group::older`], with what is on its way as good as gone.
    fn older_ones(&self, g: usize, keep: usize) -> Vec<usize> {
        let Some(group) = self.group(g) else { return Vec::new() };
        let from = group.versions.len() - group.older(keep).len();
        if !self.some_go(g) {
            return (from..group.versions.len()).collect();
        }
        let (mut numbers, mut last) = (0, None);
        (0..group.versions.len()).filter(|&v| !self.is_going(g, v)).filter(|&v| {
            let number = &group.versions[v].number;
            if last != Some(number) {
                (numbers, last) = (numbers + 1, Some(number));
            }
            numbers > keep.max(1)
        }).collect()
    }

    /// For the map, version by version: whether it could go or is on its way. What no button marks stays.
    pub fn leaves(&self, g: usize, keep: usize) -> Vec<bool> {
        let older = self.older_ones(g, keep);
        (0..self.group(g).map_or(0, |g| g.versions.len())).map(|v| self.is_going(g, v) || older.contains(&v) && !self.is_spared(g, v) && !self.is_kept(g, v)).collect()
    }

    pub fn sums(&self, keep: usize) -> Rc<Sums> {
        let mut now = self.sums.borrow_mut();
        now.take_if(|s| s.keep != keep);
        now.get_or_insert_with(|| Rc::new(Sums { keep, frees: self.frees(keep), marked: self.marked(), to_mark: self.left_to_mark(keep), on_map: self.on_map().map(Rc::new), sought: self.sought(keep) })).clone()
    }

    /// What is marked and unfolded, to find it again after another scan.
    pub fn chosen_now(&self) -> Chosen {
        let name = |g: usize, v: usize| {
            let group = self.group(g)?;
            group.versions.get(v).map(|v| (group.folder, v.name.clone(), v.is_dir))
        };
        let of = |keys: &HashSet<NodeId>| (0..self.found.len()).filter(|&g| self.key(g).is_some_and(|n| keys.contains(&n))).filter_map(|g| name(g, 0)).collect();
        let marks = (0..self.found.len()).filter(|_| self.has_marks()).flat_map(|g| {
            let group = &self.found[g].group;
            (0..group.versions.len()).filter(move |&v| self.is_marked(g, v)).filter_map(move |v| Some((name(g, v)?, group.versions[v].ids.clone(), group.warnings.clone())))
        }).collect();
        let shown = self.chosen.and_then(|n| (0..self.found.len()).find(|&g| self.key(g) == Some(n))).and_then(|g| name(g, 0));
        let inside = (0..self.found.len()).filter(|_| !self.inside.is_empty()).flat_map(|g| (0..self.found[g].group.versions.len()).map(move |v| (g, v))).filter(|&(g, v)| self.is_unfolded(g, v)).filter_map(|(g, v)| name(g, v)).collect();
        Chosen { marks, open: of(&self.open), inside, shown, by_hand: of(&self.chosen_by_hand), checking: self.checking, keep: self.keep }
    }

    /// After another scan: what was chosen before it is chosen again, as far as it is still the same. The list is to be laid out after it.
    /// The number that was to be kept then.
    pub fn take_back(&mut self, b: Back) -> usize {
        let at: HashMap<NodeId, (usize, usize)> = (0..self.found.len()).flat_map(|g| (0..self.found[g].group.versions.len()).map(move |v| (g, v))).filter_map(|(g, v)| Some((self.first(g, v)?, (g, v)))).collect();
        self.keep = b.keep;
        let mut lost = b.lost;
        for n in b.marks {
            if !at.get(&n).is_some_and(|&(g, v)| self.set(g, v, true) && self.is_marked(g, v)) {
                lost += 1;
            }
        }
        self.open.extend(b.open);
        self.inside.extend(b.inside);
        self.chosen = b.shown.or(self.chosen);
        self.chosen_by_hand.extend(b.by_hand);
        self.checking |= b.checking;
        self.note = match lost {
            0 => None,
            1 => Some(say("1 mark was not kept: those files have changed.").into()),
            n => Some(say("{n} marks were not kept: those files have changed.").replace("{n}", &text::count(n as u64))),
        };
        self.sums.take();
        b.keep
    }

    /// Takes what a search found. Marks stay on what is still there.
    pub fn take(&mut self, found: Vec<Found>) {
        let there: HashSet<NodeId> = found.iter().flat_map(|f| &f.group.versions).filter_map(|v| v.ids.first().copied()).collect();
        self.marks.retain(|n| there.contains(n));
        self.open.retain(|n| there.contains(n));
        self.inside.retain(|n| there.contains(n));
        self.let_go.retain(|n| there.contains(n));
        self.chosen_by_hand.retain(|n| there.contains(n));
        (self.found, self.done) = (found, true);
        // (`lay` lists it, and until then nothing is: the old places are other groups now, or none)
        (self.listed, self.sure, self.quiet) = (Vec::new(), 0, 0);
        (self.lines, self.group_of) = (Vec::new(), HashMap::new());
        // (whoever hands this over says both anew: another scan has other numbers)
        (self.hits, self.spared) = (None, Rc::default());
        self.stamp += 1;
        self.sums.take();
    }

    /// Leaves out the versions that went meanwhile. The groups keep their numbers; the next search sets right what is said of them.
    pub fn drop_gone(&mut self, tree: &Tree) {
        let is_gone = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| tree.is_gone(n));
        for f in &mut self.found {
            let stays: Vec<bool> = f.group.versions.iter().map(|v| !v.ids.iter().all(|&n| is_gone(n))).collect();
            if stays.iter().all(|s| *s) {
                continue;
            }
            self.stamp += 1;
            let newest = |f: &Found| f.group.versions.first().and_then(|v| v.ids.first()).copied();
            let before = newest(f);
            let mut at = stays.iter();
            f.group.versions.retain(|_| at.next() == Some(&true));
            let mut at = stays.iter();
            f.kept.retain(|_| at.next() == Some(&true));
            let mut at = stays.iter();
            f.contents.retain(|_| at.next() == Some(&true));
            // (a group is known by its newest version)
            if let (Some(old), Some(new)) = (before, newest(f)) && old != new {
                for known in [&mut self.open, &mut self.let_go, &mut self.chosen_by_hand] {
                    if known.remove(&old) {
                        known.insert(new);
                    }
                }
                self.chosen = self.chosen.map(|n| if n == old { new } else { n });
            }
        }
        self.sums.take();
    }

    /// Lists the groups that `passes` lets through and that have something older than the `keep` newest versions, by what they would free,
    /// and those to be looked at apart from them. What is not listed is not marked.
    pub fn lay(&mut self, keep: usize, passes: impl Fn(&Group<NodeId>) -> bool) {
        // (before a mark goes and the number is another one: afterwards such a group can look as if all of it were marked, or nothing)
        let by_hand: Vec<NodeId> = (0..self.found.len()).filter(|&g| self.is_in_part(g)).filter_map(|g| self.key(g)).collect();
        self.chosen_by_hand.extend(by_hand);
        self.keep = keep;
        let (mut listed, mut quiet) = (Vec::new(), 0);
        for (i, f) in self.found.iter().enumerate().filter(|(_, f)| passes(&f.group)) {
            if f.group.older(keep).is_empty() { quiet += 1 } else { listed.push(i) }
        }
        listed.sort_by_cached_key(|&i| {
            let g = &self.found[i].group;
            (Reason::of(g), std::cmp::Reverse(freed(g, keep)), i)
        });
        let left: HashSet<NodeId> = listed.iter().flat_map(|&i| &self.found[i].group.versions).filter_map(|v| v.ids.first().copied()).collect();
        self.marks.retain(|n| left.contains(n));
        self.sure = listed.iter().filter(|&&i| !self.found[i].group.is_doubtful()).count();
        self.group_of = listed.iter().flat_map(|&i| self.found[i].group.versions.iter().flat_map(|v| &v.ids).map(move |&n| (n, i))).collect();
        // (with every new map it is laid out again, and mostly comes to the same)
        self.stamp += u64::from(self.listed != listed);
        (self.listed, self.quiet) = (listed, quiet);
        self.fold();
    }

    /// The lines, by which groups are open.
    fn fold(&mut self) {
        self.sums.take();
        let reason = |i: usize| Reason::of(&self.found[i].group);
        let mut lines = Vec::new();
        let shown: Vec<usize> = self.in_view().iter().copied().filter(|&g| self.has_hit(g)).collect();
        for of in shown.chunk_by(|a, b| reason(*a) == reason(*b)) {
            if let Some(r) = reason(of[0]) {
                lines.push(Line::Reason(r, of.len()));
                // (what somebody looks for is not to be under a heading)
                if self.is_folded(r) && self.hits.is_none() {
                    continue;
                }
            }
            for &i in of {
                lines.push(Line::Head(i));
                if !self.is_open(i) {
                    continue;
                }
                let g = &self.found[i].group;
                lines.extend((0..g.warnings.len()).map(|w| Line::Warning(i, w)));
                for v in 0..g.versions.len() {
                    lines.push(Line::Version(i, v));
                    if let Some(c) = self.contents(i, v).filter(|_| self.is_unfolded(i, v)) {
                        lines.extend((0..c.largest.len()).map(|k| Line::Inside(i, v, k)));
                        lines.extend((c.more > 0).then_some(Line::More(i, v)));
                    }
                }
            }
        }
        self.lines = lines;
        if self.hits.is_some() {
            return;
        }
        if self.quiet > 0 {
            self.lines.push(Line::Quiet(self.quiet));
        }
        self.lines.push(Line::LeftOut);
    }

    fn key(&self, g: usize) -> Option<NodeId> {
        self.first(g, 0)
    }

    pub fn is_open(&self, g: usize) -> bool {
        self.key(g).is_some_and(|n| self.open.contains(&n))
    }

    /// Unfolds a group, which chooses it, or folds it.
    pub fn open(&mut self, g: usize, on: bool) {
        let Some(n) = self.key(g) else { return };
        if on {
            self.open.insert(n);
            self.chosen = Some(n);
        } else {
            self.open.remove(&n);
            self.chosen.take_if(|c| *c == n);
        }
        self.fold();
    }

    /// The arrow keys came to the group, or to a line in it: the map shows its versions.
    pub fn choose(&mut self, g: usize) {
        self.chosen = self.key(g);
    }

    /// An arrow went on outside the list, to something of this group or of none: the map shows the versions of no other one then.
    pub fn leave(&mut self, to: Option<usize>) {
        if self.chosen() != to {
            self.chosen = None;
        }
    }

    /// What a version holds, when it is a folder with something in it.
    pub fn contents(&self, g: usize, v: usize) -> Option<&Contents<NodeId>> {
        self.found.get(g)?.contents.get(v)?.as_ref().filter(|c| !c.largest.is_empty())
    }

    pub fn is_unfolded(&self, g: usize, v: usize) -> bool {
        self.first(g, v).is_some_and(|n| self.inside.contains(&n))
    }

    /// Lists the largest files of a version that is a folder, or folds it.
    pub fn unfold(&mut self, g: usize, v: usize, on: bool) {
        let Some(n) = self.first(g, v) else { return };
        if on { self.inside.insert(n) } else { self.inside.remove(&n) };
        self.fold();
    }

    /// The picture or film that shows what is in a version, when it is this folder.
    pub fn picture(&self, n: NodeId) -> Option<NodeId> {
        let g = self.group_of(n)?;
        let v = (0..self.group(g)?.versions.len()).find(|&v| self.first(g, v) == Some(n))?;
        self.contents(g, v)?.picture
    }

    /// The entries have other numbers now.
    pub fn fold_all(&mut self) {
        self.open.clear();
        self.inside.clear();
        (self.by_button, self.let_go, self.chosen_by_hand) = (false, HashSet::new(), HashSet::new());
        self.chosen = None;
        self.fold();
    }

    /// The group whose versions the map shows.
    pub fn chosen(&self) -> Option<usize> {
        self.chosen.and_then(|n| self.group_of(n))
    }

    /// The group listed that this entry is a version of.
    pub fn group_of(&self, n: NodeId) -> Option<usize> {
        self.group_of.get(&n).copied()
    }

    /// How many groups somebody should look at.
    pub fn doubtful(&self) -> usize {
        self.listed.len() - self.sure
    }

    /// How many the button may mark.
    pub fn sure(&self) -> usize {
        self.sure
    }

    /// The groups to be looked at are listed, and not the others. (With nothing on the side that was asked for it is the other one.)
    pub fn is_checking(&self) -> bool {
        if self.checking { self.doubtful() > 0 } else { self.sure == 0 && self.doubtful() > 0 }
    }

    pub fn check(&mut self, on: bool) {
        self.checking = on;
        if self.chosen().and_then(|g| self.group(g)).is_some_and(|g| g.is_doubtful() != on) {
            self.chosen = None;
        }
        self.fold();
    }

    /// The groups of the side that is listed.
    fn in_view(&self) -> &[usize] {
        let (sure, doubtful) = self.listed.split_at(self.sure);
        if self.is_checking() { doubtful } else { sure }
    }

    pub fn is_folded(&self, r: Reason) -> bool {
        self.folded.contains(&r)
    }

    /// Lists the groups under a heading, or only the heading.
    pub fn fold_reason(&mut self, r: Reason, on: bool) {
        if on { self.folded.insert(r) } else { self.folded.remove(&r) };
        self.fold();
    }

    /// Unfolds the group and says in which line it is.
    pub fn show(&mut self, g: usize) -> Option<usize> {
        let reason = Reason::of(self.group(g)?);
        self.checking = reason.is_some();
        reason.iter().for_each(|r| _ = self.folded.remove(r));
        self.open(g, true);
        self.lines.iter().position(|l| *l == Line::Head(g))
    }

    /// The search is over and there is no group anywhere.
    pub fn is_empty(&self) -> bool {
        self.done && self.found.is_empty()
    }

    pub fn group(&self, g: usize) -> Option<&Group<NodeId>> {
        self.found.get(g).map(|f| &f.group)
    }

    /// Whether these entries are, or have among them, all of the newest version of a group: of how many versions.
    pub fn newest_of(&self, going: &[NodeId]) -> Option<usize> {
        (0..self.found.len()).find_map(|g| {
            // (what is on its way before it is as good as gone)
            let all = &self.found[g].group.versions;
            let versions: Vec<_> = (0..all.len()).filter(|&v| self.lock.is_empty() || !self.is_going(g, v)).map(|v| &all[v]).collect();
            let mut newest = versions.iter().take_while(|v| v.number == versions[0].number);
            (versions.len() > 1 && newest.any(|v| !v.ids.is_empty() && v.ids.iter().all(|n| going.contains(n)))).then_some(versions.len())
        })
    }

    pub fn is_kept(&self, g: usize, v: usize) -> bool {
        self.found.get(g).and_then(|f| f.kept.get(v)).copied().unwrap_or(true)
    }

    fn first(&self, g: usize, v: usize) -> Option<NodeId> {
        self.group(g)?.versions.get(v)?.ids.first().copied()
    }

    pub fn is_marked(&self, g: usize, v: usize) -> bool {
        self.first(g, v).is_some_and(|n| self.marks.contains(&n))
    }

    pub fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// The newest version of a group. Drawing over its box does not mark it, only a click on it does: drawn over a whole group, all but
    /// the oldest would go.
    pub fn is_newest(&self, g: usize, v: usize) -> bool {
        self.group(g).is_some_and(|g| g.versions.get(v).is_some_and(|x| x.number == g.versions[0].number))
    }

    /// Marks a version or takes its mark off. False when it is the last one of its group without a mark: that one stays.
    pub fn set(&mut self, g: usize, v: usize, on: bool) -> bool {
        let Some(n) = self.first(g, v).filter(|_| !self.is_kept(g, v)) else { return true };
        self.sums.take();
        let all = self.group(g).map_or(0, |g| g.versions.len());
        let going = self.is_going(g, v);
        let may = !on || going || (0..all).any(|i| i != v && !self.is_marked(g, i) && !self.is_going(g, i));
        match on {
            false => _ = self.marks.remove(&n),
            true if may && !going => _ = self.marks.insert(n),
            true => {}
        }
        self.remember(g);
        may
    }

    /// Whether somebody let go of the whole group.
    fn remember(&mut self, g: usize) {
        let Some(n) = self.key(g) else { return };
        self.chosen_by_hand.remove(&n);
        if self.marked_in(g) == 0 { self.let_go.insert(n) } else { self.let_go.remove(&n) };
    }

    /// Some of it is marked, and not all that is older than the number says.
    fn is_in_part(&self, g: usize) -> bool {
        self.marked_in(g) > 0 && {
            let all = self.older_in(g, self.keep);
            all.is_empty() || all.iter().any(|n| !self.marks.contains(n))
        }
    }

    /// What its box marks: all but the `keep` newest, and none that is needed or in a folder that is spared. (In a doubtful one too: there
    /// somebody looks at it.)
    fn older_in(&self, g: usize, keep: usize) -> Vec<NodeId> {
        let Some(f) = self.found.get(g) else { return Vec::new() };
        self.older_ones(g, keep).into_iter().filter(|&v| f.kept.get(v) == Some(&false)).filter_map(|v| f.group.versions[v].ids.first().copied()).filter(|n| !self.spared.contains(n)).collect()
    }

    /// The box of a group. `None` where it has none: nothing in it may go, or something does not fit and nobody has unfolded it.
    pub fn ticked(&self, g: usize, keep: usize) -> Option<Ticked> {
        if self.group(g)?.is_doubtful() && !self.is_open(g) {
            return None;
        }
        let all = self.older_in(g, keep);
        (!all.is_empty()).then(|| match self.marked_in(g) {
            0 => Ticked::No,
            _ if all.iter().all(|n| self.marks.contains(n)) => Ticked::All,
            _ => Ticked::Part,
        })
    }

    /// Its box is pressed: exactly what it stands for is marked, or nothing in the group.
    pub fn set_group(&mut self, g: usize, keep: usize, on: bool) {
        let ids: Vec<NodeId> = self.group(g).into_iter().flat_map(|g| &g.versions).filter_map(|v| v.ids.first().copied()).collect();
        ids.iter().for_each(|n| _ = self.marks.remove(n));
        if on {
            self.marks.extend(self.older_in(g, keep));
        }
        self.remember(g);
        self.sums.take();
    }

    pub fn mark_only(&mut self, g: usize, keep: usize) {
        self.clear();
        self.set_group(g, keep, true);
    }

    /// Lets go of a group and of all that are listed after it on the same side.
    pub fn unmark_from(&mut self, g: usize) {
        for i in self.in_view().iter().copied().skip_while(|&i| i != g).collect::<Vec<_>>() {
            self.set_group(i, 1, false);
        }
    }

    /// Another number of versions stays: the marks follow it, in the groups that have any, and after the button in all but those let go.
    /// Where somebody chose only some versions, the mark goes from what stays now, and nothing is marked that nobody marked.
    pub fn mark_again(&mut self, keep: usize) {
        for g in self.listed.clone() {
            let Some(n) = self.key(g) else { continue };
            if self.chosen_by_hand.contains(&n) {
                // (also what somebody marked by hand in a folder that is spared)
                let older: Vec<NodeId> = self.older_ones(g, keep).into_iter().filter_map(|v| self.first(g, v)).collect();
                let stay: Vec<NodeId> = self.group(g).into_iter().flat_map(|g| &g.versions).filter_map(|v| v.ids.first().copied()).filter(|n| !older.contains(n)).collect();
                stay.iter().for_each(|n| _ = self.marks.remove(n));
                self.sums.take();
                continue;
            }
            let sure = !self.group(g).is_some_and(|g| g.is_doubtful());
            if self.marked_in(g) > 0 || self.by_button && sure && !self.let_go.contains(&n) {
                self.set_group(g, keep, true);
                // (with nothing older than that nobody let go of it)
                self.let_go.remove(&n);
            }
        }
    }

    /// All but the `keep` newest versions of every group listed, and none where something has to be checked.
    fn to_mark(&self, keep: usize) -> impl Iterator<Item = NodeId> {
        self.listed.iter().filter(|&&i| self.group(i).is_some_and(|g| !g.is_doubtful())).flat_map(move |&i| self.older_in(i, keep))
    }

    /// What [`mark_all`](Self::mark_all) marks: how many versions, and their size. `None` when nothing would change.
    fn left_to_mark(&self, keep: usize) -> Option<(u64, u64)> {
        let all: HashSet<NodeId> = self.to_mark(keep).collect();
        (!all.is_subset(&self.marks)).then(|| {
            let sizes = self.listed.iter().filter_map(|&i| self.group(i)).flat_map(|g| &g.versions).filter(|v| v.ids.first().is_some_and(|n| all.contains(n))).map(|v| v.size);
            (all.len() as u64, sizes.fold(0, |a, s| s.saturating_add(a)))
        })
    }

    pub fn marked_in(&self, g: usize) -> usize {
        (0..self.group(g).map_or(0, |g| g.versions.len())).filter(|&v| self.is_marked(g, v)).count()
    }

    pub fn mark_all(&mut self, keep: usize) {
        self.marks = self.to_mark(keep).collect();
        (self.by_button, self.let_go, self.chosen_by_hand) = (true, HashSet::new(), HashSet::new());
        self.sums.take();
    }

    pub fn clear(&mut self) {
        self.marks.clear();
        (self.by_button, self.let_go, self.chosen_by_hand) = (false, HashSet::new(), HashSet::new());
        self.sums.take();
    }

    /// Takes the mark off the version with this entry: it cannot go.
    pub fn unmark(&mut self, id: NodeId) {
        let first = self.found.iter().flat_map(|f| &f.group.versions).find(|v| v.ids.contains(&id)).and_then(|v| v.ids.first().copied());
        first.iter().for_each(|n| _ = self.marks.remove(n));
        // (and another number does not mark it again)
        let group = first.and_then(|n| (0..self.found.len()).find(|&g| self.group(g).is_some_and(|x| x.versions.iter().any(|v| v.ids.first() == Some(&n)))));
        self.chosen_by_hand.extend(group.and_then(|g| self.key(g)));
        self.sums.take();
    }

    fn marked_ones(&self) -> impl Iterator<Item = (usize, &Found, Vec<usize>)> {
        self.marked_in_groups(None)
    }

    fn marked_in_groups(&self, only: Option<usize>) -> impl Iterator<Item = (usize, &Found, Vec<usize>)> {
        self.listed.iter().filter(move |&&i| only.is_none_or(|o| o == i)).filter_map(|&i| {
            let of: Vec<usize> = (0..self.found.get(i)?.group.versions.len()).filter(|&v| self.is_marked(i, v)).collect();
            (!of.is_empty()).then(|| (i, &self.found[i], of))
        })
    }

    /// How many versions are marked, the files in them, and their size.
    pub fn marked(&self) -> (u64, u64, u64) {
        self.marked_ones().flat_map(|(_, f, of)| of.into_iter().map(|v| &f.group.versions[v])).fold((0, 0, 0), |a, v| (a.0 + 1, a.1 + v.files, a.2 + v.size))
    }

    /// What the listed groups could free: those that fit together, and those to be checked first.
    pub fn frees(&self, keep: usize) -> (u64, u64) {
        self.listed.iter().filter_map(|&i| Some((i, self.group(i)?))).fold((0, 0), |(sure, check), (i, g)| {
            let frees = self.older_ones(i, keep).into_iter().fold(0u64, |a, v| a.saturating_add(g.versions[v].size));
            if g.is_doubtful() { (sure, check + frees) } else { (sure + frees, check) }
        })
    }

    /// The groups listed, on both sides.
    pub fn listed(&self) -> impl Iterator<Item = usize> + '_ {
        self.listed.iter().copied()
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn groups(&self) -> usize {
        self.listed.len()
    }

    /// The marked versions, of all groups or `only` of this one.
    pub fn to_move(&self, tree: &Tree, only: Option<usize>) -> Vec<Going> {
        let mut out = Vec::new();
        for (g, f, of) in self.marked_in_groups(only) {
            // (folders called by their number alone: "v02" says nothing without the folder around it)
            let around = plain(&f.group.title).is_none().then(|| tree.path(f.group.folder).file_name().map(|n| n.to_string_lossy().into_owned())).flatten();
            let name = |v: usize| {
                let name = &f.group.versions[v].name;
                around.as_ref().map_or_else(|| name.clone(), |a| format!("{a}\\{name}"))
            };
            let stay = Arc::new(f.group.versions.iter().enumerate().filter(|(i, _)| !of.contains(i) && !self.is_going(g, *i)).map(|(_, v)| v.ids.clone()).collect::<Vec<_>>());
            let doubt = doubts(f);
            out.extend(of.iter().map(|&v| Going { name: name(v), ids: f.group.versions[v].ids.clone(), is_dir: f.group.versions[v].is_dir, stay: stay.clone(), doubt: doubt.clone() }));
        }
        out
    }

    /// For the map, where whatever is marked stands out.
    fn on_map(&self) -> Option<HashSet<NodeId>> {
        // (also what is on its way)
        let going = self.listed.iter().filter(|_| !self.lock.is_empty()).flat_map(|&g| (0..self.found[g].group.versions.len()).filter(move |&v| self.is_going(g, v)).flat_map(move |v| self.found[g].group.versions[v].ids.iter().copied()));
        let all: HashSet<NodeId> = self.marked_ones().flat_map(|(_, f, of)| of.into_iter().flat_map(|v| f.group.versions[v].ids.iter().copied())).chain(going).collect();
        (!all.is_empty()).then_some(all)
    }
}

/// What does not fit in a group, all of it in one line.
fn doubts(f: &Found) -> String {
    f.group.warnings.iter().filter(|w| w.blocks()).map(words).collect::<Vec<_>>().join(" · ")
}

/// What a group is called: its title without the place of the number (`film_v#.mp4`: `film.mp4`). `None` when nothing is left, as for
/// folders that are called by their number alone.
pub fn plain(title: &str) -> Option<String> {
    let Some((before, after)) = title.split_once('#') else { return Some(title.into()) };
    let is_end = |c: char| matches!(c, ' ' | '_' | '-' | '.' | '(' | '[');
    // (`film v 2`, `film version_2`: something can stand between the word and the number)
    let before = before.trim_end_matches(is_end);
    let word = before.len() - before.chars().rev().take_while(char::is_ascii_alphabetic).count();
    let short = if ["v", "ver", "version", "rev"].iter().any(|w| before[word..].eq_ignore_ascii_case(w)) { &before[..word] } else { before };
    let stem = short.trim_end_matches(is_end);
    (!stem.is_empty()).then(|| format!("{stem}{}", after.trim_start_matches([')', ']'])))
}

fn freed(g: &Group<NodeId>, keep: usize) -> u64 {
    g.older(keep).iter().fold(0, |a, v| v.size.saturating_add(a))
}

/// What it means that something is in a cloud too.
pub fn synced_words(service: &str) -> String {
    say("Also in the cloud ({service}). What is deleted here is deleted there too, also for the people it is shared with.").replace("{service}", service)
}

/// What does not fit, for the user.
pub fn words(w: &Warning) -> String {
    match w {
        Warning::OtherNumber { of, says, count, files } => {
            say("{version}: {items} have {other} in their names").replace("{version}", of).replace("{items}", &text::files_of(*count, *files)).replace("{other}", says)
        }
        Warning::OtherNames { of } => say("The names in {version} are not those of the other versions").replace("{version}", of),
        Warning::Holds { of, others } => say("{version} also holds {items}").replace("{version}", of).replace("{items}", &others.join(", ")),
        Warning::OwnNumbers { of, others } => say("{version} has files with numbers of their own: {items}").replace("{version}", of).replace("{items}", &others.join(", ")),
        Warning::Synced { with } => synced_words(with),
        Warning::Twice { a, b } => say("{version} and {other} are the same number").replace("{version}", a).replace("{other}", b),
        Warning::Unfinished { newest, of, files, size, missing, before, before_files, before_size } => {
            // (by what gives it away)
            let (this, that) = match () {
                _ if *missing > 0 => (text::files_of(*files, files.saturating_add(*missing)), text::files(*before_files)),
                _ if files != before_files => (text::files(*files), text::files(*before_files)),
                _ => (text::size(*size), text::size(*before_size)),
            };
            // (which files, or the numbers contradict those of the whole version beside them)
            let words = if of.is_empty() { say("{version} looks unfinished: {items}, and {other} has {more}").to_string() } else { say("{version} looks unfinished: {items} of {kind}, and {other} has {more}").replace("{kind}", of) };
            words.replace("{version}", newest).replace("{items}", &this).replace("{other}", before).replace("{more}", &that)
        }
        Warning::OlderIsNewer { older, newer } => say("{version} was changed later than {other}").replace("{version}", older).replace("{other}", newer),
        Warning::SameTime => say("All were saved at the same time").to_string(),
        Warning::Unread { of } => say("Not all of {version} could be read").replace("{version}", of),
        Warning::Missing { numbers } => say("Not there: {items}").replace("{items}", &numbers.iter().map(|n| format!("v{n}")).collect::<Vec<_>>().join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::versions::Version;

    fn version(n: u32, ids: &[NodeId], size: u64) -> Version<NodeId> {
        Version { number: vec![n], label: format!("v{n}"), name: format!("a_v{n}.mp4"), is_dir: false, ids: ids.to_vec(), files: ids.len() as u64, size, mtime: 0 }
    }

    /// A group of versions, the newest first, each one file of 10 bytes.
    fn found(ids: &[NodeId], warnings: Vec<Warning>, kept: &[usize]) -> Found {
        let n = ids.len() as u32;
        let versions = ids.iter().enumerate().map(|(i, &id)| version(n - i as u32, &[id], 10)).collect();
        Found { group: Group { title: "a_v#.mp4".into(), folder: 0, versions, warnings }, kept: (0..ids.len()).map(|i| kept.contains(&i)).collect(), contents: vec![None; ids.len()] }
    }

    fn older(found: Vec<Found>, keep: usize) -> Older {
        let mut o = Older::default();
        o.take(found);
        o.lay(keep, |_| true);
        o
    }

    fn marks(o: &Older) -> Vec<NodeId> {
        let mut m: Vec<_> = o.marks.iter().copied().collect();
        m.sort_unstable();
        m
    }

    fn doubt() -> Warning {
        Warning::Twice { a: "v3".into(), b: "v03".into() }
    }

    #[test]
    fn versions_that_went_leave_the_list_and_the_others_stay() {
        let d = std::env::temp_dir().join(format!("rustytree-leave-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for i in 1..=5 {
            std::fs::write(d.join(format!("a_v{i}.mp4")), "x").unwrap();
        }
        let (tree, _) = rustytree_scan::Scan::start(&d, rustytree_scan::Options::default()).wait().unwrap();
        let n = |i: usize| tree.find(&d.join(format!("a_v{i}.mp4"))).unwrap();
        let mut o = older(vec![found(&[n(5), n(4), n(3), n(2), n(1)], vec![], &[])], 1);
        o.open(0, true);
        for i in [1, 2, 5] {
            tree.forget(n(i));
        }
        o.drop_gone(&tree);
        o.lay(1, |_| true);
        let left: Vec<_> = o.found[0].group.versions.iter().map(|v| v.ids[0]).collect();
        assert_eq!((left, o.found[0].kept.len(), o.found[0].contents.len()), (vec![n(4), n(3)], 2, 2));
        // (unfolded as it was, though another one is the newest now)
        assert!(o.lines.starts_with(&[Line::Head(0), Line::Version(0, 0), Line::Version(0, 1)]), "{:?}", o.lines);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_goes_has_a_name_that_says_what_it_is() {
        let d = std::env::temp_dir().join(format!("rustytree-names-{}", std::process::id()));
        for n in ["shot_v01", "shot_v02", r"comp\v01", r"comp\v02"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            std::fs::write(d.join(n).join("a.txt"), "x").unwrap();
        }
        let (tree, _) = rustytree_scan::Scan::start(&d, rustytree_scan::Options::default()).wait().unwrap();
        let n = |p: &str| tree.find(&d.join(p)).unwrap();
        let of = |title: &str, folder: NodeId, names: [&str; 2], ids: [NodeId; 2]| {
            let mut f = found(&ids, vec![], &[]);
            (f.group.title, f.group.folder) = (title.into(), folder);
            f.group.versions.iter_mut().zip(names).for_each(|(v, n)| v.name = n.into());
            f
        };
        let mut o = older(vec![of("shot_v#", 0, ["shot_v02", "shot_v01"], [n("shot_v02"), n("shot_v01")]), of("v#", n("comp"), ["v02", "v01"], [n(r"comp\v02"), n(r"comp\v01")])], 1);
        o.mark_all(1);
        let mut names: Vec<_> = o.to_move(&tree, None).into_iter().map(|g| g.name).collect();
        names.sort();
        assert_eq!(names, [r"comp\v01", "shot_v01"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_newest_version_is_known_before_it_goes_alone() {
        let mut two = found(&[20, 21], vec![], &[]);
        // (numbered files: a version of several entries, and only all of them are the version)
        two.group.versions[0].ids = vec![20, 22, 23];
        let o = older(vec![found(&[1, 2, 3], vec![], &[]), two, found(&[30], vec![], &[])], 1);
        assert_eq!([o.newest_of(&[1]), o.newest_of(&[2]), o.newest_of(&[3]), o.newest_of(&[99]), o.newest_of(&[])], [Some(3), None, None, None, None]);
        assert_eq!([o.newest_of(&[20]), o.newest_of(&[23, 22, 20]), o.newest_of(&[21])], [None, Some(2), None]);
        assert_eq!(o.newest_of(&[30]), None, "the only one there is");
        assert_eq!(Older::default().newest_of(&[1]), None);
    }

    #[test]
    fn nothing_is_marked_by_itself_and_never_where_something_does_not_fit() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![doubt()], &[]), found(&[7, 8, 9], vec![Warning::Missing { numbers: vec![2] }], &[]), found(&[10, 11], vec![], &[])], 2);
        assert!(!o.has_marks() && o.marked() == (0, 0, 0) && o.to_move_ids().is_empty());
        // a line for each; the doubtful ones are asked for, and one with nothing older is only counted
        use Line::{Head, LeftOut, Quiet, Version};
        assert_eq!((o.lines.as_slice(), o.doubtful()), (&[Head(0), Head(2), Quiet(1), LeftOut][..], 1));
        o.open(2, true);
        assert_eq!(o.lines, [Head(0), Head(2), Line::Warning(2, 0), Version(2, 0), Version(2, 1), Version(2, 2), Quiet(1), LeftOut]);
        o.check(true);
        assert_eq!(o.lines, [Line::Reason(Reason::Twice, 1), Head(1), Quiet(1), LeftOut]);
        o.check(false);
        o.open(2, false);
        assert_eq!(o.frees(2), (20, 10));
        assert_eq!(o.sums(2).to_mark, Some((2, 20)));
        o.mark_all(2);
        assert_eq!(o.sums(2).to_mark, None, "no button that does nothing");
        assert_eq!((marks(&o), o.marked()), (vec![3, 9], (2, 2, 20)));
        // by hand it can be marked, and then the question says what is wrong
        let said = |o: &Older| o.marked_in_groups(None).map(|(_, f, _)| doubts(f)).filter(|d| !d.is_empty()).collect::<Vec<_>>();
        assert!(said(&o).is_empty());
        assert!(o.set(1, 2, true));
        assert_eq!((marks(&o), said(&o)), (vec![3, 6, 9], vec!["v3 and v03 are the same number".to_string()]));
        o.clear();
        assert!(!o.has_marks());
    }

    impl Older {
        fn to_move_ids(&self) -> Vec<NodeId> {
            self.marked_ones().flat_map(|(_, f, of)| of.into_iter().flat_map(|v| f.group.versions[v].ids.clone())).collect()
        }
    }

    #[test]
    fn another_scan_brings_back_only_marks_on_what_is_the_same() {
        use std::time::{Duration, SystemTime};
        let d = std::env::temp_dir().join(format!("rustytree-app-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let write = |name: &str, size: usize, day: u64| {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![b'x'; size]).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + day * 86_400)).unwrap();
        };
        for v in 1..=4u64 {
            for name in ["film", "clip", "art", "pic"] {
                write(&format!("{name}_v0{v}.mp4"), 5000 + v as usize, v);
            }
            for name in ["job", "set"] {
                write(&format!("{name}_v0{v}\\sub\\{name}.mp4"), 5000 + v as usize, v);
            }
        }
        let read = || {
            let tree = rustytree_scan::Scan::start(&d, Default::default()).wait().unwrap().0;
            let mut o = Older::default();
            o.take(search(&tree, &Here::default()));
            o.lay(2, |_| true);
            (tree, o)
        };
        let of = |o: &Older, name: &str| (0..o.found.len()).find(|&g| o.found[g].group.title.starts_with(name)).unwrap();
        let marked = |o: &Older| {
            let mut m: Vec<_> = o.marked_ones().flat_map(|(_, f, of)| of.into_iter().map(|v| f.group.versions[v].name.clone())).collect();
            m.sort();
            m
        };
        let (tree, mut o) = read();
        assert_eq!((o.found.len(), o.sure), (6, 6));
        for name in ["film", "clip", "job", "set"] {
            o.set_group(of(&o, name), 2, true);
        }
        // (its second newest, by hand)
        assert!(o.set(of(&o, "art"), 1, true) && o.set(of(&o, "pic"), 3, true));
        o.open(of(&o, "film"), true);
        o.open(of(&o, "job"), true);
        let job = of(&o, "job");
        o.unfold(job, 1, true);
        let all = marked(&o);
        // nothing changed: all of it is there again
        let noted = o.chosen_now().write_down(&tree);
        let (tree, mut o) = read();
        assert_eq!(o.take_back(noted.find(&tree, &o.found)), 2);
        o.lay(2, |_| true);
        assert_eq!((marked(&o), o.note.clone()), (all, None));
        assert!(o.is_open(of(&o, "film")) && o.is_open(of(&o, "job")) && !o.is_open(of(&o, "clip")) && o.chosen() == Some(of(&o, "job")));
        // what a folder holds is listed below it, also after another scan
        let job = of(&o, "job");
        let at = o.lines.iter().position(|l| *l == Line::Version(job, 1)).unwrap();
        assert_eq!(o.lines[at + 1..at + 3], [Line::Inside(job, 1, 0), Line::Version(job, 2)]);
        let p = &o.contents(job, 1).unwrap().largest[0];
        assert_eq!((p.name.as_str(), p.place.as_str(), p.size), ("job.mp4", "sub", 5003));
        assert!(o.picture(o.first(job, 1).unwrap()) == Some(p.ids[0]) && o.picture(o.first(of(&o, "film"), 1).unwrap()).is_none());
        // a new version; another size; another time, deep in a folder; the marked one is the newest now; one that no longer fits
        write("film_v05.mp4", 5005, 5);
        write("clip_v01.mp4", 6000, 1);
        write("job_v02\\sub\\job.mp4", 5002, 3);
        std::fs::remove_file(d.join("art_v04.mp4")).unwrap();
        write("pic_v03.mp4", 5003, 0);
        let noted = o.chosen_now().write_down(&tree);
        let (tree, mut o) = read();
        assert!(o.group(of(&o, "pic")).unwrap().is_doubtful());
        o.take_back(noted.find(&tree, &o.found));
        o.lay(2, |_| true);
        assert_eq!(marked(&o), ["clip_v02.mp4", "film_v01.mp4", "film_v02.mp4", "job_v01", "set_v01", "set_v02"]);
        assert_eq!(o.note.as_deref(), Some("4 marks were not kept: those files have changed."));
        assert!(o.is_open(of(&o, "film")), "under another newest version");
        // and another number marks nothing more in a group that is marked only in part now
        o.lay(1, |_| true);
        o.mark_again(1);
        assert!(!marked(&o).contains(&"clip_v01.mp4".to_string()) && !marked(&o).contains(&"film_v04.mp4".to_string()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn versions_in_a_cloud_are_for_somebody_to_look_at() {
        use std::time::{Duration, SystemTime};
        let d = std::env::temp_dir().join(format!("rustytree-app-cloud-{}", std::process::id()));
        for f in ["mirror", "beside"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
            for v in 1..=3u64 {
                let p = d.join(f).join(format!("film_v0{v}.mp4"));
                std::fs::write(&p, vec![b'x'; 5000 + v as usize]).unwrap();
                std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + v * 86_400)).unwrap();
            }
        }
        let tree = rustytree_scan::Scan::start(&d, Default::default()).wait().unwrap().0;
        let here = Here::of(&tree, vec![crate::cloud::Synced { folder: d.join("mirror"), service: "Mine".into() }]);
        let mut o = Older::default();
        o.take(search(&tree, &here));
        o.lay(1, |_| true);
        assert_eq!((o.sure(), o.doubtful()), (1, 1));
        o.mark_all(1);
        let of = |n: NodeId| tree.path(n).strip_prefix(&d).unwrap().to_string_lossy().into_owned();
        let mut marked: Vec<_> = marks(&o).into_iter().map(of).collect();
        marked.sort();
        assert_eq!(marked, [r"beside\film_v01.mp4", r"beside\film_v02.mp4"]);
        o.check(true);
        assert_eq!(o.lines[0], Line::Reason(Reason::Synced, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_to_look_at_is_listed_by_what_does_not_fit() {
        let unfinished = || Warning::Unfinished { newest: "v3".into(), of: String::new(), files: 1, size: 1, missing: 0, before: "v2".into(), before_files: 1, before_size: 9 };
        let own = || Warning::OwnNumbers { of: "v3".into(), others: vec!["v1".into()] };
        // (a group with two reasons stands under the first one; a file with a number of its own is none)
        let mut o = older(vec![
            found(&[1, 2], vec![Warning::SameTime], &[]), found(&[3, 4, 5], vec![unfinished(), Warning::SameTime], &[]), found(&[6, 7, 8, 9], vec![unfinished()], &[]),
            found(&[10, 11], vec![own()], &[]), found(&[12, 13], vec![own(), Warning::SameTime], &[]),
        ], 1);
        use Line::{Head, LeftOut};
        let title = |r, n| Line::Reason(r, n);
        assert_eq!((o.lines.as_slice(), o.sure(), o.doubtful()), (&[Head(3), LeftOut][..], 1, 4));
        o.check(true);
        // the largest first under each heading
        assert_eq!(o.lines, [title(Reason::Unfinished, 2), Head(2), Head(1), title(Reason::SameTime, 2), Head(0), Head(4), LeftOut]);
        o.fold_reason(Reason::Unfinished, true);
        assert_eq!(o.lines, [title(Reason::Unfinished, 2), title(Reason::SameTime, 2), Head(0), Head(4), LeftOut]);
        // a tile of a folded one unfolds its heading
        assert_eq!((o.show(1), o.is_folded(Reason::Unfinished)), (Some(2), false));
        // the button marks nothing here, and "all below" ends where the side ends
        o.mark_all(1);
        assert_eq!(marks(&o), [11]);
        [0, 1, 4].iter().for_each(|&g| o.set_group(g, 1, true));
        o.unmark_from(0);
        assert_eq!(marks(&o), [4, 5, 11]);
        o.check(false);
        o.unmark_from(3);
        assert_eq!(marks(&o), [4, 5]);
    }

    #[test]
    fn one_version_always_stays() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[])], 1);
        assert!(o.set(0, 0, true) && o.set(0, 1, true) && !o.set(0, 2, true));
        assert_eq!(marks(&o), [1, 2]);
        assert!(o.set(0, 1, false) && o.set(0, 2, true));
        assert_eq!(marks(&o), [1, 3]);
        for keep in 0..4 {
            o.mark_all(keep);
            assert!(o.marks.len() < 3 && !o.is_marked(0, 0), "keep {keep}");
        }
    }

    #[test]
    fn what_is_on_its_way_is_as_good_as_gone_and_the_rest_is_free() {
        let mut o = older(vec![found(&[1, 2, 3, 4], vec![], &[]), found(&[5, 6, 7], vec![], &[])], 1);
        o.mark_all(1);
        o.lock(Lock::for_tests(&[4, 7]));
        assert_eq!(marks(&o), [2, 3, 6]);
        assert!(o.is_going(0, 3) && !o.is_going(0, 2) && o.some_go(1));
        // neither a button nor a hand marks it, and something else can be marked beside it
        o.mark_all(1);
        o.set(0, 3, true);
        o.set_group(1, 1, true);
        assert_eq!(marks(&o), [2, 3, 6]);
        assert!(!o.set(1, 0, true), "with the other two gone it is the last one");
        // the newest goes: then the next one is the newest of what stays
        o.lock(Lock::for_tests(&[1]));
        o.mark_all(1);
        assert_eq!(marks(&o), [3, 4, 6, 7]);
        // they did not go after all
        o.clear();
        o.lock(Rc::default());
        o.mark_these(&HashSet::from([1, 7]));
        assert_eq!(marks(&o), [1, 7]);
    }

    #[test]
    fn looking_for_something_only_narrows_the_list() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[])], 1);
        let look = |o: &mut Older, n: &[NodeId]| {
            o.narrow(Some(Rc::new(n.iter().copied().collect())));
            o.sums(1).sought.unwrap()
        };
        let heads = |o: &Older| [0, 1].map(|g| o.lines.contains(&Line::Head(g)));
        o.mark_all(1);
        assert_eq!(look(&mut o, &[6]), Sought { groups: (1, 2), hidden: 2, marks: false, unmarks: true });
        assert_eq!((marks(&o), heads(&o), o.marked().0), (vec![2, 3, 5, 6], [false, true], 4));
        // the buttons are about what was found alone
        o.unmark_found();
        assert_eq!((marks(&o), o.sums(1).sought.unwrap().marks), (vec![2, 3, 5], true));
        o.mark_found(1);
        assert_eq!(marks(&o), [2, 3, 5, 6]);
        // the newest is found, and is nothing that a button marks
        assert_eq!(look(&mut o, &[4]), Sought { groups: (1, 2), hidden: 2, marks: false, unmarks: false });
        assert_eq!(look(&mut o, &[]), Sought { groups: (0, 2), hidden: 4, marks: false, unmarks: false });
        o.narrow(None);
        assert_eq!((marks(&o), heads(&o), o.sums(1).sought), (vec![2, 3, 5, 6], [true, true], None));
    }

    #[test]
    fn the_map_shows_what_goes_and_never_as_one_that_stays() {
        let mut o = older(vec![found(&[1, 2, 3, 4], vec![], &[]), found(&[5, 6, 7], vec![], &[2])], 2);
        assert_eq!([o.leaves(0, 2), o.leaves(0, 1), o.leaves(1, 1)], [vec![false, false, true, true], vec![false, true, true, true], vec![false, true, false]], "what Windows needs stays");
        // the newest is on its way: the two behind it stay
        let was = o.stamp();
        o.lock(Lock::for_tests(&[1]));
        assert_eq!((o.leaves(0, 2), o.stamp() != was), (vec![true, false, false, true], true));
        // and what no button marks
        let was = o.stamp();
        o.spare(HashSet::from([4]));
        assert_eq!((o.leaves(0, 2), o.stamp() != was), (vec![true, false, false, false], true));
        // the field over the list is about the list alone
        let was = o.stamp();
        o.narrow(Some(Rc::new(HashSet::from([6]))));
        assert_eq!((o.leaves(0, 1), o.stamp()), (vec![true, false, true, false], was));
        assert_eq!(o.listed().count(), 2);
    }

    #[test]
    fn a_shorter_result_is_not_listed_by_the_places_of_the_one_before() {
        let mut o = older(vec![found(&[1, 2], vec![], &[]), found(&[3, 4], vec![], &[]), found(&[5, 6], vec![], &[])], 1);
        o.take(vec![found(&[5, 6], vec![], &[])]);
        o.narrow(None);
        assert!(!o.lines.iter().any(|l| matches!(l, Line::Head(_))) && !o.has_marks());
        o.lay(1, |_| true);
        assert!(o.lines.contains(&Line::Head(0)));
    }

    #[test]
    fn no_button_marks_in_a_folder_that_is_spared() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[])], 1);
        o.spare(HashSet::from([3, 5, 6]));
        o.mark_all(1);
        assert_eq!((marks(&o), o.ticked(0, 1), o.ticked(1, 1)), (vec![2], Some(Ticked::All), None));
        o.set_group(1, 1, true);
        o.lay(2, |_| true);
        o.mark_again(2);
        assert!(!o.has_marks());
        o.lay(1, |_| true);
        o.mark_again(1);
        o.narrow(Some(Rc::new(HashSet::from([3, 5]))));
        o.mark_found(1);
        assert!(marks(&o).iter().all(|n| *n == 2));
        // a hand does, and what it marked stays until somebody spares its folder
        assert!(o.set(0, 2, true) && o.is_spared(0, 2) && !o.is_spared(0, 1));
        o.spare(HashSet::from([3, 5, 6]));
        assert!(marks(&o).contains(&3));
        o.unmark_spared();
        assert!(!marks(&o).contains(&3));
    }

    #[test]
    fn the_box_of_a_group_marks_what_is_older_in_it() {
        // (2: something does not fit; 3: an older one that Windows needs; 4: all of them)
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[]), found(&[7, 8, 9], vec![doubt()], &[]), found(&[10, 11, 12], vec![], &[2]), found(&[13, 14], vec![], &[1])], 1);
        use Ticked::{All, No, Part};
        let boxes = |o: &Older, keep| [0, 1, 2, 3, 4].map(|g| o.ticked(g, keep));
        assert_eq!(boxes(&o, 1), [Some(No), Some(No), None, Some(No), None]);
        o.set(0, 2, true);
        assert_eq!(o.ticked(0, 1), Some(Part));
        assert_eq!(o.ticked(0, 2), Some(All), "all that is older than two");
        o.set_group(0, 1, true);
        o.set_group(3, 1, true);
        assert_eq!((boxes(&o, 1), marks(&o)), ([Some(All), Some(No), None, Some(All), None], vec![2, 3, 11]));
        // the newest marked by hand and an older one not: the box puts that right, and one version stays
        o.set_group(0, 1, false);
        assert!(o.set(0, 0, true) && o.set(0, 1, true) && !o.set(0, 2, true));
        assert_eq!(o.ticked(0, 1), Some(Part));
        o.set_group(0, 1, true);
        assert_eq!(marks(&o), [2, 3, 11]);
        // unfolded, the doubtful one has a box too
        o.show(2);
        assert_eq!(o.ticked(2, 1), Some(No));
        o.set_group(2, 1, true);
        assert_eq!(marks(&o), [2, 3, 8, 9, 11]);
        o.mark_only(1, 2);
        assert_eq!(marks(&o), [6]);
        o.set_group(3, 1, true);
        o.set_group(2, 1, true);
        // (what is marked on the side that is not seen stays)
        o.check(false);
        o.unmark_from(o.listed[1]);
        assert_eq!((o.listed[0], marks(&o)), (0, vec![8, 9]));
        o.check(true);
        o.unmark_from(2);
        assert!(!o.has_marks());
    }

    #[test]
    fn a_group_let_go_stays_so_with_another_number() {
        let mut o = older(vec![found(&[1, 2, 3, 4], vec![], &[]), found(&[5, 6, 7, 8], vec![], &[]), found(&[9, 10], vec![], &[])], 1);
        let keep = |o: &mut Older, n| {
            o.lay(n, |_| true);
            o.mark_again(n);
        };
        o.mark_all(1);
        o.set_group(0, 1, false);
        keep(&mut o, 2);
        assert_eq!(marks(&o), [7, 8]);
        // one of two versions had nothing to mark meanwhile; it was not let go
        keep(&mut o, 1);
        assert_eq!(marks(&o), [6, 7, 8, 10]);
        // version by version is the same as the box
        (1..4).for_each(|v| _ = o.set(1, v, false));
        keep(&mut o, 3);
        keep(&mut o, 1);
        assert_eq!(marks(&o), [10], "the one nobody let go of");
        // marked by hand, only that one follows the number
        o.clear();
        o.set_group(1, 1, true);
        keep(&mut o, 2);
        assert_eq!(marks(&o), [7, 8]);
        // the button means all again
        o.set_group(1, 2, false);
        o.lay(1, |_| true);
        o.mark_all(1);
        assert_eq!(marks(&o).len(), 7);
    }

    #[test]
    fn another_number_marks_nothing_more_where_only_some_were_chosen() {
        let mut o = older(vec![found(&[1, 2, 3, 4, 5], vec![], &[]), found(&[6, 7, 8, 9], vec![], &[]), found(&[10, 11, 12], vec![], &[])], 1);
        let keep = |o: &mut Older, n| {
            o.lay(n, |_| true);
            o.mark_again(n);
        };
        // two of the four older ones by hand in the first group, the box of the second
        assert!(o.set(0, 1, true) && o.set(0, 4, true));
        o.set_group(1, 1, true);
        keep(&mut o, 2);
        assert_eq!(marks(&o), [5, 8, 9], "2 stays now, and 3 and 4 were never marked");
        // all that is older than four was chosen: it is still a choice of one, not of all
        keep(&mut o, 4);
        assert_eq!((o.ticked(0, 4), marks(&o)), (Some(Ticked::All), vec![5]));
        keep(&mut o, 1);
        assert_eq!(marks(&o), [5]);
        // chosen by hand out of what the button marked, and gone from the list meanwhile
        o.mark_all(1);
        o.set(2, 2, false);
        keep(&mut o, 3);
        keep(&mut o, 1);
        assert_eq!(marks(&o), [2, 3, 4, 5, 7, 8, 9]);
        // one that cannot go does not come back with another number
        o.unmark(5);
        keep(&mut o, 2);
        keep(&mut o, 1);
        assert_eq!(marks(&o), [3, 4, 7, 8, 9]);
        // its box again: all of it follows the number again
        o.set_group(0, 1, true);
        keep(&mut o, 2);
        keep(&mut o, 1);
        assert_eq!(marks(&o), [2, 3, 4, 5, 7, 8, 9]);
        // the same version by version
        o.set(0, 1, false);
        o.set(0, 1, true);
        keep(&mut o, 3);
        assert_eq!(marks(&o), [4, 5, 9]);
    }

    #[test]
    fn both_spellings_of_the_newest_are_the_newest() {
        let mut f = found(&[1, 2, 3], vec![doubt()], &[]);
        f.group.versions[1].number = f.group.versions[0].number.clone();
        assert_eq!([0, 1, 2, 3].map(|v| older(vec![], 1).is_newest(0, v)), [false; 4]);
        let o = older(vec![f], 1);
        assert_eq!([0, 1, 2, 3].map(|v| o.is_newest(0, v)), [true, true, false, false]);
    }

    #[test]
    fn what_windows_needs_is_not_marked() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[1])], 1);
        // (no button that would do nothing: all of it is needed, or has to be checked)
        assert!(o.sums(1).to_mark.is_some() && o.sums(3).to_mark.is_none());
        assert!(!older(vec![found(&[1, 2], vec![], &[1]), found(&[4, 5], vec![doubt()], &[])], 1).sums(1).to_mark.is_some());
        o.mark_all(1);
        assert_eq!(marks(&o), [3]);
        o.set(0, 1, true);
        assert_eq!(marks(&o), [3]);
    }

    #[test]
    fn marks_go_with_what_is_no_longer_listed() {
        let all = || vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[])];
        let mut o = older(all(), 1);
        o.mark_all(1);
        assert_eq!(marks(&o), [2, 3, 5, 6]);
        o.lay(1, |g| g.versions[0].ids[0] == 4);
        assert_eq!((marks(&o), o.groups()), (vec![5, 6], 1));
        // searched again after 6 is gone
        o.take(vec![found(&[4, 5], vec![], &[])]);
        o.lay(1, |_| true);
        assert_eq!(marks(&o), [5]);
        o.lay(2, |_| true);
        assert!(!o.has_marks() && o.lines == [Line::Quiet(1), Line::LeftOut]);
        // (nothing found at all is another thing than nothing listed)
        assert!(!o.is_empty());
        o.take(Vec::new());
        assert!(o.is_empty());
    }

    #[test]
    fn the_map_knows_the_marked_and_the_older_ones() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[])], 1);
        o.set(0, 2, true);
        assert_eq!(o.on_map(), Some(HashSet::from([3])));
        // what is kept for the next picture follows every mark and every number to keep
        let is_right = |o: &Older, keep| {
            let s = o.sums(keep);
            (s.frees, s.marked, s.to_mark, s.on_map.as_deref()) == (o.frees(keep), o.marked(), o.left_to_mark(keep), o.on_map().as_ref())
        };
        assert!(is_right(&o, 1) && is_right(&o, 2));
        o.set(0, 2, false);
        assert!(is_right(&o, 2) && is_right(&o, 1));
        o.set(0, 2, true);
        assert!(is_right(&o, 1));
        // also the newest one, when it is marked by hand
        o.set(0, 0, true);
        assert_eq!(o.on_map(), Some(HashSet::from([1, 3])));
    }

    #[test]
    fn the_map_is_the_usual_one_until_something_is_marked() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[]), found(&[7, 8], vec![doubt()], &[])], 1);
        assert_eq!((o.on_map(), o.chosen()), (None, None));
        o.open(0, true);
        assert_eq!((o.on_map(), o.chosen()), (None, Some(0)));
        // what is marked elsewhere stays in sight beside it
        o.set(1, 2, true);
        assert_eq!(o.on_map(), Some(HashSet::from([6])));
        // the arrows go on to another group, which stays folded: the map goes along
        o.choose(1);
        assert_eq!((o.chosen(), o.is_open(1)), (Some(1), false));
        // in the tree they go to one of its versions, then to something else: one thing is chosen, not two
        o.leave(Some(1));
        assert_eq!(o.chosen(), Some(1));
        o.leave(None);
        assert_eq!(o.chosen(), None);
        o.choose(0);
        o.open(0, false);
        o.clear();
        assert_eq!((o.on_map(), o.chosen()), (None, None));
        // a tile of a doubtful one opens their part of the list; closed with it, it is no longer chosen
        assert_eq!((o.show(2), o.group_of(8)), (Some(1), Some(2)));
        assert_eq!((o.is_checking(), o.chosen()), (true, Some(2)));
        o.check(false);
        assert_eq!(o.chosen(), None);
        // a tile of a sure one goes back
        o.check(true);
        assert_eq!((o.show(0), o.is_checking()), (Some(0), false));
        // with nothing on one side the other one is shown
        assert!(older(vec![found(&[7, 8], vec![doubt()], &[])], 1).is_checking());
        let mut o = older(vec![found(&[7, 8], vec![], &[])], 1);
        o.check(true);
        assert!(!o.is_checking() && o.lines[0] == Line::Head(0));
    }

    #[test]
    fn a_group_is_called_what_its_versions_share() {
        let all = ["film_v#.mp4", "shot v#", "v#", "V#", "shot_v#_[0001–0240].jpg", "Plan (rev #).pdf", "ver#.psd", "nov #.txt"].map(|t| plain(t).unwrap_or_default());
        assert_eq!(all, ["film.mp4", "shot", "", "", "shot_[0001–0240].jpg", "Plan.pdf", "", "nov.txt"]);
    }
}
