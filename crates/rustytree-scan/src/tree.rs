//! The tree of a scan: 40 bytes for an entry and its name, readable while the scan still writes it.
//!
//! Every folder's entries get a row of ids of their own, reserved when the folder is listed, so a folder's children are a range. The
//! folders have a second, much shorter array ([`Dir`]) with what lies directly in each. A folder is always listed after the one it is
//! in, so its place there is behind its parent's, and one pass backwards over the folders alone gives every total ([`Tree::totals`]):
//! some milliseconds for half a million folders. The threads that scan never touch a total, so they do not wait for each other, and a
//! window can ask for fresh totals several times a second.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering::*};

use rayon::prelude::*;

use crate::filter::{Filter, Hits};
use crate::kind::Kind;
use crate::piles::{Pile, Piles};
use crate::seg::{Bits, NameWriter, Names, Seg, Zeroed, to_utf16};

/// An entry's number in its tree. 0 is the folder that was scanned.
pub type NodeId = u32;

pub(crate) const DIR: u8 = 1;
/// A further name (hard link) of a file that counts at another place.
pub(crate) const LINK: u8 = 2;
/// A link or junction: shown, not followed, counts nothing.
pub(crate) const POINTS: u8 = 4;
/// A cloud file: its contents are not on this disk, or not all of them.
pub(crate) const CLOUD: u8 = 8;
/// Deleted since the scan.
pub(crate) const GONE: u8 = 16;
/// A folder that Windows would first have to download.
pub(crate) const AWAY: u8 = 32;

/// What tells a file or folder from any other on this computer, also from a later one of the same name: the volume's serial number,
/// and the NTFS record with the number of times it was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume: u32,
    pub file: u64,
}

const NONE: u32 = u32::MAX;

#[derive(Default)]
struct Node {
    /// A file's size; a folder's place in `dirs`.
    size: AtomicU64,
    alloc: AtomicU64,
    mtime: AtomicU32,
    name: AtomicU32,
    /// The folder it lies in, by its place in `dirs`.
    dir: AtomicU32,
    /// The NTFS file record (0: not known). Two entries with one record are two names of one file.
    record: AtomicU32,
    /// How often the record was used for another file.
    seq: AtomicU16,
    len: AtomicU16,
    flags: AtomicU8,
    kind: AtomicU8,
}
unsafe impl Zeroed for Node {}

/// A folder: where its entries are and what lies directly in it.
#[derive(Default)]
struct Dir {
    size: AtomicU64,
    alloc: AtomicU64,
    largest: AtomicU64,
    node: AtomicU32,
    parent: AtomicU32,
    first: AtomicU32,
    count: AtomicU32,
    files: AtomicU32,
    mtime: AtomicU32,
    /// [`State`]; written last, with release ordering.
    state: AtomicU8,
}
unsafe impl Zeroed for Dir {}

/// How far a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// Known, not listed (yet; after a cancelled scan: never).
    Waiting = 1,
    Listed = 2,
    /// Access denied.
    Denied = 3,
    /// Could not be read for another reason (deleted meanwhile, a damaged folder), or only in part.
    Failed = 4,
    /// A cloud folder whose contents Windows would first have to download.
    Offline = 5,
}

impl State {
    pub(crate) fn from_u8(v: u8) -> Option<State> {
        [State::Waiting, State::Listed, State::Denied, State::Failed, State::Offline].into_iter().find(|s| *s as u8 == v)
    }
}

/// One entry of a listing, on its way into the tree.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Entry {
    pub size: u64,
    pub alloc: u64,
    pub name: u32,
    pub len: u16,
    pub mtime: u32,
    pub record: u32,
    pub seq: u16,
    pub flags: u8,
    pub kind: u8,
}

/// Where a listing went, see [`Tree::add_listing`].
pub(crate) struct First {
    pub nodes: NodeId,
    pub dirs: u32,
}

/// What a scanning thread keeps to itself.
#[derive(Default)]
pub(crate) struct Worker {
    pub names: NameWriter,
    /// Further names of files that were met before: (record, entry, size, size on disk).
    dups: Vec<(u32, NodeId, u64, u64)>,
}

/// What lies in a folder, all levels down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Total {
    pub size: u64,
    /// Size on disk.
    pub alloc: u64,
    pub files: u32,
    pub dirs: u32,
    /// Folders in it that could not be read (itself included).
    pub unread: u32,
    /// Folders in it still to be listed (itself included): 0 when its numbers are final.
    pub waiting: u32,
    /// The newest change of a file in it (the folder's own when it has none), seconds since 1970.
    pub mtime: u32,
    /// The size of the largest single file in it: the map's colour goes by it.
    pub largest: u64,
}

/// Every folder's [`Total`] at one moment: of all that is in it, or of what a filter lets pass.
#[derive(Default)]
pub struct Totals {
    all: Vec<Total>,
    /// With a filter: the files that pass, and by their place the folders with such a file somewhere in them.
    hits: Option<(Hits, Vec<bool>)>,
    /// Numbered files to show as one.
    piles: Piles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Metric {
    #[default]
    Size,
    OnDisk,
    Files,
}

impl Metric {
    pub fn of(self, t: &Total) -> u64 {
        match self {
            Metric::Size => t.size,
            Metric::OnDisk => t.alloc,
            Metric::Files => t.files as u64,
        }
    }
}

/// An entry that was taken out of the numbers, with what it counted.
struct Forgotten {
    id: NodeId,
    /// Of a file.
    size: u64,
    alloc: u64,
    /// The folder a folder lay in, and what lay directly in it and in each one below.
    parent: u32,
    folders: Vec<Emptied>,
}

struct Emptied {
    place: u32,
    count: u32,
    files: u32,
    mtime: u32,
    size: u64,
    alloc: u64,
    largest: u64,
}

pub struct Tree {
    root: PathBuf,
    nodes: Seg<Node, 16>,
    dirs: Seg<Dir, 13>,
    pub(crate) names: Names,
    seen: Bits,
    /// The volume's serial number (0: not known).
    pub(crate) volume: AtomicU32,
    pub(crate) cancel: AtomicBool,
    full: AtomicBool,
    forgotten: Mutex<Vec<Forgotten>>,
}

impl Tree {
    pub(crate) fn new(root: &Path) -> Tree {
        let t = Tree {
            root: root.to_path_buf(),
            nodes: Seg::new(1 << 16),
            dirs: Seg::new(1 << 16),
            names: Names::new(),
            seen: Bits::new(),
            volume: AtomicU32::new(0),
            cancel: AtomicBool::new(false),
            full: AtomicBool::new(false),
            forgotten: Mutex::default(),
        };
        let mut b = Vec::new();
        crate::seg::to_wtf8(root.file_name().unwrap_or(root.as_os_str()).to_string_lossy().encode_utf16(), &mut b);
        let (n, d) = (t.nodes.reserve(1).unwrap_or(0), t.dirs.reserve(1).unwrap_or(0));
        let node = t.nodes.at(n);
        node.name.store(t.names.push(&mut NameWriter::default(), &b).unwrap_or(0), Relaxed);
        node.len.store(b.len() as u16, Relaxed);
        node.flags.store(DIR, Relaxed);
        node.dir.store(NONE, Relaxed);
        t.dirs.at(d).parent.store(NONE, Relaxed);
        t.dirs.at(d).state.store(State::Waiting as u8, Release);
        t
    }

    /// Whether the file with this record is met for the first time (true for a record that is not known).
    pub(crate) fn claim(&self, record: u32) -> bool {
        record == 0 || self.seen.claim(record)
    }

    /// Puts a folder's entries into the tree. Returns where they went: the first one's id, and the place of the first
    /// folder among them (the others follow in the order of `entries`). An entry flagged [`LINK`] comes with its real sizes; they are
    /// set aside for [`Tree::settle_links`].
    pub(crate) fn add_listing(&self, w: &mut Worker, place: u32, entries: &[Entry], state: State) -> Option<First> {
        let dir = self.dirs.at(place);
        let folders = entries.iter().filter(|e| e.flags & (DIR | POINTS) == DIR).count() as u32;
        let (Some(first), Some(mut next)) = (self.nodes.reserve(entries.len() as u32), self.dirs.reserve(folders)) else {
            // four thousand million entries: nothing more fits, and the scan says it is not whole
            self.full.store(true, Relaxed);
            dir.state.store(State::Failed as u8, Release);
            return None;
        };
        let (mut size, mut alloc, mut files, mut mtime, mut largest) = (0u64, 0u64, 0, 0, 0);
        for (k, e) in entries.iter().enumerate() {
            let id = first + k as u32;
            let n = self.nodes.at(id);
            n.name.store(e.name, Relaxed);
            n.len.store(e.len, Relaxed);
            n.mtime.store(e.mtime, Relaxed);
            n.dir.store(place, Relaxed);
            n.record.store(e.record, Relaxed);
            n.seq.store(e.seq, Relaxed);
            n.flags.store(e.flags, Relaxed);
            n.kind.store(e.kind, Relaxed);
            if e.flags & (DIR | POINTS) == DIR {
                let d = self.dirs.at(next);
                d.node.store(id, Relaxed);
                d.parent.store(place, Relaxed);
                d.mtime.store(e.mtime, Relaxed);
                n.size.store(next as u64, Relaxed);
                d.state.store(State::Waiting as u8, Release);
                next += 1;
            } else if e.flags & LINK != 0 {
                w.dups.push((e.record, id, e.size, e.alloc));
            } else if e.flags & POINTS == 0 {
                n.size.store(e.size, Relaxed);
                n.alloc.store(e.alloc, Relaxed);
                size = e.size.saturating_add(size);
                alloc = e.alloc.saturating_add(alloc);
                files += 1;
                mtime = mtime.max(e.mtime);
                largest = largest.max(e.size);
            }
        }
        dir.size.store(size, Relaxed);
        dir.alloc.store(alloc, Relaxed);
        dir.files.store(files, Relaxed);
        dir.largest.store(largest, Relaxed);
        if files > 0 {
            dir.mtime.store(mtime, Relaxed);
        }
        dir.first.store(first, Relaxed);
        dir.count.store(entries.len() as u32, Relaxed);
        dir.state.store(state as u8, Release);
        Some(First { nodes: first, dirs: next - folders })
    }

    /// An entry as it was put in, without who it is on the disk.
    pub(crate) fn entry(&self, id: NodeId) -> Entry {
        let n = self.nodes.at(id);
        let sized = !self.is_dir(id);
        Entry {
            size: if sized { n.size.load(Relaxed) } else { 0 },
            alloc: if sized { n.alloc.load(Relaxed) } else { 0 },
            mtime: n.mtime.load(Relaxed),
            flags: n.flags.load(Relaxed),
            ..Default::default()
        }
    }

    pub(crate) fn node_of_place(&self, place: u32) -> NodeId {
        self.dirs.at(place).node.load(Relaxed)
    }

    pub(crate) fn state_of_place(&self, place: u32) -> Option<State> {
        State::from_u8(self.dirs.at(place).state.load(Acquire))
    }

    /// The path of the folder at `place`.
    pub(crate) fn path_of_place(&self, place: u32) -> PathBuf {
        self.path(self.dirs.at(place).node.load(Relaxed))
    }

    pub(crate) fn set_state(&self, place: u32, state: State) {
        self.dirs.at(place).state.store(state as u8, Release);
    }

    /// Which of a file's names counts depends on which thread met it first. This makes it the one with the smallest path, so two scans
    /// of the same folder agree. `ask` is given a path when the names disagree about the size: NTFS updates the size kept beside a
    /// name only when the file is changed through that name.
    pub(crate) fn settle_links(&self, workers: Vec<Worker>, ask: impl Fn(&Path) -> Option<(u64, u64)> + Sync) {
        let mut dups: Vec<_> = workers.into_iter().flat_map(|w| w.dups).collect();
        if dups.is_empty() {
            return;
        }
        let several = Bits::new();
        dups.iter().for_each(|d| _ = several.claim(d.0));
        // the names met first are not in the list: they are the entries with such a record that are not flagged
        dups.par_extend((0..self.nodes.len()).into_par_iter().filter_map(|id| {
            let n = self.nodes.at(id);
            let (r, f) = (n.record.load(Relaxed), n.flags.load(Relaxed));
            (r != 0 && f & (LINK | DIR | POINTS) == 0 && several.has(r)).then(|| (r, id, n.size.load(Relaxed), n.alloc.load(Relaxed)))
        }));
        dups.par_sort_unstable();
        let groups: Vec<_> = dups.chunk_by(|a, b| a.0 == b.0).collect();
        groups.into_par_iter().for_each(|g| {
            let Some(now) = g.iter().find(|d| self.nodes.at(d.1).flags.load(Relaxed) & LINK == 0) else { return };
            let Some((keep, path)) = g.iter().map(|d| (d, self.path(d.1))).min_by(|a, b| a.1.cmp(&b.1)) else { return };
            // (what a packed file takes on the disk is known only for the name met first, the others have 0)
            let (mut size, mut alloc) = (keep.2, g.iter().map(|d| d.3).max().unwrap_or(keep.3));
            if g.iter().any(|d| d.2 != size) {
                (size, alloc) = ask(&path).unwrap_or_else(|| g.iter().map(|d| (d.2, d.3)).max().unwrap_or_default());
            }
            let old = self.nodes.at(now.1);
            let from = self.dirs.at(old.dir.load(Relaxed));
            from.size.fetch_sub(now.2, Relaxed);
            from.alloc.fetch_sub(now.3, Relaxed);
            from.files.fetch_sub(1, Relaxed);
            old.size.store(0, Relaxed);
            old.alloc.store(0, Relaxed);
            old.flags.fetch_or(LINK, Relaxed);
            let new = self.nodes.at(keep.1);
            let to = self.dirs.at(new.dir.load(Relaxed));
            to.size.fetch_add(size, Relaxed);
            to.alloc.fetch_add(alloc, Relaxed);
            to.files.fetch_add(1, Relaxed);
            new.size.store(size, Relaxed);
            new.alloc.store(alloc, Relaxed);
            new.flags.fetch_and(!LINK, Relaxed);
        });
        // the folders whose files changed: their largest one anew
        let mut places: Vec<u32> = dups.iter().map(|d| self.nodes.at(d.1).dir.load(Relaxed)).collect();
        places.sort_unstable();
        places.dedup();
        places.into_par_iter().for_each(|p| self.set_largest(self.dirs.at(p)));
    }

    /// Every folder's total as of now.
    pub fn totals(&self) -> Totals {
        let own = |_, d: &Dir| Total {
            size: d.size.load(Relaxed),
            alloc: d.alloc.load(Relaxed),
            files: d.files.load(Relaxed),
            mtime: d.mtime.load(Relaxed),
            largest: d.largest.load(Relaxed),
            ..Default::default()
        };
        Totals { all: self.add_up(self.dirs.len(), own, None), hits: None, piles: Piles::default() }
    }

    /// The totals of the files that pass `filter`. Every name is looked at, by all processors: not for the window's thread.
    pub fn totals_of(&self, filter: &Filter) -> Totals {
        let n = self.dirs.len();
        // what the folders' names say, outside in: a folder's place is behind its parent's
        let mut says: Vec<(bool, bool)> = Vec::with_capacity(n as usize);
        for i in 0..n {
            let d = self.dirs.at(i);
            let written = State::from_u8(d.state.load(Acquire)).is_some();
            let p = d.parent.load(Relaxed);
            says.push(if !written || p >= i { (false, false) } else {
                let (up, own) = (says[p as usize], filter.folder(self.name_bytes(d.node.load(Relaxed))));
                (up.0 || own.0, up.1 || own.1)
            });
        }
        let hits = Hits::new(self.nodes.len());
        let (own, mut some): (Vec<Total>, Vec<bool>) = (0..n).into_par_iter().map(|i| {
            let ((wanted, out), mut t, mut some) = (says[i as usize], Total::default(), false);
            let d = self.dirs.at(i);
            if out || d.state.load(Acquire) <= State::Waiting as u8 {
                return (t, some);
            }
            let first = d.first.load(Relaxed);
            for id in first..first + d.count.load(Relaxed) {
                let n = self.nodes.at(id);
                let f = n.flags.load(Relaxed);
                if f & GONE != 0 || f & (DIR | POINTS) == DIR {
                    continue;
                }
                let (size, mtime) = (n.size.load(Relaxed), n.mtime.load(Relaxed));
                if !filter.file(self.name_bytes(id), size, mtime, wanted) {
                    continue;
                }
                hits.add(id);
                some = true;
                if f & (LINK | POINTS) == 0 {
                    t.size = t.size.saturating_add(size);
                    t.alloc = t.alloc.saturating_add(n.alloc.load(Relaxed));
                    t.files += 1;
                    t.mtime = t.mtime.max(mtime);
                    t.largest = t.largest.max(size);
                }
            }
            (t, some)
        }).unzip();
        let all = self.add_up(n, |i, _| own[i as usize], Some(&mut some));
        Totals { all, hits: Some((hits, some)), piles: Piles::default() }
    }

    /// Adds what lies directly in each folder to the folders around it. `some`: which have a file that passes; the others do not count
    /// as folders.
    fn add_up(&self, n: u32, own: impl Fn(u32, &Dir) -> Total, mut some: Option<&mut Vec<bool>>) -> Vec<Total> {
        let mut all = vec![Total::default(); n as usize];
        for i in (0..n).rev() {
            let d = self.dirs.at(i);
            // (a place that is reserved and not written yet counts nothing)
            let Some(state) = State::from_u8(d.state.load(Acquire)) else { continue };
            let (t, own) = (&mut all[i as usize], own(i, d));
            // (saturating: a damaged file table may say anything, and a wrong number is better than a crash)
            t.size = t.size.saturating_add(own.size);
            t.alloc = t.alloc.saturating_add(own.alloc);
            t.files += own.files;
            t.mtime = t.mtime.max(own.mtime);
            t.unread += matches!(state, State::Denied | State::Failed | State::Offline) as u32;
            t.waiting += (state == State::Waiting) as u32;
            t.largest = t.largest.max(own.largest);
            let t = *t;
            let p = d.parent.load(Relaxed);
            if p != NONE {
                let up = &mut all[p as usize];
                up.size = up.size.saturating_add(t.size);
                up.alloc = up.alloc.saturating_add(t.alloc);
                up.files += t.files;
                up.dirs += t.dirs + some.as_ref().is_none_or(|s| s[i as usize]) as u32;
                if let Some(s) = &mut some {
                    s[p as usize] |= s[i as usize];
                }
                up.unread += t.unread;
                up.waiting += t.waiting;
                up.largest = up.largest.max(t.largest);
                // (an empty folder's own date says nothing about the files around it)
                if t.files > 0 || up.files == 0 {
                    up.mtime = up.mtime.max(t.mtime);
                }
            }
        }
        all
    }

    /// The files below `folder` that `totals` leave out: how many, and their size. Whoever moves the folder moves these too.
    pub fn hidden_in(&self, folder: NodeId, totals: &Totals) -> (u64, u64) {
        if totals.hits.is_none() {
            return (0, 0);
        }
        let left = self.below(folder).filter(|&id| !self.is_dir(id) && !totals.shows(self, id));
        left.map(|id| (1, self.nodes.at(id).size.load(Relaxed))).reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1.saturating_add(b.1)))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Entries so far, the scanned folder included.
    pub fn len(&self) -> u32 {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 1
    }

    /// The tree could not hold everything.
    pub fn is_full(&self) -> bool {
        self.full.load(Relaxed)
    }

    pub fn memory(&self) -> usize {
        self.nodes.memory() + self.dirs.memory() + self.names.memory() + self.seen.memory()
    }

    fn flag(&self, id: NodeId, f: u8) -> bool {
        self.nodes.at(id).flags.load(Relaxed) & f != 0
    }

    /// A folder with a place of its own (a junction is none).
    pub fn is_dir(&self, id: NodeId) -> bool {
        self.nodes.at(id).flags.load(Relaxed) & (DIR | POINTS) == DIR
    }

    /// A further name of a file that counts elsewhere: its size reads 0.
    pub fn is_extra_name(&self, id: NodeId) -> bool {
        self.flag(id, LINK)
    }

    /// A link or junction, which is not followed.
    pub fn is_link(&self, id: NodeId) -> bool {
        self.flag(id, POINTS)
    }

    /// Who the entry was when it was scanned; `None` where that is not known (only NTFS says it in a listing).
    pub fn file_id(&self, id: NodeId) -> Option<FileId> {
        let (n, volume) = (self.nodes.at(id), self.volume.load(Relaxed));
        let record = n.record.load(Relaxed);
        (record != 0 && volume != 0).then(|| FileId { volume, file: (n.seq.load(Relaxed) as u64) << 48 | record as u64 })
    }

    pub fn is_gone(&self, id: NodeId) -> bool {
        self.flag(id, GONE)
    }

    /// Takes an entry, with all that is in it, out of the numbers: it was deleted. (Another name of a file in it that counted
    /// here is not found again: that takes a new scan.)
    pub fn forget(&self, id: NodeId) {
        let n = self.nodes.at(id);
        if id == 0 || n.flags.fetch_or(GONE, Relaxed) & GONE != 0 {
            return;
        }
        let mut was = Forgotten { id, size: 0, alloc: 0, parent: NONE, folders: Vec::new() };
        let mut open = Vec::new();
        if let Some(p) = self.place(id) {
            was.parent = self.dirs.at(p).parent.swap(NONE, Relaxed);
            open.push(id);
        } else if n.flags.load(Relaxed) & (LINK | POINTS) == 0 {
            let d = self.dirs.at(n.dir.load(Relaxed));
            (was.size, was.alloc) = (n.size.swap(0, Relaxed), n.alloc.swap(0, Relaxed));
            d.size.fetch_sub(was.size, Relaxed);
            d.alloc.fetch_sub(was.alloc, Relaxed);
            d.files.fetch_sub(1, Relaxed);
            self.set_largest(d);
        }
        while let Some(f) = open.pop() {
            open.extend(self.children(f).filter(|&c| self.is_dir(c)));
            if let Some(p) = self.place(f) {
                let d = self.dirs.at(p);
                let (small, large) = (|x: &AtomicU32| x.swap(0, Relaxed), |x: &AtomicU64| x.swap(0, Relaxed));
                was.folders.push(Emptied { place: p, count: small(&d.count), files: small(&d.files), mtime: small(&d.mtime), size: large(&d.size), alloc: large(&d.alloc), largest: large(&d.largest) });
            }
        }
        self.forgotten().push(was);
    }

    fn forgotten(&self) -> std::sync::MutexGuard<'_, Vec<Forgotten>> {
        self.forgotten.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Which of the entries that were [forgotten](Self::forget) these are, by their paths and, where the scan knows it, who they are. In
    /// their order; `None` for what is none of them. (A scan through a `subst` drive has other paths: there the name and the id tell it.)
    pub fn find_forgotten(&self, wanted: &[(&Path, FileId)]) -> Vec<Option<NodeId>> {
        let low = |p: &Path| p.to_string_lossy().to_lowercase();
        let (mut by_path, mut by_id) = (HashMap::new(), HashMap::new());
        for f in self.forgotten().iter() {
            by_path.insert(low(&self.path(f.id)), f.id);
            if let Some(i) = self.file_id(f.id) {
                by_id.entry((i.volume, i.file)).or_insert_with(Vec::new).push(f.id);
            }
        }
        wanted.iter().map(|(p, id)| {
            let there = by_path.get(&low(p)).copied().filter(|&n| self.file_id(n).is_none_or(|i| i == *id));
            there.or_else(|| match by_id.get(&(id.volume, id.file)).map(Vec::as_slice) {
                Some(&[n]) if p.file_name().is_some_and(|f| low(Path::new(f)) == self.name(n).to_lowercase()) => Some(n),
                _ => None,
            })
        }).collect()
    }

    /// Entries that were [forgotten](Self::forget) are there again, with all that was in them, and count as before. Returns those: one in a
    /// folder that is still gone is not.
    pub fn take_back(&self, ids: &[NodeId]) -> Vec<NodeId> {
        let wanted: HashSet<NodeId> = ids.iter().copied().collect();
        let mut all = self.forgotten();
        let (mut back, mut still) = (Vec::new(), Vec::new());
        // (the last one first: what was in a folder went before the folder itself)
        for f in std::mem::take(&mut *all).into_iter().rev() {
            let n = self.nodes.at(f.id);
            let up = n.dir.load(Relaxed);
            let in_gone = std::iter::successors(Some(self.node_of_place(up)), |&n| self.parent(n)).any(|n| self.is_gone(n));
            if in_gone || !wanted.contains(&f.id) {
                still.push(f);
                continue;
            }
            for e in &f.folders {
                let d = self.dirs.at(e.place);
                for (x, v) in [(&d.count, e.count), (&d.files, e.files), (&d.mtime, e.mtime)] {
                    x.store(v, Relaxed);
                }
                for (x, v) in [(&d.size, e.size), (&d.alloc, e.alloc), (&d.largest, e.largest)] {
                    x.store(v, Relaxed);
                }
            }
            if let Some(p) = self.place(f.id) {
                self.dirs.at(p).parent.store(f.parent, Relaxed);
            } else if n.flags.load(Relaxed) & (LINK | POINTS) == 0 {
                let d = self.dirs.at(up);
                n.size.store(f.size, Relaxed);
                n.alloc.store(f.alloc, Relaxed);
                d.size.fetch_add(f.size, Relaxed);
                d.alloc.fetch_add(f.alloc, Relaxed);
                d.files.fetch_add(1, Relaxed);
                d.largest.fetch_max(f.size, Relaxed);
            }
            n.flags.fetch_and(!GONE, Relaxed);
            back.push(f.id);
        }
        still.reverse();
        *all = still;
        back
    }

    fn set_largest(&self, d: &Dir) {
        let first = d.first.load(Relaxed);
        let files = (first..first + d.count.load(Relaxed)).map(|i| self.nodes.at(i)).filter(|n| n.flags.load(Relaxed) & (DIR | POINTS | LINK | GONE) == 0);
        d.largest.store(files.map(|n| n.size.load(Relaxed)).max().unwrap_or(0), Relaxed);
    }

    pub fn is_cloud(&self, id: NodeId) -> bool {
        self.flag(id, CLOUD)
    }

    pub(crate) fn place(&self, id: NodeId) -> Option<u32> {
        self.is_dir(id).then(|| self.nodes.at(id).size.load(Relaxed) as u32)
    }

    pub fn state(&self, id: NodeId) -> Option<State> {
        State::from_u8(self.dirs.at(self.place(id)?).state.load(Acquire))
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        let d = self.nodes.at(id).dir.load(Relaxed);
        (d != NONE).then(|| self.dirs.at(d).node.load(Relaxed))
    }

    /// How many folders are known so far; they have the places below this number.
    pub(crate) fn places(&self) -> u32 {
        self.dirs.len()
    }

    /// The entries of the folder at `place`, once it is listed.
    pub(crate) fn listed(&self, place: u32) -> Option<std::ops::Range<NodeId>> {
        let d = self.dirs.at(place);
        let first = (d.state.load(Acquire) > State::Waiting as u8).then(|| d.first.load(Relaxed))?;
        Some(first..first + d.count.load(Relaxed))
    }

    /// The entries directly in `id`, in no order; none for a file.
    pub fn children(&self, id: NodeId) -> std::ops::Range<NodeId> {
        let Some(p) = self.place(id) else { return 0..0 };
        let d = self.dirs.at(p);
        if d.state.load(Acquire) <= State::Waiting as u8 {
            return 0..0;
        }
        let first = d.first.load(Relaxed);
        first..first + d.count.load(Relaxed)
    }

    pub fn name_bytes(&self, id: NodeId) -> &[u8] {
        let n = self.nodes.at(id);
        self.names.get(n.name.load(Relaxed), n.len.load(Relaxed) as usize)
    }

    pub fn name(&self, id: NodeId) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.name_bytes(id))
    }

    pub fn kind(&self, id: NodeId) -> Kind {
        Kind::from_u8(self.nodes.at(id).kind.load(Relaxed))
    }

    pub fn path(&self, id: NodeId) -> PathBuf {
        let mut up = Vec::new();
        let mut at = id;
        while let Some(p) = self.parent(at) {
            up.push(at);
            at = p;
        }
        let mut path = self.root.clone();
        let mut units = Vec::new();
        for i in up.into_iter().rev() {
            units.clear();
            to_utf16(self.name_bytes(i), &mut units);
            path.push(OsString::from_wide(&units));
        }
        path
    }

    /// A file's own numbers, or a folder's total out of `totals`.
    pub fn total(&self, id: NodeId, totals: &Totals) -> Total {
        if self.is_gone(id) {
            return Total::default();
        }
        if let Some(p) = self.place(id) {
            // (a folder found after `totals` was taken)
            return totals.all.get(p as usize).copied().unwrap_or_default();
        }
        if !totals.shows(self, id) {
            return Total::default();
        }
        let n = self.nodes.at(id);
        Total {
            size: n.size.load(Relaxed),
            alloc: n.alloc.load(Relaxed),
            files: (n.flags.load(Relaxed) & (LINK | POINTS) == 0) as u32,
            mtime: n.mtime.load(Relaxed),
            largest: n.size.load(Relaxed),
            ..Default::default()
        }
    }

    pub fn weight(&self, id: NodeId, totals: &Totals, m: Metric) -> u64 {
        m.of(&self.total(id, totals))
    }

    /// The entry at `path`, compared as Windows does (without case).
    pub fn find(&self, path: &Path) -> Option<NodeId> {
        path.strip_prefix(&self.root).ok()?.components().try_fold(0, |at, c| {
            let want = c.as_os_str().to_string_lossy().to_lowercase();
            self.children(at).find(|&k| self.name(k).to_lowercase() == want)
        })
    }

    /// Everything below `folder`, all levels.
    pub(crate) fn below(&self, folder: NodeId) -> impl ParallelIterator<Item = NodeId> + '_ {
        let (mut open, mut dirs) = (vec![folder], Vec::new());
        while let Some(f) = open.pop() {
            dirs.push(f);
            open.extend(self.children(f).filter(|&c| self.is_dir(c) && !self.is_gone(c)));
        }
        dirs.into_par_iter().flat_map_iter(|f| self.children(f)).filter(|&id| !self.is_gone(id))
    }
}

impl Totals {
    pub fn root(&self) -> Total {
        self.all.first().copied().unwrap_or_default()
    }

    /// Whether the entry is one to show: without a filter all are, else a file that passes, and a folder with one in it.
    pub fn shows(&self, tree: &Tree, id: NodeId) -> bool {
        self.hits.as_ref().is_none_or(|(hits, some)| match tree.place(id) {
            Some(p) => some.get(p as usize).copied().unwrap_or(false),
            None => hits.has(id),
        })
    }

    /// From now on the map and the lists show these as one thing each. The sums do not change.
    pub fn show_as_one(&mut self, piles: Piles) {
        self.piles = piles;
    }

    pub fn piles(&self) -> &Piles {
        &self.piles
    }

    /// The numbered files that `id` stands for.
    pub fn pile(&self, id: NodeId) -> Option<&Pile> {
        self.piles.of(id)
    }

    /// The totals of an entry as it is shown: of a file that stands for a pile, those of the pile.
    pub fn seen(&self, tree: &Tree, id: NodeId) -> Total {
        self.pile(id).map_or_else(|| tree.total(id, self), |p| p.total)
    }

    /// What an entry weighs in the map and the lists: nothing for a file that another one stands for.
    pub(crate) fn weight(&self, tree: &Tree, id: NodeId, m: Metric) -> u64 {
        self.piles.weight(tree, id, self, m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file packed by Windows with two names: only the name met first was asked for its size on the disk.
    #[test]
    fn a_packed_file_keeps_its_size_on_disk_whichever_name_counts() {
        for asked_first in [true, false] {
            let t = Tree::new(Path::new(r"X:\"));
            let mut w = Worker::default();
            let mut entry = |name: &str, alloc, flags| Entry { size: 1000, alloc, record: 40, flags, len: name.len() as u16, name: t.names.push(&mut w.names, name.as_bytes()).unwrap(), ..Default::default() };
            let list = if asked_first { [entry("a", 400, 0), entry("b", 0, LINK)] } else { [entry("a", 0, LINK), entry("b", 400, 0)] };
            t.add_listing(&mut w, 0, &list, State::Listed).unwrap();
            t.settle_links(vec![w], |_| None);
            let all = t.total(0, &t.totals());
            assert_eq!((all.size, all.alloc, all.files), (1000, 400, 1), "asked first: {asked_first}");
        }
    }

    /// X:\ has a (1 and 2 bytes, and deep with 4) and a file of 8.
    fn small() -> Tree {
        let t = Tree::new(Path::new(r"X:\"));
        t.volume.store(7, Relaxed);
        let mut w = Worker::default();
        let mut entry = |name: &str, size, flags| Entry { size, alloc: size * 10, record: 40 + size as u32, flags, mtime: size as u32, len: name.len() as u16, name: t.names.push(&mut w.names, name.as_bytes()).unwrap(), ..Default::default() };
        let lists = [vec![entry("a", 0, DIR), entry("8", 8, 0)], vec![entry("1", 1, 0), entry("2", 2, 0), entry("deep", 100, DIR)], vec![entry("4", 4, 0)]];
        for (i, l) in lists.iter().enumerate() {
            t.add_listing(&mut w, i as u32, l, State::Listed).unwrap();
        }
        t
    }

    #[test]
    fn what_comes_back_counts_as_before() {
        let t = small();
        let n = |p: &str| t.find(&Path::new(r"X:\").join(p)).unwrap();
        let all = || { let all = t.totals(); (0..t.len()).map(|i| t.total(i, &all)).collect::<Vec<_>>() };
        let before = all();
        assert_eq!((before[0].size, before[0].alloc, before[0].files, before[0].dirs, before[0].largest), (15, 150, 4, 2, 8));
        let (a, one, deep, four, eight) = (n("a"), n(r"a\1"), n(r"a\deep"), n(r"a\deep\4"), n("8"));
        // one after the other, each in what goes next, and all at once back
        for list in [vec![eight], vec![one], vec![a], vec![four, deep, one, a, eight], vec![a, eight]] {
            list.iter().for_each(|&n| t.forget(n));
            assert!(all()[0].size < 15);
            let mut back = t.take_back(&list);
            (back.sort_unstable(), assert_eq!(all(), before, "{list:?}"));
            let mut list = list;
            list.sort_unstable();
            assert_eq!(back, list);
            assert!(t.take_back(&list).is_empty() && all() == before, "twice");
        }
    }

    #[test]
    fn nothing_comes_back_into_a_folder_that_is_gone() {
        let t = small();
        let n = |p: &str| t.find(&Path::new(r"X:\").join(p)).unwrap();
        let (a, one, two) = (n("a"), n(r"a\1"), n(r"a\2"));
        [one, two, a].iter().for_each(|&n| t.forget(n));
        let size = || t.total(0, &t.totals()).size;
        assert!(t.take_back(&[one]).is_empty() && size() == 8);
        // the folder as it was when it went, without what had gone before
        assert_eq!((t.take_back(&[a]), size()), (vec![a], 12));
        assert_eq!((t.take_back(&[one]), size()), (vec![one], 13));
        assert!(t.is_gone(two));
    }

    #[test]
    fn what_was_forgotten_is_found_by_its_path_or_by_who_it_is() {
        let t = small();
        let n = |p: &str| t.find(&Path::new(r"X:\").join(p)).unwrap();
        let (one, two) = (n(r"a\1"), n(r"a\2"));
        let id = |file| FileId { volume: 7, file };
        let one_was = |p: &'static str, i| t.find_forgotten(&[(Path::new(p), id(i))])[0];
        assert_eq!(one_was(r"X:\a\1", 41), None, "it is still there");
        (t.forget(one), t.forget(two));
        assert_eq!((one_was(r"x:\A\1", 41), one_was(r"X:\a\1", 42), one_was(r"Y:\other\1", 41), one_was(r"Y:\other\3", 41)), (Some(one), None, Some(one), None));
    }
}
