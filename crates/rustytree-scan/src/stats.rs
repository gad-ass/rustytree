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
