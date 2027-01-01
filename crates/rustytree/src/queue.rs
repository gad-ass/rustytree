//! What was said yes to and is on its way to the Recycle Bin, or waits for it. One list goes at a time, each looked at anew before it
//! begins and before every single file. It holds the scan it was chosen in: the window can show another one meanwhile.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use rustytree_scan::dupes::Group;
use rustytree_scan::{NodeId, Totals, Tree};

use crate::ask::Said;
use crate::basket;
use crate::copies::{self, Moved, Moving, Stays};
use crate::model::Tab;
use crate::putback::{Of, Writing};
use crate::recycle::{self, Checked, No};

/// What goes, with what has to be there still when it does.
pub enum What {
    /// Something chosen or collected.
    Each(Vec<(NodeId, Checked)>),
    /// Older versions: for each of them, those beside it that stay.
    Older(Vec<(NodeId, Checked)>, Vec<Stays>),
    Copies(Vec<(Group, HashSet<NodeId>)>),
}

/// One entry of a list, by its number in the list's scan.
pub struct Item {
    pub node: NodeId,
    pub path: PathBuf,
    /// About what it takes in the bin.
    room: u64,
}

pub struct Job {
    pub id: u64,
    /// The scan it was chosen in, what that is of, and the list or view it was chosen in.
    pub tree: Arc<Tree>,
    pub root: PathBuf,
    pub tab: Tab,
    pub what: What,
    pub items: Vec<Item>,
    /// What was collected and goes with it: what does not go is collected again.
    pub basket: Vec<basket::Item>,
    pub moving: Moving,
    taken: AtomicBool,
    ended: AtomicBool,
}

impl Job {
    pub fn new(id: u64, tree: Arc<Tree>, root: PathBuf, tab: Tab, what: What, basket: Vec<basket::Item>) -> Job {
        let (item, whole) = (|node: NodeId, room: u64| Item { node, path: tree.path(node), room }, |s: u64| s.saturating_add(4095) & !4095);
        let (items, size): (Vec<_>, u64) = match &what {
            What::Each(l) | What::Older(l, _) => (l.iter().map(|(n, c)| item(*n, c.room())).collect(), l.iter().map(|x| x.1.size).sum()),
            What::Copies(l) => {
                let all = Totals::default();
                let of = l.iter().flat_map(|(g, going)| g.files.iter().filter(|c| going.contains(&c.node)).flat_map(|c| c.nodes()));
                let items: Vec<_> = of.map(|n| item(n, whole(tree.total(n, &all).size))).collect();
                (items, l.iter().flat_map(|(g, going)| g.files.iter().filter(|c| going.contains(&c.node) && c.frees()).map(|_| g.size)).sum())
            }
        };
        // (of a single thing nobody knows how far it is: it has its name instead)
        let name = if let (What::Each(l), true) = (&what, basket.is_empty()) && l.len() == 1 { Some(tree.name(l[0].0).replace(char::is_control, " ")) } else { None };
        let mut moving = Moving::of(items.len() as u64).sized(size).named(name);
        let of = match &what { What::Each(_) => Of::Chosen, What::Older(..) => Of::Older, What::Copies(_) => Of::Copies };
        moving.lot = Writing::new(&root, of).map(Arc::new);
        Job { id, tree, root, tab, what, items, basket, moving, taken: AtomicBool::new(false), ended: AtomicBool::new(false) }
    }

    pub fn is_of(&self, tree: &Arc<Tree>) -> bool {
        Arc::ptr_eq(&self.tree, tree)
    }

    /// Moves it, unless somebody else does already. Not on the interface thread.
    pub fn run(&self) -> Option<Moved> {
        self.run_with(recycle::fits, |what, m| match what {
            What::Each(l) => copies::move_each(l, m),
            What::Older(l, stay) => copies::move_older(l, stay, m),
            What::Copies(l) => copies::move_marked(&self.tree, l, m),
        })
    }

    fn run_with(&self, fits: impl FnOnce(&[(&Path, u64)]) -> Result<(), No>, go: impl FnOnce(&What, &Moving) -> Moved) -> Option<Moved> {
        if self.taken.swap(true, SeqCst) {
            return None;
        }
        // (also when it breaks: whoever waits for it goes on)
        struct End<'a>(&'a AtomicBool);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.store(true, SeqCst);
            }
        }
        let _end = End(&self.ended);
        self.moving.begin();
        if self.moving.is_stopped() {
            return Some(Moved::default());
        }
        // (it may have waited long: a bin with room for a part of it only takes nothing of it)
        if self.items.len() > 1 {
            let list: Vec<_> = self.items.iter().map(|i| (i.path.as_path(), i.room)).collect();
            if let Err(no) = fits(&list) {
                return Some(Moved { left: self.items.iter().map(|i| (i.node, no.clone())).collect(), ..Default::default() });
            }
        }
        Some(go(&self.what, &self.moving))
    }

    /// Returns when it has ended.
    pub fn wait(&self) {
        while !self.ended.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What of it still needs its room in the bin.
    pub fn rooms(&self) -> Vec<(PathBuf, u64)> {
        self.items.iter().filter(|i| !self.tree.is_gone(i.node)).map(|i| (i.path.clone(), i.room)).collect()
    }

    /// The same entries in another scan: those with the same path and the same id, by their numbers there. A number of one scan is never
    /// used in another one without this. Not on the interface thread.
    pub fn find_in(&self, tree: &Tree) -> HashMap<NodeId, NodeId> {
        let mut folders: HashMap<&Path, HashMap<String, NodeId>> = HashMap::new();
        self.items.iter().filter_map(|i| {
            let (up, name) = (i.path.parent()?, i.path.file_name()?.to_string_lossy().to_lowercase());
            let names = folders.entry(up).or_insert_with(|| tree.find(up).map(|f| tree.children(f).map(|c| (tree.name(c).to_lowercase(), c)).collect()).unwrap_or_default());
            let n = *names.get(&name)?;
            let id = tree.file_id(n)?;
            (self.tree.file_id(i.node) == Some(id) && self.tree.is_dir(i.node) == tree.is_dir(n)).then_some((i.node, n))
        }).collect()
    }
}

/// The entries of a scan that are on their way to the bin or wait for it. They are neither marked nor sent once more, and nothing with one
/// of them in it goes; everything else is free.
#[derive(Default)]
pub struct Lock {
    tree: Option<Arc<Tree>>,
    nodes: HashSet<NodeId>,
    around: HashSet<NodeId>,
}

impl Lock {
    pub fn of(tree: Arc<Tree>, nodes: HashSet<NodeId>) -> Lock {
        let mut around = HashSet::new();
        for &n in &nodes {
            let mut at = tree.parent(n);
            while let Some(p) = at.filter(|&p| around.insert(p)) {
                at = tree.parent(p);
            }
        }
        Lock { tree: Some(tree), nodes, around }
    }

    /// Of files alone, without a scan.
    #[cfg(test)]
    pub fn for_tests(nodes: &[NodeId]) -> std::rc::Rc<Lock> {
        let nodes: HashSet<_> = nodes.iter().copied().collect();
        std::rc::Rc::new(Lock { tree: None, around: nodes.clone(), nodes })
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// It goes, by itself or with a folder around it.
    pub fn goes(&self, n: NodeId) -> bool {
        !self.nodes.is_empty() && self.tree.as_ref().is_some_and(|t| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| self.nodes.contains(&n)))
    }

    /// The same, or something in it goes.
    pub fn has(&self, n: NodeId) -> bool {
        self.around.contains(&n) || self.goes(n)
    }
}

/// What came of a list, said until somebody has seen it.
pub struct Done {
    pub id: u64,
    pub root: PathBuf,
    pub tab: Tab,
    pub gone: u64,
    pub freed: u64,
    pub left: u64,
    /// Which did not go and why.
    pub said: Option<Said>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::fs;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(tag: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("rustytree-queue-{tag}-{}", std::process::id()));
        fs::create_dir_all(d.join("a").join("deep")).unwrap();
        fs::create_dir_all(d.join("b")).unwrap();
        for (p, n) in [("a/1.txt", 1), ("a/2.txt", 2), ("a/deep/3.txt", 3), ("b/4.txt", 4)] {
            fs::write(d.join(p), vec![0; n * 5000]).unwrap();
        }
        Temp(d)
    }

    fn scan(d: &Path) -> Arc<Tree> {
        Scan::start(d, Options::default()).wait().unwrap().0
    }

    /// (made by hand: nothing of these tests asks for the bin, and nothing goes there)
    fn job(id: u64, t: &Arc<Tree>, names: &[&str]) -> Job {
        let of = |p: &&str| {
            let n = t.find(&t.root().join(p.replace('/', "\\"))).unwrap();
            (n, Checked::for_tests(t.path(n), t.file_id(n).unwrap(), t.total(n, &Totals::default()).size))
        };
        Job::new(id, t.clone(), t.root().to_path_buf(), Tab::Map, What::Each(names.iter().map(of).collect()), Vec::new())
    }

    #[test]
    fn a_number_of_one_scan_is_never_used_in_another() {
        let d = folder("numbers");
        let old = scan(&d.0);
        let j = job(1, &old, &["a/1.txt", "a/2.txt", "b/4.txt"]);
        // other entries come before them now, so every number is another one; one was exchanged under its name, one is gone
        for i in 0..40 {
            fs::create_dir_all(d.0.join(format!("0{i}"))).unwrap();
            fs::write(d.0.join("a").join(format!("0{i}.txt")), b"x").unwrap();
        }
        fs::rename(d.0.join("a/2.txt"), d.0.join("a/kept.txt")).unwrap();
        fs::write(d.0.join("a/2.txt"), vec![0; 10000]).unwrap();
        fs::remove_file(d.0.join("b/4.txt")).unwrap();
        let new = scan(&d.0);
        let there = j.find_in(&new);
        assert!(j.is_of(&old) && !j.is_of(&new));
        assert_eq!(there.len(), 1);
        let (&from, &to) = there.iter().next().unwrap();
        assert_eq!((old.path(from), new.path(to)), (d.0.join("a").join("1.txt"), d.0.join("a").join("1.txt")));
        // and in the scan of a folder in it, and of another folder
        let part = scan(&d.0.join("a"));
        let there = j.find_in(&part);
        assert_eq!(there.values().map(|&n| part.path(n)).collect::<Vec<_>>(), [d.0.join("a").join("1.txt")]);
        assert!(j.find_in(&scan(&d.0.join("b"))).is_empty());
    }

    #[test]
    fn only_what_goes_and_what_is_around_it_is_locked() {
        let d = folder("lock");
        let t = scan(&d.0);
        let n = |p: &str| t.find(&d.0.join(p)).unwrap();
        let l = Lock::of(t.clone(), HashSet::from([n("a\\deep")]));
        assert!(l.has(n("a\\deep")) && l.has(n("a\\deep\\3.txt")) && l.has(n("a")) && l.has(0));
        assert!(!l.has(n("a\\1.txt")) && !l.has(n("b")) && !l.has(n("b\\4.txt")));
        assert!(l.goes(n("a\\deep\\3.txt")) && !l.goes(n("a")));
        let none = Lock::default();
        assert!(none.is_empty() && !none.has(0) && !none.goes(n("a")));
    }

    #[test]
    fn a_list_goes_once_and_only_when_the_bin_takes_all_of_it() {
        let d = folder("once");
        let t = scan(&d.0);
        let all = |what: &What, m: &Moving| {
            let What::Each(l) = what else { unreachable!() };
            assert_eq!(m.done(), 0);
            Moved { gone: l.iter().map(|x| x.0).collect(), ..Default::default() }
        };
        let j = job(1, &t, &["a/1.txt", "a/2.txt"]);
        assert_eq!(j.moving.name, None);
        let r = j.run_with(|l| { assert_eq!(l.len(), 2); Ok(()) }, all).unwrap();
        assert_eq!(r.gone.len(), 2);
        j.wait();
        assert!(j.run_with(|_| Ok(()), all).is_none(), "a second time");
        // no room any more: nothing of it is touched, and each says why
        let j = job(2, &t, &["a/1.txt", "a/2.txt"]);
        let r = j.run_with(|_| Err(No::Together { size: 2, room: 1 }), |_, _| unreachable!()).unwrap();
        assert_eq!((r.gone.len(), r.left.len()), (0, 2));
        j.wait();
        // taken out before it began
        let j = job(3, &t, &["a/1.txt", "a/2.txt"]);
        j.moving.stop();
        let r = j.run_with(|_| unreachable!(), |_, _| unreachable!()).unwrap();
        assert!(r.gone.is_empty() && r.left.is_empty());
        // a single thing has its name
        assert_eq!(job(4, &t, &["b/4.txt"]).moving.name.as_deref(), Some("4.txt"));
    }

    #[test]
    fn what_waits_needs_its_room_until_it_is_gone() {
        let d = folder("room");
        let t = scan(&d.0);
        let j = job(1, &t, &["a/1.txt", "b/4.txt"]);
        assert_eq!(j.rooms().iter().map(|r| r.1).collect::<Vec<_>>(), [5000, 20000]);
        t.forget(j.items[0].node);
        assert_eq!(j.rooms(), [(d.0.join("b").join("4.txt"), 20000)]);
    }
}
