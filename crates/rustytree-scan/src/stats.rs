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

/// How much of what is below `folder` is of each age.
pub fn ages(tree: &Tree, totals: &Totals, folder: NodeId, metric: Metric, now: u32) -> [u64; 6] {
    tree.below(folder)
        .filter(|&id| !tree.is_dir(id) && !tree.is_link(id) && !tree.is_extra_name(id) && totals.shows(tree, id))
        .fold(|| [0u64; 6], |mut a, id| {
            let t = tree.total(id, totals);
            a[age(t.mtime, now)] += metric.of(&t);
            a
        })
        .reduce(|| [0; 6], |a, b| std::array::from_fn(|i| a[i] + b[i]))
}

/// The newest change of a file in each folder below `folder`, as far as it is a likely time. (The folders' own dates have no say: a copied
/// project has new folders with old files in them. Nor has a file from the year 2098.)
pub fn newest(tree: &Tree, totals: &Totals, folder: NodeId, now: u32) -> HashMap<NodeId, u32> {
    let add = |m: &mut HashMap<NodeId, u32>, id: NodeId, t: u32| {
        let at = m.entry(id).or_default();
        let more = t > *at;
        *at = t.max(*at);
        more
    };
    let own = tree.below(folder)
        .filter(|&id| !tree.is_dir(id) && !tree.is_link(id) && totals.shows(tree, id))
        .fold(HashMap::new, |mut m, id| {
            let t = tree.total(id, totals).mtime;
            if is_likely(t, now) && let Some(p) = tree.parent(id) {
                add(&mut m, p, t);
            }
            m
        })
        .reduce(HashMap::new, |a, b| {
            let (mut a, b) = if a.len() < b.len() { (b, a) } else { (a, b) };
            b.into_iter().for_each(|(id, t)| _ = add(&mut a, id, t));
            a
        });
    let mut all = own.clone();
    for (id, t) in own {
        // (up to the first folder that has something newer)
        let mut at = id;
        while at != folder && let Some(p) = tree.parent(at) && add(&mut all, p, t) {
            at = p;
        }
    }
    all
}

/// The outermost folders below `folder` in which nothing changed for more than `days`, with their newest change.
pub fn asleep(tree: &Tree, newest: &HashMap<NodeId, u32>, folder: NodeId, days: u32, now: u32) -> HashMap<NodeId, u32> {
    let (mut out, mut open) = (HashMap::new(), vec![folder]);
    while let Some(f) = open.pop() {
        for id in tree.children(f).filter(|&id| tree.is_dir(id) && !tree.is_link(id) && !tree.is_gone(id)) {
            match newest.get(&id) {
                None => {}
                Some(&t) if now.saturating_sub(t) / 86_400 > days => _ = out.insert(id, t),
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
        // none, 1980, and one still to come; an hour ahead is only another clock
        assert_eq!([0, 315_532_800, now + 9 * 365 * day, now + 3600].map(|t| age(t, now)), [5, 5, 5, 0]);
    }
}
