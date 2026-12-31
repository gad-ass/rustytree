//! The scans that are remembered, in `%LOCALAPPDATA%\RustyTree\scans`: the last few of each folder, so that a later one can say what
//! grew. Only a scan that was read to its end is kept, and never by a window with administrator rights.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rustytree_scan::changes::Pairs;
use rustytree_scan::piles::Numbered;
use rustytree_scan::saved::{self, Head, Wrong};
use rustytree_scan::{Filter, Totals, Tree};

/// So many scans of one folder are kept.
const EACH: usize = 5;
/// And no more than this of all together.
const MOST: u64 = 500 << 20;
const ENDING: &str = "rustytree";
/// What a write that was cut off (the computer went out) left is taken away after a day.
const STALE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// A remembered scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub file: PathBuf,
    pub head: Head,
    pub bytes: u64,
}

pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty())?).join("RustyTree").join("scans"))
}

/// The same folder has the same number, in every version of the program: so it is reckoned here. (FNV-1a)
fn number(root: &Path, volume: u32) -> u64 {
    let name = root.to_string_lossy().to_lowercase();
    name.bytes().chain(volume.to_le_bytes()).fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3))
}

/// Which folder a file is about and from when, by its name; `None` for a file that is not one of these.
fn parts(file: &Path) -> Option<(u64, u64)> {
    let (id, when) = file.file_name()?.to_str()?.strip_suffix(ENDING)?.strip_suffix('.')?.split_once('-')?;
    let good = id.len() == 16 && when.bytes().all(|b| b.is_ascii_digit());
    good.then(|| Some((u64::from_str_radix(id, 16).ok()?, when.parse().ok()?)))?
}

/// (folder's number, when, file, its length), the newest first.
fn all(dir: &Path) -> Vec<(u64, u64, PathBuf, u64)> {
    let Ok(list) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<_> = list.flatten().filter_map(|e| {
        let (id, when) = parts(&e.path())?;
        let m = e.metadata().ok().filter(|m| m.is_file())?;
        Some((id, when, e.path(), m.len()))
    }).collect();
    v.sort_unstable_by_key(|x| (std::cmp::Reverse(x.1), x.0));
    v
}

/// How many scans are kept, and how much they take.
pub fn held(dir: &Path) -> (u64, u64) {
    all(dir).iter().fold((0, 0), |a, x| (a.0 + 1, a.1 + x.3))
}

/// The earlier scans of the folder `now` is about, on the same drive (a stick with the same letter is another one), the newest first.
pub fn earlier(dir: &Path, now: &Head) -> Vec<Kept> {
    let id = number(&now.root, now.volume);
    all(dir).into_iter().filter(|x| x.0 == id && x.1 < now.when).filter_map(|(_, when, file, bytes)| {
        let head = Head::read(&file).ok()?;
        // (two folders may have one number, and a file may have been given another name)
        let same = head.volume == now.volume && head.when == when && head.root.to_string_lossy().to_lowercase() == now.root.to_string_lossy().to_lowercase();
        same.then_some(Kept { file, head, bytes })
    }).collect()
}

/// Keeps a scan, and lets go of older ones that are too many.
pub fn keep(dir: &Path, tree: &Tree, when: u64) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let head = Head::of(tree, when);
    let id = number(&head.root, head.volume);
    saved::write(tree, when, &dir.join(format!("{id:016x}-{when}.{ENDING}")), &AtomicBool::new(false))?;
    for (_, _, file, _) in too_many(all(dir), id) {
        let _ = std::fs::remove_file(file);
    }
    for e in std::fs::read_dir(dir)?.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > STALE));
        if old && is_unfinished(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// What [`saved::write`] calls a file until it is whole.
fn is_unfinished(file: &Path) -> bool {
    let name = file.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".new")).and_then(|n| n.rsplit_once('.'));
    name.is_some_and(|(n, pid)| pid.bytes().all(|b| b.is_ascii_digit()) && parts(Path::new(n)).is_some())
}

/// Which ones go. Of the folder `id`: while there are more than [`EACH`], the one that lies closest behind the next older one. So the
/// scans of one afternoon do not push out the one from last month; the newest and the oldest stay. Of all folders: the oldest first, until
/// the rest is no more than [`MOST`], and never the newest of `id`.
fn too_many(mut list: Vec<(u64, u64, PathBuf, u64)>, id: u64) -> Vec<(u64, u64, PathBuf, u64)> {
    let mut go = Vec::new();
    loop {
        let own: Vec<usize> = (0..list.len()).filter(|&i| list[i].0 == id).collect();
        if own.len() <= EACH {
            break;
        }
        // (the newest first, so the next older one follows)
        let Some(w) = own.windows(2).skip(1).min_by_key(|w| list[w[0]].1 - list[w[1]].1) else { break };
        go.push(list.remove(w[0]));
    }
    let newest = list.iter().find(|x| x.0 == id).map(|x| x.2.clone());
    while list.iter().map(|x| x.3).sum::<u64>() > MOST {
        let Some(i) = list.iter().rposition(|x| Some(&x.2) != newest.as_ref()) else { break };
        go.push(list.remove(i));
    }
    go
}

/// Takes all remembered scans away, and nothing else that may lie there.
pub fn forget(dir: &Path) -> io::Result<()> {
    let Ok(list) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut r = Ok(());
    for e in list.flatten().filter(|e| parts(&e.path()).is_some() || is_unfinished(&e.path())) {
        if let Err(e) = std::fs::remove_file(e.path()) {
            r = Err(e);
        }
    }
    r
}

/// An earlier scan beside the one that is shown.
pub struct Compare {
    pub old: Arc<Tree>,
    pub head: Head,
    /// The scan it is held against: another one needs other pairs.
    of: Arc<Tree>,
    pub pairs: Pairs,
    numbered: Numbered,
}

impl Compare {
    pub fn read(kept: &Kept, now: &Arc<Tree>) -> Result<Compare, Wrong> {
        let (old, head) = saved::read(&kept.file)?;
        let mut numbered = Numbered::default();
        numbered.read(&old);
        Ok(Compare { pairs: Pairs::new(&old, now), old: Arc::new(old), head, of: now.clone(), numbered })
    }

    /// The same earlier scan beside a newer one.
    pub fn with(&self, now: &Arc<Tree>) -> Compare {
        let mut numbered = Numbered::default();
        numbered.read(&self.old);
        Compare { pairs: Pairs::new(&self.old, now), old: self.old.clone(), head: self.head.clone(), of: now.clone(), numbered }
    }

    pub fn is_of(&self, tree: &Arc<Tree>) -> bool {
        Arc::ptr_eq(&self.of, tree)
    }

    pub fn totals(&self, filter: Option<&Filter>, as_one: bool) -> Totals {
        let mut t = filter.map_or_else(|| self.old.totals(), |f| self.old.totals_of(f));
        if as_one {
            let p = self.numbered.piles(&self.old, &t);
            t.show_as_one(p);
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::fs;

    #[test]
    fn a_scan_is_kept_found_again_and_forgotten() {
        let d = std::env::temp_dir().join(format!("rustytree-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (a, b, dir) = (d.join("A"), d.join("B"), d.join("scans"));
        for x in [&a, &b] {
            fs::create_dir_all(x).unwrap();
            fs::write(x.join("f.bin"), vec![0; 100]).unwrap();
        }
        let scan = |p: &Path| Scan::start(p, Options::default()).wait().unwrap().0;
        let (ta, tb) = (scan(&a), scan(&b));
        assert_eq!((held(&dir), earlier(&dir, &Head::of(&ta, 9)).len()), ((0, 0), 0));
        for when in [1000, 2000] {
            keep(&dir, &ta, when).unwrap();
        }
        keep(&dir, &tb, 1500).unwrap();
        let whens = |t: &Tree, now| earlier(&dir, &Head::of(t, now)).iter().map(|k| k.head.when).collect::<Vec<_>>();
        assert_eq!((whens(&ta, 3000), whens(&ta, 2000), whens(&tb, 3000), held(&dir).0), (vec![2000, 1000], vec![1000], vec![1500], 3));
        // (written the other way, Windows means the same folder; with another drive under the letter it is not)
        let mut other = Head::of(&ta, 3000);
        other.root = a.to_string_lossy().to_uppercase().into();
        assert_eq!(earlier(&dir, &other).len(), 2);
        other.volume ^= 1;
        assert_eq!(earlier(&dir, &other).len(), 0);
        // compared with what is there now
        fs::write(a.join("f.bin"), vec![0; 250]).unwrap();
        let now = scan(&a);
        let c = Compare::read(&earlier(&dir, &Head::of(&now, 3000))[0], &now).unwrap();
        assert!(c.is_of(&now) && !c.is_of(&ta) && c.with(&ta).is_of(&ta));
        assert_eq!((c.head.when, c.pairs.was(1), c.totals(None, true).root().size), (2000, Some(1), 100));
        // what is not ours stays
        fs::write(dir.join("notes.rustytree"), "mine").unwrap();
        fs::write(dir.join("0123456789abcdef-12.rustytree.77.new"), "half").unwrap();
        forget(&dir).unwrap();
        assert_eq!((held(&dir).0, fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>()), (0, vec!["notes.rustytree".into()]));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn old_scans_make_room_and_a_busy_afternoon_does_not_push_out_last_month() {
        let day = 86_400;
        let list = |whens: &[u64], bytes: u64| -> Vec<(u64, u64, PathBuf, u64)> { whens.iter().map(|&w| (7, w, format!("{w}").into(), bytes)).collect() };
        // newest first: three within an hour, yesterday, a week and a month ago
        let now = 100 * day;
        let left = |l: &[u64], bytes| {
            let all = list(l, bytes);
            let go: Vec<u64> = too_many(all.clone(), 7).iter().map(|x| x.1).collect();
            l.iter().copied().filter(|w| !go.contains(w)).collect::<Vec<_>>()
        };
        assert_eq!(left(&[now, now - 600, now - 1200, now - day, now - 7 * day, now - 30 * day], 1), [now, now - 1200, now - day, now - 7 * day, now - 30 * day]);
        assert_eq!(left(&[now, now - 1, now - 2], 1).len(), 3);
        // too much: the oldest go, and the one just made stays whatever it takes
        assert_eq!(left(&[now, now - day, now - 2 * day], MOST / 2), [now, now - day]);
        assert_eq!(left(&[now, now - day], MOST * 2), [now]);
        let mut others = list(&[now], MOST);
        others.push((8, now - day, "other".into(), 5));
        assert_eq!(too_many(others, 7).len(), 1);
    }
}
