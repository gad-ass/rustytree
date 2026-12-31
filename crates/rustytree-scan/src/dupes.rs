//! Files with the same content, the cheapest question first and each one asked only of what the last one left:
//!
//! 1. the same size: out of the tree, no file is touched, and most of them end here;
//! 2. the same first and last 64 KB (files up to 128 KB are read whole here);
//! 3. the same whole content.
//!
//! What is read is told apart by SHA-256, Windows' own. Two names of one file (hard links) are one file and no copies. A file whose contents
//! lie in the cloud is passed over before it is opened, so nothing is downloaded. What cannot be read, or is no longer what the scan
//! saw, is counted and left out.
//!
//! The frames of a numbered sequence ([`frames`](crate::frames)) are no copies of each other: a shot that begins with a still picture has
//! many that are the same, and it needs every one. So only a whole sequence can be a copy, of another one with the same numbers and the
//! same content frame by frame. A frame that lies somewhere else on its own too is the one that stays. The idea and the steps are those of rustyfiles' `crates/rf-win/src/duplicates.rs` (MIT, (c) 2026 Özer Güzel).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::piles::Numbered;
use crate::sys;
use crate::tree::{FileId, NodeId, Totals, Tree};

/// What the second step reads at each end of a file.
const EDGE: u64 = 64 << 10;
/// What all readers together keep in memory, and the most for one. (Of less at a time an SSD gives a large file more slowly.)
const BUFFERS: u64 = 6 << 20;
const BUFFER: u64 = 1 << 20;
/// A larger file is read whole in parts of this size, several of them at once where the drive bears it: Windows' SHA-256 of one stream is
/// slower than an SSD. (Small in the tests, so that they have files of many parts.)
const PART: u64 = if cfg!(test) { 96 << 10 } else { 32 << 20 };

type Print = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    Sizes,
    Edges,
    Whole,
}

/// The user's files and the parts of programs are searched apart: every program needs its own copy, so those are read only when asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Own,
    Parts,
}

/// How far a search is. The files and bytes are those of the step it is in.
#[derive(Default)]
pub struct Progress {
    left: Mutex<Arc<Vec<NodeId>>>,
    step: AtomicU8,
    files: AtomicU64,
    all_files: AtomicU64,
    bytes: AtomicU64,
    all_bytes: AtomicU64,
}

impl Progress {
    pub fn step(&self) -> Step {
        [Step::Sizes, Step::Edges, Step::Whole][self.step.load(Relaxed).min(2) as usize]
    }

    /// Files done and all of them.
    pub fn files(&self) -> (u64, u64) {
        (self.files.load(Relaxed), self.all_files.load(Relaxed))
    }

    pub fn bytes(&self) -> (u64, u64) {
        (self.bytes.load(Relaxed), self.all_bytes.load(Relaxed))
    }

    /// The files that can still turn out to have copies. Another list with each step, never a changed one.
    pub fn left(&self) -> Arc<Vec<NodeId>> {
        self.left.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn leave(&self, files: impl Iterator<Item = NodeId>) {
        *self.left.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(files.collect());
    }

    fn begin(&self, step: Step, files: usize, bytes: u64) {
        [&self.files, &self.bytes].iter().for_each(|x| x.store(0, Relaxed));
        self.all_files.store(files as u64, Relaxed);
        self.all_bytes.store(bytes, Relaxed);
        self.step.store(step as u8, Relaxed);
    }
}

/// One frame of a sequence, as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub node: NodeId,
    pub id: FileId,
    pub written: u64,
    pub size: u64,
}

/// One file of a group, or one whole sequence, which its first frame stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub node: NodeId,
    pub id: FileId,
    /// When it was last written to (a FILETIME), as it was read.
    pub written: u64,
    /// When it came to be there; of a sequence its first frame.
    pub made: u64,
    /// It lies where a browser put it.
    pub fetched: bool,
    /// How many names it has on its drive. With more than one, taking this one away frees nothing.
    pub names: u32,
    /// Windows, a program or the account needs it where it is.
    pub kept: bool,
    /// Part of a program, which needs its own ([`parts`](crate::parts)): it goes only when it is marked by hand.
    pub part: bool,
    /// A frame of a sequence, which would have a gap without it: it stays.
    pub in_run: bool,
    /// All frames of a whole sequence, by number; empty for a file.
    pub frames: Arc<[Frame]>,
}

impl Copy {
    /// It has to stay where it is.
    pub fn stays(&self) -> bool {
        self.kept || self.in_run
    }

    /// One of the user's own that is the one to stay: with other names it frees nothing, and a sequence needs its frame.
    pub fn is_first_to_stay(&self) -> bool {
        self.in_run || self.names > 1 && !self.kept
    }

    /// Whether the space is free once this one is gone.
    pub fn frees(&self) -> bool {
        self.names < 2 && !self.stays()
    }

    /// Its file, or the files of the sequence.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.frames.is_empty().then_some(self.node).into_iter().chain(self.frames.iter().map(|f| f.node))
    }

    /// How many files go with it.
    pub fn count(&self) -> u64 {
        self.frames.len().max(1) as u64
    }

    /// Whether it is another one than `o` in every file.
    pub fn is_other_than(&self, o: &Copy) -> bool {
        self.id != o.id && self.frames.iter().zip(o.frames.iter()).all(|(a, b)| a.id != b.id)
    }
}

/// Files with the same content, or whole sequences (then `size` is that of all their frames): two or more, in the order of their paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    pub files: Vec<Copy>,
}

impl Group {
    /// What is free when only one copy of the user's own stays, beside those that have to be where they are.
    pub fn wasted(&self) -> u64 {
        let n = self.files.iter().filter(|c| c.frees()).count();
        self.size * if self.files.iter().any(Copy::is_first_to_stay) { n as u64 } else { n.saturating_sub(1) as u64 }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Found {
    /// What frees the most comes first.
    pub groups: Vec<Group>,
    /// Files of a size that others have too, which could not be compared.
    pub skipped: u32,
    /// In a search of the user's files: how many parts of programs have the size of another one, and what they take. None of them was read.
    pub parts: (u64, u64),
    /// The size of each of them.
    pub part_sizes: Vec<u64>,
    /// Stopped: what is listed is right, and there may be more.
    pub cancelled: bool,
}

/// Whether a file is still the one the search read. No contents are read.
pub fn is_unchanged(tree: &Tree, size: u64, c: &Copy) -> bool {
    let same = |node: NodeId, id: FileId, size: u64, written: u64| {
        let p = tree.path(node);
        let ok = |a: u32| a & (sys::CLOUD_ATTRS | sys::FILE_ATTRIBUTE_DIRECTORY) == 0;
        sys::look(&p).is_some_and(|l| ok(l.attrs) && l.size == size && l.written == written)
            && sys::open_file(&p, false).and_then(|f| sys::known(&f)).is_some_and(|k| (k.id, k.size, k.written) == (id, size, written))
    };
    if c.frames.is_empty() { same(c.node, c.id, size, c.written) } else { c.frames.iter().all(|f| same(f.node, f.id, f.size, f.written)) }
}

/// Whether it lies in a Recycle Bin. What waits there to be emptied is no copy: it must not pass for the one that stays.
fn is_in_a_bin(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("$recycle.bin"))
}

/// The files below `folder` of `min` bytes or more (never empty ones) whose size another one has too, by size.
fn same_size(tree: &Tree, folder: NodeId, min: u64) -> Vec<Vec<(NodeId, u64)>> {
    let (none, min) = (Totals::default(), min.max(1));
    let size = |id: NodeId| tree.total(id, &none).size;
    let file = |id: &NodeId| !tree.is_dir(*id) && !tree.is_link(*id);
    let mut all: Vec<(NodeId, u64)> = tree.below(folder).filter(file).map(|id| (id, size(id))).filter(|f| f.1 >= min).collect();
    if folder != 0 {
        // A file with several names has its size at one of them. When that one lies outside, a name in here stands for it.
        let extra: Vec<(u64, NodeId)> = tree.below(folder).filter(|&id| tree.is_extra_name(id)).filter_map(|id| Some((tree.file_id(id)?.file, id))).collect();
        let mut here: HashMap<u64, NodeId> = HashMap::new();
        extra.into_iter().for_each(|(f, id)| _ = here.entry(f).or_insert(id));
        if !here.is_empty() {
            all.iter().filter_map(|f| tree.file_id(f.0)).for_each(|i| _ = here.remove(&i.file));
            let outside = (1..tree.len()).into_par_iter().filter(file).filter(|&id| !tree.is_extra_name(id) && size(id) >= min);
            all.par_extend(outside.filter_map(|id| Some((*here.get(&tree.file_id(id)?.file)?, size(id)))));
        }
    }
    all.par_sort_unstable_by_key(|&(id, s)| (s, id));
    all.chunk_by(|a, b| a.1 == b.1).filter(|g| g.len() > 1).map(<[_]>::to_vec).collect()
}

/// A file whose edges were read.
#[derive(Clone)]
struct Seen {
    copy: Copy,
    size: u64,
    print: Print,
}

/// What was read of a file, and when it was last written to then.
#[derive(Clone)]
struct Past {
    seen: Seen,
    whole: Option<Print>,
}

/// What the searches in one scan have read. A file that is as it was then is not read again by the next one, which may look at smaller
/// files too.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<NodeId, Past>>);

impl Memory {
    /// Its edges' print, when they were read of this size and this time.
    fn edges(&self, node: NodeId, size: u64, written: u64) -> Option<Seen> {
        self.lock().get(&node).map(|r| &r.seen).filter(|s| (s.size, s.copy.written) == (size, written)).cloned()
    }

    fn whole(&self, s: &Seen) -> Option<Print> {
        self.lock().get(&s.copy.node).filter(|r| (r.seen.size, r.seen.copy.written, r.seen.copy.id) == (s.size, s.copy.written, s.copy.id))?.whole
    }

    fn keep(&self, s: &Seen, whole: Option<Print>) {
        self.lock().insert(s.copy.node, Past { seen: s.clone(), whole });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<NodeId, Past>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Search<'a> {
    tree: &'a Tree,
    cancel: &'a AtomicBool,
    progress: &'a Progress,
    memory: &'a Memory,
    skipped: AtomicU32,
    whose: Whose,
    /// The frames of all sequences.
    in_run: HashSet<NodeId>,
}

impl Search<'_> {
    /// Reads on from where the file stands. `None`: stopped, or it ended early.
    fn read(&self, f: &mut File, h: &mut sys::Sha, mut left: u64) -> Option<()> {
        let most = BUFFER.min(BUFFERS / rayon::current_num_threads() as u64);
        let mut buffer = vec![0u8; left.min(most) as usize];
        while left > 0 {
            if self.cancel.load(Relaxed) {
                return None;
            }
            let want = left.min(most) as usize;
            let n = f.read(&mut buffer[..want]).ok().filter(|&n| n > 0)?;
            h.add(&buffer[..n])?;
            left -= n as u64;
            self.progress.bytes.fetch_add(n as u64, Relaxed);
        }
        Some(())
    }

    fn edges(&self, node: NodeId, size: u64, kept: bool) -> Option<Seen> {
        let p = self.tree.path(node);
        // (asked without opening it: opening is what makes Windows fetch a file from the cloud)
        let l = sys::look(&p)?;
        if self.tree.is_cloud(node) || l.attrs & (sys::CLOUD_ATTRS | sys::FILE_ATTRIBUTE_DIRECTORY) != 0 || l.size != size {
            return None;
        }
        if let Some(s) = self.memory.edges(node, size, l.written) {
            self.progress.bytes.fetch_add(size.min(2 * EDGE), Relaxed);
            let copy = Copy { kept, part: self.whose == Whose::Parts, in_run: self.in_run.contains(&node), ..s.copy };
            return Some(Seen { copy, ..s });
        }
        let mut f = sys::open_file(&p, true)?;
        let k = sys::known(&f)?;
        if k.size != size || self.tree.file_id(node).is_some_and(|id| id != k.id) {
            return None;
        }
        let mut h = sys::Sha::new()?;
        if size <= 2 * EDGE {
            self.read(&mut f, &mut h, size)?;
        } else {
            self.read(&mut f, &mut h, EDGE)?;
            f.seek(SeekFrom::End(-(EDGE as i64))).ok()?;
            self.read(&mut f, &mut h, EDGE)?;
        }
        let seen = Seen { copy: Copy { node, id: k.id, written: k.written, made: k.made, fetched: false, names: k.names, kept, part: self.whose == Whose::Parts, in_run: self.in_run.contains(&node), frames: Arc::default() }, size, print: h.end()? };
        self.memory.keep(&seen, None);
        Some(seen)
    }

    /// The whole content's print of a file that is still the one whose edges were read, before this and after it. That of a file of
    /// several parts is the print of all their prints: it says as much, and is only compared with those of files of the same size.
    fn whole(&self, s: &Seen) -> Option<Print> {
        if let Some(p) = self.memory.whole(s) {
            self.progress.bytes.fetch_add(s.size, Relaxed);
            return Some(p);
        }
        let same = |f: &File| sys::known(f).is_some_and(|k| (k.id, k.size, k.written) == (s.copy.id, s.size, s.copy.written));
        let path = self.tree.path(s.copy.node);
        let part = |i: u32| {
            let at = i as u64 * PART;
            // (opened for each part: two readers of one open file would wait for each other)
            let mut f = sys::open_file(&path, true).filter(&same)?;
            f.seek(SeekFrom::Start(at)).ok()?;
            let mut h = sys::Sha::new()?;
            self.read(&mut f, &mut h, PART.min(s.size - at))?;
            if same(&f) { h.end() } else { None }
        };
        let print = match u32::try_from(s.size.div_ceil(PART)).ok()? {
            0 | 1 => part(0)?,
            n => {
                let all: Vec<Print> = (0..n).into_par_iter().with_max_len(1).map(part).collect::<Option<_>>()?;
                let mut h = sys::Sha::new()?;
                h.add(all.as_flattened())?;
                h.end()?
            }
        };
        self.memory.keep(s, Some(print));
        Some(print)
    }

    /// One step over many files, some at a time.
    fn step<T: Sync, R: Send>(&self, list: &[T], work: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
        list.par_iter().with_max_len(1).filter_map(|t| {
            let r = if self.cancel.load(Relaxed) { None } else { work(t) };
            self.progress.files.fetch_add(1, Relaxed);
            if r.is_none() && !self.cancel.load(Relaxed) {
                self.skipped.fetch_add(1, Relaxed);
            }
            r
        }).collect()
    }
}

/// The files split into groups of one print, further names of one file taken as one, and only groups in which something can go.
fn groups(mut all: Vec<Seen>) -> Vec<Vec<Seen>> {
    all.sort_by_key(|s| (s.size, s.print, s.copy.id.volume, s.copy.id.file, s.copy.node));
    // (only a file that has several names: a drive that knows no ids may say the same number for all)
    all.dedup_by(|b, a| a.copy.names > 1 && b.copy.id == a.copy.id);
    all.chunk_by(|a, b| (a.size, a.print) == (b.size, b.print)).filter(|g| g.len() > 1 && g.iter().any(|s| !s.copy.stays())).map(<[_]>::to_vec).collect()
}

/// A sequence whose numbers and sizes another one has too.
#[derive(Clone)]
struct Run {
    files: Vec<NodeId>,
    kept: bool,
}

/// The sequences below `folder` that may be copies, by their looks: the same numbers, and the same size of each frame. No file is touched.
fn runs(tree: &Tree, folder: NodeId, min: u64, sets: &[Vec<(i64, NodeId)>], ours: impl Fn(&Path) -> bool, keep: impl Fn(&Path) -> bool) -> Vec<Vec<Run>> {
    let none = Totals::default();
    let size = |n: NodeId| tree.total(n, &none).size;
    let is_here = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| n == folder);
    let mut by_looks: HashMap<Vec<(i64, u64)>, Vec<Run>> = HashMap::new();
    // (a further name of a file weighs nothing here, so a sequence with one is like no other and is left out)
    for s in sets.iter().filter(|s| s.first().is_some_and(|f| is_here(f.1)) && !s.iter().any(|f| tree.is_extra_name(f.1))) {
        let looks: Vec<(i64, u64)> = s.iter().map(|&(n, f)| (n, size(f))).collect();
        if s.len() > 1 && looks.iter().map(|l| l.1).sum::<u64>() >= min.max(1) {
            by_looks.entry(looks).or_default().push(Run { files: s.iter().map(|f| f.1).collect(), kept: false });
        }
    }
    let mut out: Vec<Vec<Run>> = by_looks.into_values().filter(|g| g.len() > 1).filter_map(|g| {
        let first = |r: &Run| tree.path(r.files[0]);
        let mut g: Vec<Run> = g.into_iter().filter(|r| !is_in_a_bin(&first(r)) && ours(&first(r))).collect();
        g.iter_mut().for_each(|r| r.kept = r.files.iter().any(|&f| keep(&tree.path(f))));
        (g.len() > 1 && g.iter().any(|r| !r.kept)).then_some(g)
    }).collect();
    out.sort_by_key(|g| g[0].files[0]);
    out
}

/// Those of them whose frames have the same prints, one by one. One with a frame that could not be read is like no other.
fn alike(all: Vec<Vec<Run>>, print: impl Fn(NodeId) -> Option<Print>) -> Vec<Vec<Run>> {
    all.into_iter().flat_map(|g| {
        let mut same: Vec<(Vec<Print>, Vec<Run>)> = Vec::new();
        for r in g {
            let Some(p) = r.files.iter().map(|&f| print(f)).collect::<Option<Vec<_>>>() else { continue };
            match same.iter_mut().find(|s| s.0 == p) {
                Some(s) => s.1.push(r),
                None => same.push((p, vec![r])),
            }
        }
        same.into_iter().map(|s| s.1).filter(|g| g.len() > 1 && g.iter().any(|r| !r.kept))
    }).collect()
}

/// Searches the files below `folder`, those of the user or those that are `part` of a program. `keep` says of a path that the file has to
/// stay where it is: groups of such files alone are left out before anything of them is read. `fetched`: see [`Copy`].
#[allow(clippy::too_many_arguments)]
pub fn find(tree: &Tree, folder: NodeId, min: u64, whose: Whose, part: impl Fn(&Path) -> bool + Sync, keep: impl Fn(&Path) -> bool + Sync, fetched: impl Fn(&Path) -> bool, cancel: &AtomicBool, progress: &Progress, memory: &Memory) -> Found {
    let mut numbered = Numbered::with_caches();
    numbered.read(tree);
    let sets: Vec<Vec<(i64, NodeId)>> = numbered.whole(tree).collect();
    let s = Search { tree, cancel, progress, memory, skipped: AtomicU32::new(0), whose, in_run: sets.iter().flatten().map(|f| f.1).collect() };
    let parts = Mutex::new(Vec::new());
    progress.begin(Step::Sizes, 0, 0);
    let mut todo: Vec<(NodeId, u64, bool)> = same_size(tree, folder, min).into_par_iter().flat_map_iter(|g| {
        let paths = g.into_iter().map(|(id, size)| (id, size, tree.path(id))).filter(|f| !is_in_a_bin(&f.2));
        let (theirs, own): (Vec<_>, Vec<_>) = paths.partition(|f| part(&f.2));
        let worth = |g: Vec<(NodeId, u64, std::path::PathBuf)>| {
            let g: Vec<_> = if g.len() < 2 { Vec::new() } else { g.into_iter().map(|(id, size, p)| (id, size, cancel.load(Relaxed) || keep(&p))).collect() };
            // (the frames of sequences alone are nothing to compare here)
            if g.iter().all(|f| f.2 || s.in_run.contains(&f.0)) { Vec::new() } else { g }
        };
        let theirs = worth(theirs);
        if whose == Whose::Parts {
            return theirs;
        }
        parts.lock().unwrap_or_else(|e| e.into_inner()).extend(theirs.iter().map(|f| f.1));
        worth(own)
    }).collect();
    let mut runs = if cancel.load(Relaxed) { Vec::new() } else { runs(tree, folder, min, &sets, |p| part(p) == (whose == Whose::Parts), &keep) };
    let size = |id: NodeId| tree.total(id, &Totals::default()).size;
    let there: HashSet<NodeId> = todo.iter().map(|f| f.0).collect();
    todo.extend(runs.iter().flatten().flat_map(|r| r.files.iter().map(|&f| (f, size(f), r.kept))).filter(|f| !there.contains(&f.0)));
    progress.leave(todo.iter().map(|f| f.0));
    progress.begin(Step::Edges, todo.len(), todo.iter().map(|f| f.1.min(2 * EDGE)).sum());
    let seen = s.step(&todo, |&(id, size, kept)| s.edges(id, size, kept));
    let mut read: HashMap<NodeId, Seen> = if runs.is_empty() { HashMap::new() } else { seen.iter().map(|s| (s.copy.node, s.clone())).collect() };
    runs = alike(runs, |n| read.get(&n).map(|s| s.print));
    let (mut done, open): (Vec<_>, Vec<_>) = groups(seen).into_iter().partition(|g| g[0].size <= 2 * EDGE);
    let mut open: Vec<Seen> = open.into_iter().flatten().collect();
    let there: HashSet<NodeId> = open.iter().map(|s| s.copy.node).collect();
    open.extend(runs.iter().flatten().flat_map(|r| &r.files).filter(|n| !there.contains(n)).filter_map(|n| read.get(n)).filter(|s| s.size > 2 * EDGE).cloned());
    progress.leave(done.iter().flatten().chain(&open).map(|s| s.copy.node).chain(runs.iter().flatten().flat_map(|r| r.files.iter().copied())));
    progress.begin(Step::Whole, open.len(), open.iter().map(|f| f.size).sum());
    let whole = s.step(&open, |f| Some(Seen { print: s.whole(f)?, ..f.clone() }));
    // (of a large file only what was read whole counts from here on)
    open.iter().for_each(|s| _ = read.remove(&s.copy.node));
    if !runs.is_empty() {
        read.extend(whole.iter().map(|s| (s.copy.node, s.clone())));
    }
    runs = alike(runs, |n| read.get(&n).map(|s| s.print));
    done.extend(groups(whole));
    let mut found: Vec<Group> = done.into_iter().map(|g| {
        let size = g[0].size;
        let mut files: Vec<Copy> = g.into_iter().map(|s| s.copy).collect();
        files.sort_by_cached_key(|c| tree.path(c.node));
        Group { size, files }
    }).collect();
    found.extend(runs.into_iter().filter_map(|g| {
        let one = |r: &Run| {
            let all: Vec<&Seen> = r.files.iter().filter_map(|n| read.get(n)).collect();
            let frames = all.iter().map(|s| Frame { node: s.copy.node, id: s.copy.id, written: s.copy.written, size: s.size }).collect();
            let (written, made, names) = (all.iter().map(|s| s.copy.written).max()?, all.iter().map(|s| s.copy.made).min()?, all.iter().map(|s| s.copy.names).max()?);
            Some(Copy { written, made, names, kept: r.kept, in_run: false, frames, ..all.first()?.copy.clone() })
        };
        let mut files: Vec<Copy> = g.iter().filter_map(one).collect();
        let size = files.first()?.frames.iter().map(|f| f.size).sum();
        files.sort_by_cached_key(|c| tree.path(c.node));
        // (frames that are one file under two names are no copies)
        let mut ids = HashSet::new();
        files.retain(|c| c.names < 2 || c.frames.iter().filter(|f| !ids.insert((f.id.volume, f.id.file))).count() == 0);
        (files.len() > 1).then_some(Group { size, files })
    }));
    found.iter_mut().flat_map(|g| &mut g.files).for_each(|c| c.fetched = fetched(&tree.path(c.node)));
    found.sort_by_key(|g| (std::cmp::Reverse((g.wasted(), g.size)), g.files[0].node));
    let part_sizes = parts.into_inner().unwrap_or_else(|e| e.into_inner());
    Found { groups: found, skipped: s.skipped.into_inner(), parts: (part_sizes.len() as u64, part_sizes.iter().sum()), part_sizes, cancelled: cancel.load(Relaxed) }
}

/// A search in the background. Dropping it stops it.
pub struct Running {
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Found>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    pub fn start(tree: Arc<Tree>, folder: NodeId, min: u64, whose: Whose, keep: fn(&Path) -> bool, fetched: fn(&Path) -> bool, memory: Arc<Memory>) -> Running {
        let (progress, cancel, result) = (Arc::<Progress>::default(), Arc::<AtomicBool>::default(), Arc::<Mutex<Option<Found>>>::default());
        let (p, c, r) = (progress.clone(), cancel.clone(), result.clone());
        let thread = std::thread::Builder::new().name("rustytree-copies".into()).spawn(move || {
            // (A disk that turns has one head: more readers would only make it jump. One without heads answers many at once, and most of a
            // search is waiting for small reads. A drive that does not say, one in the network say, may be either.)
            let threads = match sys::has_heads(tree.root()) {
                Some(true) => 1,
                Some(false) => std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(4, 16),
                None => 4,
            };
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|i| format!("rustytree-copies-{i}")).start_handler(|_| sys::lower_priority()).build();
            if let Ok(pool) = pool {
                let found = pool.install(|| find(&tree, folder, min, whose, crate::parts::is_part, keep, fetched, &c, &p, &memory));
                *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
            }
        });
        Running { progress, cancel, result, thread: thread.ok() }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Relaxed);
    }

    /// What was found, once it has ended. (A search whose thread fell ends like a stopped one.)
    pub fn take(&self) -> Option<Found> {
        let ended = self.thread.as_ref().is_none_or(|t| t.is_finished());
        let found = self.result.lock().unwrap_or_else(|e| e.into_inner()).take();
        found.or_else(|| ended.then(|| Found { cancelled: true, ..Default::default() }))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Scan};
    use std::fs;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("rustytree-copies-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            p
        }
        fn scan(&self) -> Arc<Tree> {
            Scan::start(&self.0, Options::default()).wait().unwrap().0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn search(t: &Tree, folder: NodeId, min: u64, keep: impl Fn(&Path) -> bool + Sync) -> Found {
        // (the folder for temporary files lies where programs keep theirs)
        find(t, folder, min, Whose::Own, |_| false, keep, |_| false, &AtomicBool::new(false), &Progress::default(), &Memory::default())
    }

    fn names(t: &Tree, f: &Found) -> Vec<Vec<String>> {
        f.groups.iter().map(|g| g.files.iter().map(|c| t.name(c.node).into_owned()).collect()).collect()
    }

    fn noise(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
    }

    #[test]
    fn a_copy_says_when_it_came_and_whether_it_was_fetched() {
        let d = Temp::new("made");
        let (a, b) = (d.file("a.bin", b"the same"), d.file("Downloads/b.bin", b"the same"));
        let at = |s: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
        for (p, made) in [(&a, 1_500_000_000), (&b, 1_400_000_000)] {
            let times = std::os::windows::fs::FileTimesExt::set_created(fs::FileTimes::new(), at(made));
            File::options().write(true).open(p).unwrap().set_times(times).unwrap();
        }
        let t = d.scan();
        let f = find(&t, 0, 1, Whose::Own, |_| false, |_| false, |p| p.ends_with("Downloads/b.bin"), &AtomicBool::new(false), &Progress::default(), &Memory::default());
        let mut said: Vec<_> = f.groups[0].files.iter().map(|c| (t.name(c.node).into_owned(), crate::unix(c.made as i64), c.fetched)).collect();
        said.sort();
        assert_eq!(said, [("a.bin".to_string(), 1_500_000_000, false), ("b.bin".to_string(), 1_400_000_000, true)]);
    }

    #[test]
    fn a_print_is_the_known_one() {
        let mut h = sys::Sha::new().unwrap();
        h.add(b"a").and_then(|_| h.add(b"bc")).unwrap();
        let hex: String = h.end().unwrap().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn the_same_content_is_found_and_what_only_looks_like_it_is_not() {
        let d = Temp::new("find");
        let big = noise(400_000);
        d.file("a.bin", &big);
        d.file("sub/b.bin", &big);
        // the same size, and one byte is another: at the start, at the end, and in the middle, where only reading all of it tells
        for (name, at) in [("head", 0), ("tail", big.len() - 1), ("middle", 200_000)] {
            let mut other = big.clone();
            other[at] ^= 1;
            d.file(name, &other);
        }
        d.file("s1.txt", b"small and the same");
        d.file("s2.txt", b"small and the same");
        d.file("s3.txt", b"small and the sam3");
        d.file("empty1", b"");
        d.file("empty2", b"");
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped, f.cancelled), (vec![vec!["a.bin".to_string(), "b.bin".into()], vec!["s1.txt".into(), "s2.txt".into()]], 0, false));
        assert_eq!((f.groups[0].size, f.groups[0].wasted()), (400_000, 400_000));
        // a smallest size, and one folder alone
        assert_eq!(search(&t, 0, 1000, |_| false).groups.len(), 1);
        assert!(search(&t, t.find(&d.0.join("sub")).unwrap(), 1, |_| false).groups.is_empty());
    }

    /// The still beginning of two shots: frames 1 to 4 are the same in both, and the rest is not.
    #[test]
    fn frames_of_a_sequence_are_no_copies_of_each_other() {
        let d = Temp::new("still");
        for shot in ["day/shot", "night/shot"] {
            for i in 1..=8 {
                d.file(&format!("{shot}.{i:04}.png"), if i < 5 { "a still picture  ".to_string() } else { format!("{shot:10} {i:06}") }.as_bytes());
            }
        }
        let f = search(&d.scan(), 0, 1, |_| false);
        assert!(f.groups.is_empty(), "{:?}", f.groups);
    }

    #[test]
    fn a_whole_sequence_is_one_copy_and_one_with_a_frame_less_is_none() {
        let d = Temp::new("whole");
        // (small frames, and large ones that are read whole; the first three are the same picture)
        let frame = |i: usize| if i < 4 { vec![1; 90] } else if i < 6 { vec![i as u8; 100] } else { noise(200_000 + i) };
        for folder in ["a", "b", "short", "other", "moved"] {
            for i in 1..=7 {
                let mut bytes = frame(i);
                if folder == "other" && i == 7 {
                    bytes[100_000] ^= 1;
                }
                if folder != "short" || i != 7 {
                    d.file(&format!("{folder}/shot.{:04}.exr", if folder == "moved" { i + 100 } else { i }), &bytes);
                }
            }
        }
        let t = d.scan();
        // (also where the smallest size asked for is more than one frame has)
        for min in [1, 300_000] {
            let f = search(&t, 0, min, |_| false);
            assert_eq!(names(&t, &f), [["shot.0001.exr"; 2]], "{min}");
            let g = &f.groups[0];
            let folders: Vec<String> = g.files.iter().map(|c| t.name(t.parent(c.node).unwrap()).into_owned()).collect();
            assert_eq!((folders, g.size, g.wasted()), (vec!["a".to_string(), "b".into()], 400_483, 400_483));
            assert!(g.files.iter().all(|c| c.count() == 7 && c.nodes().count() == 7 && !c.stays() && is_unchanged(&t, g.size, c)));
        }
        // one frame of it changed since
        let f = search(&t, 0, 1, |_| false);
        fs::write(d.0.join("b/shot.0004.exr"), vec![9; 100]).unwrap();
        assert_eq!(f.groups[0].files.iter().map(|c| is_unchanged(&t, f.groups[0].size, c)).collect::<Vec<_>>(), [true, false]);
        assert!(search(&d.scan(), 0, 1, |_| false).groups.is_empty());
    }

    #[test]
    fn a_frame_that_lies_somewhere_alone_too_is_the_one_that_stays() {
        let d = Temp::new("loose");
        (1..=5).for_each(|i| _ = d.file(&format!("shot/a.{i:04}.png"), if i < 3 { b"the first picture" } else { b"and the other ones" }));
        d.file("poster.png", b"the first picture");
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!(names(&t, &f), [["poster.png", "a.0001.png", "a.0002.png"]]);
        let g = &f.groups[0];
        assert_eq!((g.files.iter().map(Copy::stays).collect::<Vec<_>>(), g.wasted()), (vec![false, true, true], 17));
    }

    /// The start of a simulation: many frames in which nothing has happened yet.
    #[test]
    fn a_simulation_is_a_sequence_too_and_the_photos_of_a_camera_are_none() {
        let d = Temp::new("caches");
        for folder in ["sim", "sim old"] {
            for i in 1..=6 {
                d.file(&format!("{folder}/fire.{i:04}.vdb"), if i < 5 { b"nothing burns yet".as_slice() } else { b"and now it does" });
                d.file(&format!("{folder}/points.{i:04}.bgeo.sc"), format!("points {folder:8} {}", if i < 5 { 0 } else { i }).as_bytes());
            }
        }
        (1..=3).for_each(|i| _ = d.file(&format!("camera/IMG_{i:04}.jpg"), b"three times the same photo"));
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!(names(&t, &f), [vec!["fire.0001.vdb"; 2], vec!["IMG_0001.jpg", "IMG_0002.jpg", "IMG_0003.jpg"]]);
        assert!(f.groups[0].files.iter().all(|c| c.count() == 6) && f.groups[1].files.iter().all(|c| c.count() == 1 && !c.stays()));
        // a loose copy of one frame can go, the frames cannot
        d.file("test.vdb", b"and now it does");
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        let loose = f.groups.iter().find(|g| g.files.iter().any(|c| t.name(c.node) == "test.vdb")).unwrap();
        assert!(loose.files.len() == 5 && loose.files.iter().all(|c| c.stays() == (t.name(c.node) != "test.vdb")));
    }

    /// Read in parts, a file has to be the same in each of them, also where one ends and the next begins.
    #[test]
    fn one_other_byte_in_any_part_of_a_large_file_is_seen() {
        let d = Temp::new("parts of a file");
        let big = noise(5 * PART as usize + 77);
        d.file("a", &big);
        d.file("b", &big);
        let p = PART as usize;
        for at in [EDGE as usize, p - 1, p, 2 * p, 3 * p + 5, 5 * p - 1, big.len() - EDGE as usize - 1] {
            let mut other = big.clone();
            other[at] ^= 0x80;
            d.file(&format!("other at {at}"), &other);
        }
        // the same parts in another order
        let mut turned = big.clone();
        (0..p).for_each(|i| turned.swap(p + i, 2 * p + i));
        d.file("turned", &turned);
        let t = d.scan();
        let pr = Progress::default();
        let f = find(&t, 0, 1, Whose::Own, |_| false, |_| false, |_| false, &AtomicBool::new(false), &pr, &Memory::default());
        assert_eq!((names(&t, &f), f.skipped), (vec![vec!["a".to_string(), "b".into()]], 0));
        // (one differs in its last 64 KB; every byte of the other nine was read, and counted once)
        assert_eq!((pr.bytes(), pr.files()), ((9 * big.len() as u64, 9 * big.len() as u64), (9, 9)));
    }

    #[test]
    fn a_file_written_to_between_the_two_readings_has_no_print() {
        let d = Temp::new("between");
        let big = noise(3 * PART as usize);
        let p = d.file("a", &big);
        d.file("b", &big);
        let t = d.scan();
        let (cancel, progress, memory) = (AtomicBool::new(false), Progress::default(), Memory::default());
        let s = Search { tree: &t, cancel: &cancel, progress: &progress, memory: &memory, skipped: AtomicU32::new(0), whose: Whose::Own, in_run: HashSet::new() };
        let seen = s.edges(t.find(&p).unwrap(), big.len() as u64, false).unwrap();
        assert!(s.whole(&seen).is_some());
        let other = Memory::default();
        let s = Search { memory: &other, ..s };
        let mut now = big.clone();
        now[big.len() / 2] ^= 1;
        fs::write(&p, &now).unwrap();
        fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        assert!(s.whole(&seen).is_none());
        // and one that nobody may read any more, or that is gone
        fs::remove_file(&p).unwrap();
        assert!(s.whole(&seen).is_none());
        cancel.store(true, Relaxed);
        assert!(s.whole(&s.edges(t.find(&d.0.join("b")).unwrap(), big.len() as u64, false).unwrap_or(seen)).is_none());
    }

    /// Holes that Windows keeps no bytes for are zeros like any others.
    #[test]
    fn a_file_with_holes_is_the_same_as_one_with_zeros() {
        use std::os::windows::{fs::FileExt, io::AsRawHandle};
        let d = Temp::new("holes");
        let (p, size) = (PART as usize, 6 * PART as usize + 9);
        let (head, tail) = (noise(70_000), noise(80_000));
        let mut whole = vec![0; size];
        whole[..head.len()].copy_from_slice(&head);
        whole[size - tail.len()..].copy_from_slice(&tail);
        d.file("full", &whole);
        whole[3 * p + 11] = 1;
        d.file("one byte in the middle", &whole);
        let f = fs::File::create(d.0.join("holes")).unwrap();
        const FSCTL_SET_SPARSE: u32 = 0x900C4;
        let ok = unsafe { windows_sys::Win32::System::IO::DeviceIoControl(f.as_raw_handle(), FSCTL_SET_SPARSE, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut 0, std::ptr::null_mut()) };
        assert!(ok != 0);
        f.set_len(size as u64).unwrap();
        f.seek_write(&head, 0).unwrap();
        f.seek_write(&tail, (size - tail.len()) as u64).unwrap();
        drop(f);
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped), (vec![vec!["full".to_string(), "holes".into()]], 0));
    }

    #[test]
    fn copies_at_the_end_of_a_long_path_are_found() {
        let d = Temp::new("long");
        let mut far = PathBuf::from(format!(r"\\?\{}", d.0.display()));
        (0..6).for_each(|i| far.push(format!("{i}{}", "a long name ".repeat(6).trim_end())));
        fs::create_dir_all(&far).unwrap();
        assert!(far.as_os_str().len() > 400);
        let big = noise(2 * PART as usize);
        fs::write(far.join("one.bin"), &big).unwrap();
        d.file("two.bin", &big);
        let t = d.scan();
        assert_eq!(names(&t, &search(&t, 0, 1, |_| false)), [["one.bin", "two.bin"]]);
        fs::remove_dir_all(far.ancestors().nth(5).unwrap()).unwrap();
    }

    /// Somebody else has it open and lets nobody read it.
    #[test]
    fn what_may_not_be_read_is_counted_and_no_copy() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Temp::new("shut");
        let paths: Vec<_> = ["a", "b", "c"].iter().map(|n| d.file(n, b"the same in all three")).collect();
        let t = d.scan();
        let _held = fs::File::options().read(true).write(true).share_mode(0).open(&paths[1]).unwrap();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped), (vec![vec!["a".to_string(), "c".into()]], 1));
    }

    #[test]
    fn two_names_of_one_file_are_no_copies() {
        let d = Temp::new("names");
        let body = noise(200_000);
        let one = d.file("x/one.bin", &body);
        fs::hard_link(&one, d.0.join("x/one too.bin")).unwrap();
        fs::create_dir(d.0.join("y")).unwrap();
        fs::hard_link(&one, d.0.join("y/one more.bin")).unwrap();
        assert!(search(&d.scan(), 0, 1, |_| false).groups.is_empty());
        // a real copy beside them: two files. The one with several names frees nothing, so the other is what can go
        d.file("y/two.bin", &body);
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((f.groups.len(), f.groups[0].files.len(), f.groups[0].wasted()), (1, 2, 200_000));
        assert_eq!(f.groups[0].files.iter().map(|c| c.names).max(), Some(3));
        // the folder `y` alone: the file counts in `x`, and its name in here still stands for it
        let y = search(&t, t.find(&d.0.join("y")).unwrap(), 1, |_| false);
        assert_eq!(names(&t, &y), [["one more.bin", "two.bin"]]);
    }

    #[test]
    fn a_file_in_the_cloud_is_not_opened() {
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let d = Temp::new("cloud");
        let away = d.file("away.bin", b"the same in both");
        d.file("here.bin", b"the same in both");
        assert!(unsafe { SetFileAttributesW(sys::long(&away).as_ptr(), FILE_ATTRIBUTE_OFFLINE) } != 0);
        let t = d.scan();
        assert!(t.is_cloud(t.find(&away).unwrap()));
        let f = search(&t, 0, 1, |_| false);
        assert!(f.groups.is_empty() && f.skipped == 1, "{f:?}");
    }

    #[test]
    fn what_changed_since_the_scan_is_left_out() {
        let d = Temp::new("changed");
        let p: Vec<_> = ["a", "b", "c", "d"].iter().map(|n| d.file(n, b"twelve bytes")).collect();
        let t = d.scan();
        // one is gone, one has another size, and one is another file of the same name and content
        fs::remove_file(&p[2]).unwrap();
        fs::write(&p[3], b"more than twelve").unwrap();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped), (vec![vec!["a".to_string(), "b".into()]], 2));
        let (size, c) = (f.groups[0].size, &f.groups[0].files[0]);
        assert!(is_unchanged(&t, size, c));
        fs::write(&p[0], b"twelve bytez").unwrap();
        // (a time that is the same by chance does not count here: the file is made anew)
        fs::rename(&p[0], d.0.join("aside")).unwrap();
        fs::write(&p[0], b"twelve bytes").unwrap();
        assert!(!is_unchanged(&t, size, c));
        fs::remove_file(&p[0]).unwrap();
        assert!(!is_unchanged(&t, size, c));
    }

    #[test]
    fn what_lies_in_the_bin_is_no_copy() {
        let d = Temp::new("bin");
        for n in ["$RECYCLE.BIN/S-1-5/$R1.txt", "alone.txt"] {
            d.file(n, b"the only one that is not thrown away");
        }
        assert!(search(&d.scan(), 0, 1, |_| false).groups.is_empty());
        d.file("another.txt", b"the only one that is not thrown away");
        let t = d.scan();
        assert_eq!(names(&t, &search(&t, 0, 1, |_| false)), [["alone.txt", "another.txt"]]);
    }

    #[test]
    fn what_has_to_stay_is_the_copy_that_stays() {
        let d = Temp::new("kept");
        for (n, b) in [("windows/a", "one"), ("windows/b", "one"), ("windows/c", "three"), ("mine/c1", "three"), ("mine/c2", "three")] {
            d.file(n, b.as_bytes());
        }
        let t = d.scan();
        let f = search(&t, 0, 1, |p| p.parent().is_some_and(|p| p.ends_with("windows")));
        // (two files that both have to stay are nothing to show)
        assert_eq!(names(&t, &f), [["c1", "c2", "c"]]);
        assert_eq!((f.groups[0].wasted(), f.groups[0].files.iter().filter(|c| c.kept).count()), (5, 1));
    }

    #[test]
    fn what_frees_the_most_comes_first_and_a_stop_ends_it() {
        let c = |names, kept| Copy { node: 1, id: FileId { volume: 1, file: 1 }, written: 0, made: 0, fetched: false, names, kept, part: false, in_run: false, frames: Arc::default() };
        let g = |size, files: &[Copy]| Group { size, files: files.to_vec() }.wasted();
        assert_eq!([g(10, &[c(1, false), c(1, false), c(1, false)]), g(10, &[c(2, false), c(1, false), c(1, false)]), g(10, &[c(2, false), c(2, false)]), g(10, &[c(1, true), c(1, false)])], [20, 20, 0, 0]);
        let d = Temp::new("stop");
        for i in 0..4 {
            d.file(&format!("small{i}"), b"0123456789");
            d.file(&format!("large{}", i % 2), &[7; 25]);
        }
        let t = d.scan();
        assert_eq!(search(&t, 0, 1, |_| false).groups.iter().map(|g| g.size).collect::<Vec<_>>(), [10, 25]);
        let f = find(&t, 0, 1, Whose::Own, |_| false, |_| false, |_| false, &AtomicBool::new(true), &Progress::default(), &Memory::default());
        assert!(f.cancelled && f.groups.is_empty() && f.skipped == 0);
        // in the background, to its end
        let r = Running::start(t, 0, 1, Whose::Parts, |_| false, |_| false, Arc::default());
        let from = std::time::Instant::now();
        let found = loop {
            match r.take() {
                Some(f) => break f,
                None => assert!(from.elapsed().as_secs() < 20, "it never ends"),
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(!found.cancelled && found.groups.len() == 2 && r.progress.step() == Step::Whole);
        assert_eq!(r.progress.left().len(), 6);
    }

    #[test]
    fn a_second_search_reads_only_what_the_first_did_not() {
        let d = Temp::new("memory");
        let big = noise(400_000);
        for n in ["a.bin", "b.bin", "c.bin"] {
            d.file(n, &big);
        }
        ["small a", "small b"].iter().for_each(|n| _ = d.file(n, b"the same text"));
        let (t, m) = (d.scan(), Memory::default());
        let go = |min| find(&t, 0, min, Whose::Own, |_| false, |_| false, |_| false, &AtomicBool::new(false), &Progress::default(), &m);
        assert_eq!(go(100_000).groups.len(), 1);
        // written to with its size and its time kept, which only a second look at the contents would show: they were not read again
        let c = d.0.join("c.bin");
        let when = fs::metadata(&c).unwrap().modified().unwrap();
        fs::write(&c, vec![1; big.len()]).unwrap();
        let set = |t| fs::File::options().write(true).open(&c).unwrap().set_modified(t).unwrap();
        set(when);
        assert_eq!(go(1).groups.iter().map(|g| (g.size, g.files.len())).collect::<Vec<_>>(), [(400_000, 3), (13, 2)]);
        // with another time it is
        set(when + std::time::Duration::from_secs(9));
        assert_eq!(go(1).groups.iter().map(|g| (g.size, g.files.len())).collect::<Vec<_>>(), [(400_000, 2), (13, 2)]);
    }

    #[test]
    fn the_parts_of_programs_are_counted_and_read_only_when_asked_for() {
        let d = Temp::new("parts");
        for n in ["Paint/core.dll", "Film/core.dll", "Web/core.dll", "Photos/church.jpg", "Photos copy/church.jpg", "Chat/church.dll"] {
            d.file(n, if n.contains("core") { b"a library".as_slice() } else { b"a picture of a church" });
        }
        let t = d.scan();
        let go = |whose| {
            let p = Progress::default();
            let f = find(&t, 0, 1, whose, |p| p.extension().is_some_and(|e| e == "dll"), |_| false, |_| false, &AtomicBool::new(false), &p, &Memory::default());
            (f, p.left().len())
        };
        // the picture that a program keeps is neither a copy of the user's nor of another program's
        let (own, left) = go(Whose::Own);
        assert_eq!((names(&t, &own), own.parts, left), (vec![vec!["church.jpg".to_string(); 2]], (3, 27), 2));
        assert!(own.groups[0].files.iter().all(|c| !c.part));
        let (parts, left) = go(Whose::Parts);
        assert_eq!((names(&t, &parts), left), (vec![vec!["core.dll".to_string(); 3]], 3));
        assert!(parts.groups[0].files.iter().all(|c| c.part));
    }
}
