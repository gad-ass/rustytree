//! The lists of "Clean up" by where things lie: the words of the field over a list, and the folders in which no button marks anything.
//! Those are kept in `folders.json` beside the settings, in a file of their own: another window that saves what it knows of the settings
//! must not take a folder off this list.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rustytree_scan::{NodeId, Tree};
use serde::{Deserialize, Serialize};

/// What a list is made of: by its first entry a version or a copy, and all entries of it.
pub type Things = Vec<(NodeId, Vec<NodeId>)>;

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Folders {
    /// Nothing below these is marked but by hand, file by file.
    pub never: Vec<PathBuf>,
    /// Those the user named as synced with a cloud, beside the ones that are known ([`crate::cloud`]).
    pub synced: Vec<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Never,
    Synced,
}

/// As Windows compares them.
pub fn is_same(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

impl Folders {
    fn of(&mut self, which: Which) -> &mut Vec<PathBuf> {
        if which == Which::Never { &mut self.never } else { &mut self.synced }
    }

    fn file() -> Option<PathBuf> {
        Some(crate::settings::file()?.with_file_name("folders.json"))
    }

    fn read(f: &Path) -> Option<Folders> {
        serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()
    }

    /// Not on the interface thread.
    pub fn load() -> Folders {
        Folders::file().and_then(|f| Folders::read(&f)).unwrap_or_default()
    }

    /// Puts a folder on the list or takes it off, whatever another window did to the list meanwhile, and says what is on it now.
    pub fn change(which: Which, folder: &Path, on: bool) -> std::io::Result<Folders> {
        let f = Folders::file().ok_or(std::io::ErrorKind::NotFound)?;
        let Some(_turn) = crate::win::Turn::take(30_000) else { return Err(std::io::ErrorKind::TimedOut.into()) };
        Folders::change_in(&f, which, folder, on)
    }

    fn change_in(f: &Path, which: Which, folder: &Path, on: bool) -> std::io::Result<Folders> {
        // (a list that cannot be read is not written over: it says where nothing is to be marked)
        let mut all = if f.exists() { Folders::read(f).ok_or(std::io::ErrorKind::InvalidData)? } else { Folders::default() };
        let list = all.of(which);
        list.retain(|n| !is_same(n, folder));
        if on {
            list.push(folder.to_path_buf());
        }
        crate::settings::write_whole(f, &serde_json::to_string_pretty(&all)?)?;
        Ok(all)
    }

    /// The folder of the list that this one is or lies in.
    pub fn over<'a>(&'a self, folder: &Path) -> Option<&'a PathBuf> {
        self.never.iter().find(|n| folder.ancestors().any(|a| is_same(a, n)))
    }
}

/// The things with something of them in one of `folders`. Not on the interface thread.
pub fn within(tree: &Tree, all: &Things, folders: &[PathBuf]) -> HashSet<NodeId> {
    if folders.is_empty() {
        return HashSet::new();
    }
    // (the scan can lie in such a folder as a whole)
    if folders.iter().any(|f| tree.root().ancestors().any(|a| is_same(a, f))) {
        return all.iter().map(|x| x.0).collect();
    }
    let at: HashSet<NodeId> = folders.iter().filter_map(|f| tree.find(f)).collect();
    let mut known: HashMap<NodeId, bool> = HashMap::new();
    let mut is_in = |n: NodeId| at.contains(&n) || tree.parent(n).is_some_and(|p| *known.entry(p).or_insert_with(|| std::iter::successors(Some(p), |&n| tree.parent(n)).any(|n| at.contains(&n))));
    all.iter().filter(|x| !at.is_empty() && x.1.iter().any(|&n| is_in(n))).map(|x| x.0).collect()
}

/// What is looked for in a list: all of the words, each anywhere in a name or in the folders around it.
pub struct Words(Vec<String>);

impl Words {
    /// `None` when there is nothing to look for.
    pub fn of(text: &str) -> Option<Words> {
        let all: Vec<String> = text.split_whitespace().map(|w| w.to_lowercase().replace('/', "\\")).collect();
        (!all.is_empty()).then_some(Words(all))
    }

    /// `place` is the path below the folder scanned, and `whole` all of it, in small letters. (What all of a list has in common finds
    /// nothing in it: the folders above only count for somebody who writes a path.)
    fn fit(&self, place: &str, whole: &str) -> bool {
        self.0.iter().all(|w| place.contains(w.as_str()) || w.contains([':', '\\']) && whole.contains(w.as_str()))
    }

    /// Not on the interface thread.
    pub fn find(&self, tree: &Tree, all: &Things) -> HashSet<NodeId> {
        let mut around: HashMap<NodeId, String> = HashMap::new();
        let root = tree.root().to_string_lossy().to_lowercase();
        let root = root.trim_end_matches('\\');
        let mut fits = |n: NodeId| {
            let Some(up) = tree.parent(n) else { return false };
            let place = around.entry(up).or_insert_with(|| match tree.path(up).strip_prefix(tree.root()) {
                Ok(p) if !p.as_os_str().is_empty() => format!("{}\\", p.to_string_lossy().to_lowercase()),
                _ => String::new(),
            });
            let place = format!("{place}{}", tree.name(n).to_lowercase());
            self.fit(&place, &format!("{root}\\{place}"))
        };
        all.iter().filter(|x| x.1.iter().any(|&n| fits(n))).map(|x| x.0).collect()
    }
}

/// What the field over a list comes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Sought {
    /// So many groups are listed, of so many.
    pub groups: (usize, usize),
    /// So many marked ones are in groups that are not listed.
    pub hidden: u64,
    /// The buttons have something to mark, and to unmark.
    pub marks: bool,
    pub unmarks: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_words_have_to_fit_and_the_folder_of_the_scan_is_none_of_them() {
        let fits = |words: &str, place: &str| Words::of(words).is_some_and(|w| w.fit(place, &format!("d:\\demo\\{place}")));
        assert!(fits("film", "shots\\film_v02.mov") && fits("SHOTS v02", "shots\\film_v02.mov") && fits("v02   shots", "shots\\film_v02.mov"));
        assert!(!fits("film v03", "shots\\film_v02.mov"));
        assert!(!fits("demo", "shots\\film_v02.mov"), "that is around all of the list");
        assert!(fits("d:\\demo\\shots", "shots\\film_v02.mov") && fits("Shots/film", "shots\\film_v02.mov"));
        assert!(fits("żółw", "zdjęcia\\żółw (1).jpg") && fits("ŻÓŁW", "zdjęcia\\żółw (1).jpg"));
        assert!(Words::of("").is_none() && Words::of("  \t").is_none());
    }

    #[test]
    fn a_folder_goes_on_the_list_once_and_off_it_again() {
        let dir = std::env::temp_dir().join(format!("rustytree-folders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("folders.json");
        let paths = |v: &Folders| v.never.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
        Folders::change_in(&f, Which::Never, Path::new(r"D:\Work"), true).unwrap();
        // (another window knows nothing of the first one, and must not lose it)
        Folders::change_in(&f, Which::Never, Path::new(r"D:\Zdjęcia"), true).unwrap();
        assert_eq!(paths(&Folders::change_in(&f, Which::Never, Path::new(r"d:\WORK"), true).unwrap()), [r"D:\Zdjęcia", r"d:\WORK"]);
        assert_eq!(paths(&Folders::change_in(&f, Which::Never, Path::new(r"D:\ZDJĘCIA"), false).unwrap()), [r"d:\WORK"]);
        assert_eq!(paths(&Folders::read(&f).unwrap()), [r"d:\WORK"]);
        // (the other list has nothing to do with it)
        let both = Folders::change_in(&f, Which::Synced, Path::new(r"D:\Mirror"), true).unwrap();
        assert_eq!((both.never.len(), both.synced.len()), (1, 1));
        std::fs::write(&f, "not a list").unwrap();
        assert!(Folders::change_in(&f, Which::Never, Path::new(r"D:\Other"), true).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "not a list");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_covers_what_lies_in_it_and_not_its_neighbour() {
        let f = Folders { never: vec![PathBuf::from(r"D:\Work")], ..Default::default() };
        assert!(f.over(Path::new(r"d:\work")).is_some() && f.over(Path::new(r"D:\Work\2026\a")).is_some());
        assert!(f.over(Path::new(r"D:\Workshop")).is_none() && f.over(Path::new(r"D:\")).is_none());
    }
}
