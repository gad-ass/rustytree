//! The largest files, and what kinds of files there are.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use rayon::prelude::*;

use crate::kind::{Kind, extension};
use crate::tree::{Metric, NodeId, Totals, Tree};

/// The `n` largest files below `folder`, largest first; numbered files shown as one count as one.
pub fn largest(tree: &Tree, totals: &Totals, folder: NodeId, n: usize, metric: Metric) -> Vec<(NodeId, u64)> {
    let add = |mut h: BinaryHeap<_>, (w, id)| {
        if h.len() < n {
            h.push(Reverse((w, Reverse(id))));
        } else if h.peek().is_some_and(|Reverse(low)| *low < (w, Reverse(id))) {
            h.pop();
            h.push(Reverse((w, Reverse(id))));
        }
        h
    };
    let files = tree.below(folder).filter(|&id| !tree.is_dir(id)).map(|id| (totals.weight(tree, id, metric), id)).filter(|f| f.0 > 0);
    let best = files.fold(BinaryHeap::new, add).reduce(BinaryHeap::new, |a, b| b.into_iter().fold(a, |h, Reverse((w, Reverse(id)))| add(h, (w, id))));
    best.into_sorted_vec().into_iter().map(|Reverse((w, Reverse(id)))| (id, w)).collect()
}

/// What most of a folder's bytes are, judged by the files that lie nearest: exact would mean reading all of a drive for every tile.
pub fn main_kind(tree: &Tree, totals: &Totals, folder: NodeId) -> Kind {
    let (mut sums, mut left, mut open) = ([0u64; 7], 256, std::collections::VecDeque::from([folder]));
    while let Some(f) = open.pop_front() {
        for id in tree.children(f) {
            if tree.is_dir(id) {
                if open.len() < 64 {
                    open.push_back(id);
                }
            } else {
                sums[tree.kind(id) as usize] += tree.total(id, totals).size;
                left -= 1;
            }
            if left == 0 {
                break;
            }
        }
        if left == 0 {
            break;
        }
    }
    let best = (0..7).max_by_key(|&i| sums[i]).unwrap_or(0);
    Kind::from_u8(best as u8)
}

/// The same of many folders.
pub fn main_kinds(tree: &Tree, totals: &Totals, folders: &[NodeId]) -> HashMap<NodeId, Kind> {
    folders.par_iter().map(|&f| (f, main_kind(tree, totals, f))).collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sum {
    pub files: u64,
    pub size: u64,
    pub alloc: u64,
}

impl Sum {
    fn add(&mut self, o: Sum) {
        self.files += o.files;
        self.size += o.size;
        self.alloc += o.alloc;
    }
}

/// The files below `folder` by extension (small letters, no dot; empty for none), largest first.
pub fn extensions(tree: &Tree, totals: &Totals, folder: NodeId) -> Vec<(String, Kind, Sum)> {
    type Sums = HashMap<Vec<u8>, (Kind, Sum)>;
    let put = |m: &mut Sums, ext: &[u8], kind: Kind, s: Sum| match m.get_mut(ext) {
        Some(e) => e.1.add(s),
        None => _ = m.insert(ext.to_vec(), (kind, s)),
    };
    let all = tree
        .below(folder)
        .filter(|&id| !tree.is_dir(id) && !tree.is_link(id) && !tree.is_extra_name(id) && totals.shows(tree, id))
        .fold(Sums::new, |mut m, id| {
            let t = tree.total(id, totals);
            // (a name like `core.1f3a9c...` has no extension worth a row of its own)
            let mut low = [0u8; 12];
            let ext = extension(tree.name_bytes(id)).filter(|e| e.len() <= low.len()).unwrap_or(b"");
            low[..ext.len()].copy_from_slice(ext);
            let low = &mut low[..ext.len()];
            low.make_ascii_lowercase();
            put(&mut m, low, tree.kind(id), Sum { files: 1, size: t.size, alloc: t.alloc });
            m
        })
        .reduce(Sums::new, |mut a, b| {
            b.iter().for_each(|(e, (k, s))| put(&mut a, e, *k, *s));
            a
        });
    let mut all: Vec<_> = all.into_iter().map(|(e, (k, s))| (String::from_utf8_lossy(&e).into_owned(), k, s)).collect();
    all.sort_by(|a, b| b.2.size.cmp(&a.2.size).then_with(|| a.0.cmp(&b.0)));
    all
}

/// A time that a file can have: from 1990 on, and not still to come (but for a day, as clocks differ). Cards from cameras whose clock
/// never ran say 1980, and damaged archives anything.
pub fn is_likely(mtime: u32, now: u32) -> bool {
    (631_152_000..=now.saturating_add(86_400)).contains(&mtime)
}

/// Up to so many days a file is of each age: a month, half a year, a year, two years. After them come the older ones, and last those
/// whose time says nothing.
pub const AGES: [u32; 4] = [30, 182, 365, 730];

/// 0 to 4 by [`AGES`], and 5 for a time that says nothing.
pub fn age(mtime: u32, now: u32) -> usize {
    let days = now.saturating_sub(mtime) / 86_400;
    if is_likely(mtime, now) { AGES.iter().position(|&a| days <= a).unwrap_or(AGES.len()) } else { AGES.len() + 1 }
}

/// How old what is in a folder is, all levels down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FolderAge {
    /// The newest change of a file in it, as far as it is a likely time; 0 when there is none.
    pub newest: u32,
    /// How much of it is of each age, in parts of 255.
    parts: [u8; 6],
}

impl FolderAge {
    /// Half of what is in it is as old as this or older. (Not the age of its newest file: with that a large folder is always new.)
    pub fn main(&self) -> usize {
        let dated: u32 = self.parts[..5].iter().map(|&p| p as u32).sum();
        if dated <= self.parts[5] as u32 {
            return AGES.len() + 1;
        }
        let mut older = 0;
        (0..5).rev().find(|&i| { older += self.parts[i] as u32; older * 2 >= dated }).unwrap_or(0)
    }

    /// How much of it, 0 to 1, is of this age or older.
    pub fn part_from(&self, age: usize) -> f32 {
        self.parts[..5].iter().skip(age).map(|&p| p as f32).sum::<f32>() / 255.
    }

    /// The parts of all that has a likely time, new to old.
    pub fn parts(&self) -> [f32; 5] {
        std::array::from_fn(|i| self.parts[i] as f32 / 255.)
    }
}

/// How much of what is below `folder` is of each age, and the same for each folder there with a file in it.
/// (The folders' own dates have no say: a copied project has new folders with old files in them. Nor has a file from the year 2098.)
pub fn ages(tree: &Tree, totals: &Totals, folder: NodeId, metric: Metric, now: u32) -> ([u64; 6], HashMap<NodeId, FolderAge>) {
    // every folder behind the one it is in, with the place of that
    let mut folders = vec![(folder, 0)];
    let mut at = 0;
    while let Some(&(f, _)) = folders.get(at) {
        folders.extend(tree.children(f).filter(|&id| tree.is_dir(id) && !tree.is_link(id) && !tree.is_gone(id)).map(|id| (id, at)));
        at += 1;
    }
    let mut all: Vec<([u64; 6], u32)> = folders.par_iter().map(|&(f, _)| {
        let (mut sums, mut newest) = ([0; 6], 0);
        for id in tree.children(f).filter(|&id| !tree.is_dir(id) && !tree.is_link(id) && !tree.is_gone(id) && totals.shows(tree, id)) {
            let t = tree.total(id, totals);
            let age = age(t.mtime, now);
            // (a further name of a file adds nothing, and it is as new as the file)
            if !tree.is_extra_name(id) {
                sums[age] += metric.of(&t);
            }
            if age <= AGES.len() {
                newest = t.mtime.max(newest);
            }
        }
        (sums, newest)
    }).collect();
    for i in (1..all.len()).rev() {
        let (sums, newest) = all[i];
        let around = &mut all[folders[i].1];
        (0..6).for_each(|k| around.0[k] += sums[k]);
        around.1 = newest.max(around.1);
    }
    let of = |(sums, newest): ([u64; 6], u32)| {
        let whole = sums.iter().sum::<u64>().max(1) as f64;
        FolderAge { newest, parts: sums.map(|s| (s as f64 / whole * 255.).round() as u8) }
    };
    let whole = all[0].0;
    (whole, folders.into_iter().zip(all).filter(|(_, a)| *a != ([0; 6], 0)).map(|((f, _), a)| (f, of(a))).collect())
}

/// The outermost folders below `folder` in which nothing changed for more than `days`, with their newest change.
pub fn asleep(tree: &Tree, ages: &HashMap<NodeId, FolderAge>, folder: NodeId, days: u32, now: u32) -> HashMap<NodeId, u32> {
    let (mut out, mut open) = (HashMap::new(), vec![folder]);
    while let Some(f) = open.pop() {
        for id in tree.children(f).filter(|&id| tree.is_dir(id) && !tree.is_link(id) && !tree.is_gone(id)) {
            match ages.get(&id).map(|a| a.newest) {
                None | Some(0) => {}
                Some(t) if now.saturating_sub(t) / 86_400 > days => _ = out.insert(id, t),
                _ => open.push(id),
            }
        }
    }
    out
}

#[cfg(test)]
mod age_tests {
    use super::*;

    #[test]
    fn a_time_that_cannot_be_is_no_age() {
        let (now, day) = (1_798_675_200, 86_400);
        assert_eq!([0, 30, 31, 182, 183, 365, 366, 730, 731].map(|d| age(now - d * day, now)), [0, 0, 1, 1, 2, 2, 3, 3, 4]);
        let of = |parts| FolderAge { newest: now, parts };
        // half of it, and with as much on both sides the older half; what has no date only when that is most of it
        assert_eq!([[255, 0, 0, 0, 0, 0], [100, 55, 0, 0, 100, 0], [80, 0, 0, 0, 175, 0], [0, 100, 0, 100, 0, 55], [50, 0, 0, 0, 50, 155], [0; 6]].map(|p| of(p).main()), [0, 1, 4, 3, 5, 5]);
        assert_eq!(of([51, 0, 51, 0, 102, 51]).part_from(2), 0.6);
        // none, 1980, and one still to come; an hour ahead is only another clock
        assert_eq!([0, 315_532_800, now + 9 * 365 * day, now + 3600].map(|t| age(t, now)), [5, 5, 5, 0]);
    }
}
