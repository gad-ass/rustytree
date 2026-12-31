//! What was collected for the Recycle Bin: it stays where it is until one question about all of it is answered with yes.

use std::collections::HashSet;
use std::path::PathBuf;

use rustytree_scan::{FileId, NodeId, Tree};

/// One thing that was put in: a file, a folder, or numbered files that are shown as one.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// The entries it stands for, with the size each had when it was put in.
    pub files: Vec<(NodeId, u64)>,
}

impl Item {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.1).sum()
    }
}

#[derive(Default)]
pub struct Basket {
    pub items: Vec<Item>,
}

/// The same without the numbers of one scan, to be found again in the next.
pub struct Noted(Vec<(String, Vec<(PathBuf, Option<FileId>, u64)>)>);

fn upwards(t: &Tree, n: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    std::iter::successors(Some(n), |&n| t.parent(n))
}

impl Basket {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn size(&self) -> u64 {
        self.items.iter().map(Item::size).sum()
    }

    pub fn entries(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.items.iter().flat_map(|i| &i.files).map(|f| f.0)
    }

    /// Puts it in. Nothing counts twice: what lies in a folder that is in already adds nothing, and a folder takes the place of what
    /// was in from inside it. False: all of it was in.
    pub fn add(&mut self, t: &Tree, mut item: Item) -> bool {
        let is_in: HashSet<NodeId> = self.entries().collect();
        item.files.retain(|f| !upwards(t, f.0).any(|n| is_in.contains(&n)));
        if item.files.is_empty() {
            return false;
        }
        let new: HashSet<NodeId> = item.files.iter().map(|f| f.0).collect();
        self.keep(|n| !upwards(t, n).any(|n| new.contains(&n)));
        self.items.push(item);
        true
    }

    pub fn keep(&mut self, stays: impl Fn(NodeId) -> bool) {
        self.items.iter_mut().for_each(|i| i.files.retain(|f| stays(f.0)));
        self.items.retain(|i| !i.files.is_empty());
    }

    /// What went to the bin meanwhile, by itself or with a folder around it, is not in here any more.
    pub fn drop_gone(&mut self, t: &Tree) {
        self.keep(|n| !upwards(t, n).any(|n| t.is_gone(n)));
    }

    /// The same things in another scan; what is not there any more leaves.
    pub fn move_to(&mut self, mut same: impl FnMut(NodeId) -> Option<NodeId>) {
        for i in &mut self.items {
            i.files = i.files.iter().filter_map(|&(n, size)| Some((same(n)?, size))).collect();
        }
        self.items.retain(|i| !i.files.is_empty());
    }

    pub fn write_down(&self, t: &Tree) -> Noted {
        Noted(self.items.iter().map(|i| (i.name.clone(), i.files.iter().map(|&(n, size)| (t.path(n), t.file_id(n), size)).collect())).collect())
    }
}

impl Noted {
    /// Only the very same things: not others that have their names now.
    pub fn find(&self, t: &Tree) -> Basket {
        let mut b = Basket::default();
        for (name, files) in &self.0 {
            let files: Vec<_> = files.iter().filter_map(|(p, id, size)| Some((t.find(p).filter(|&n| t.file_id(n) == *id && !t.is_gone(n))?, *size))).collect();
            if !files.is_empty() {
                b.add(t, Item { name: name.clone(), files });
            }
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::fs;
    use std::path::Path;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scan(p: &Path) -> std::sync::Arc<Tree> {
        Scan::start(p, Options::default()).wait().unwrap().0
    }

    #[test]
    fn nothing_counts_twice_and_a_new_scan_keeps_it() {
        let d = Temp(std::env::temp_dir().join(format!("rustytree-basket-{}", std::process::id())));
        fs::create_dir_all(d.0.join(r"a\in")).unwrap();
        for (f, n) in [(r"a\in\1", 10), (r"a\2", 20), ("3", 30), ("4", 40)] {
            fs::write(d.0.join(f), vec![1; n]).unwrap();
        }
        let t = scan(&d.0);
        let of = |t: &Tree, p: &str, size| (t.find(&d.0.join(p)).unwrap(), size);
        let item = |t: &Tree, files: &[(&str, u64)]| Item { name: files[0].0.into(), files: files.iter().map(|f| of(t, f.0, f.1)).collect() };
        let mut b = Basket::default();
        assert!(b.add(&t, item(&t, &[(r"a\in\1", 10)])));
        assert!(!b.add(&t, item(&t, &[(r"a\in\1", 10)])), "the same once more");
        assert!(b.add(&t, item(&t, &[("3", 30)])));
        // the folder takes the place of what is in it, and what is in it adds nothing after that
        assert!(b.add(&t, item(&t, &[("a", 30)])));
        assert_eq!((b.items.len(), b.size()), (2, 60));
        assert!(!b.add(&t, item(&t, &[(r"a\in", 10)])));
        // of several files only those that are not in yet
        assert!(b.add(&t, item(&t, &[("3", 30), ("4", 40)])));
        assert_eq!((b.items.len(), b.size()), (3, 100));
        // one went, another has the name of what was there: only the same things are found again
        let noted = b.write_down(&t);
        fs::remove_file(d.0.join("4")).unwrap();
        fs::write(d.0.join("5"), "x").unwrap();
        fs::remove_file(d.0.join("3")).unwrap();
        fs::rename(d.0.join("5"), d.0.join("3")).unwrap();
        let new = scan(&d.0);
        let found = noted.find(&new);
        assert_eq!(found.items, [item(&new, &[("a", 30)])]);
        // what is in a folder that went is gone with it
        let mut inside = Basket::default();
        inside.add(&t, item(&t, &[(r"a\in\1", 10)]));
        t.forget(of(&t, "a", 0).0);
        inside.drop_gone(&t);
        b.drop_gone(&t);
        assert!(inside.is_empty());
        assert_eq!(b.size(), 70);
    }
}
