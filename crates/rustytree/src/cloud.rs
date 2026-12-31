//! Which folders are kept the same as a cloud: what is deleted in them is deleted there too, also for those it is shared with.
//!
//! Each service says it in its own way, and only the ways it (or Windows) describes are used here; nobody's account or database is opened.
//! - Windows: every sync root that was registered with it (`SyncRootManager`, "Integrate a cloud storage provider" on Microsoft Learn).
//! - OneDrive: the environment variables it sets.
//! - Dropbox: `info.json` ("How to find the Dropbox folder", its help pages).
//! - Google Drive: a folder it mirrors is registered nowhere. It has hidden folders of its own at its top, by which it is known here; that
//!   is what people report, Google promises nothing of it. For all that this misses there is a list in the settings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;

use rustytree_scan::{NodeId, Tree};
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW};

use crate::folders::is_same;

const GOOGLE: &str = "Google Drive";
/// Where it puts what is on its way, at the top of every folder it keeps the same.
const GOOGLES: [&str; 2] = [".tmp.drivedownload", ".tmp.driveupload"];
const ROOTS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";

/// A folder and the service that has the same in the cloud: of one that the user named the folder's own name.
#[derive(Clone, PartialEq, Debug)]
pub struct Synced {
    pub folder: PathBuf,
    pub service: Arc<str>,
}

/// `Dropbox!S-1-5-21-…!Personal`: the name of it that people know.
fn service(id: &str) -> Arc<str> {
    let id = id.split('!').next().unwrap_or(id);
    let low = id.to_lowercase();
    let known = [("onedrive", "OneDrive"), ("sharepoint", "SharePoint"), ("dropbox", "Dropbox"), ("google", GOOGLE), ("drivefs", GOOGLE), ("icloud", "iCloud"), ("nextcloud", "Nextcloud"), ("box", "Box")];
    known.iter().find(|k| low.contains(k.0)).map_or(id, |k| k.1).into()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The names of the keys, or of the values, below one.
fn names_in(key: &str, values: bool) -> Vec<String> {
    let mut h: HKEY = null_mut();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(key).as_ptr(), 0, KEY_READ, &mut h) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let all = (0..).map_while(|i| {
        let mut name = [0u16; 512];
        let mut n = name.len() as u32;
        let e = unsafe {
            if values { RegEnumValueW(h, i, name.as_mut_ptr(), &mut n, null_mut(), null_mut(), null_mut(), null_mut()) } else { RegEnumKeyExW(h, i, name.as_mut_ptr(), &mut n, null_mut(), null_mut(), null_mut(), null_mut()) }
        };
        // (one with a name that nobody gives a sync root is passed over)
        if e == ERROR_MORE_DATA { Some(String::new()) } else { (e == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..n as usize])) }
    }).filter(|n| !n.is_empty()).collect();
    unsafe { RegCloseKey(h) };
    all
}

fn words(key: &str, name: &str) -> Option<String> {
    let mut v = [0u16; 2048];
    let mut n = size_of_val(&v) as u32;
    let e = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), v.as_mut_ptr().cast(), &mut n) };
    (e == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(v.len())]))
}

fn registered() -> Vec<Synced> {
    names_in(ROOTS, false).into_iter().flat_map(|id| {
        let at = format!(r"{ROOTS}\{id}\UserSyncRoots");
        names_in(&at, true).into_iter().filter_map(move |user| Some(Synced { folder: words(&at, &user)?.into(), service: service(&id) }))
    }).collect()
}

/// The folders in Dropbox's `info.json`: one for each account.
fn of_dropbox(json: &str) -> Vec<PathBuf> {
    let all: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    all.as_object().into_iter().flat_map(|o| o.values()).filter_map(|a| Some(PathBuf::from(a.get("path")?.as_str()?))).collect()
}

/// What this computer says, and the folders that the user named (`own`). A folder counts once, by whoever says it first. Not on the
/// interface thread.
pub fn folders(own: &[PathBuf]) -> Vec<Synced> {
    let of = |folder: PathBuf, service: &str| Synced { folder, service: service.into() };
    let one = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(std::env::var_os).map(|p| of(p.into(), "OneDrive"));
    let boxes = ["APPDATA", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os).filter_map(|d| std::fs::read_to_string(Path::new(&d).join(r"Dropbox\info.json")).ok()).flat_map(|t| of_dropbox(&t)).map(|p| of(p, "Dropbox"));
    once(registered().into_iter().chain(one).chain(boxes).chain(own.iter().map(|p| of(p.clone(), &p.file_name().unwrap_or_default().to_string_lossy()))))
}

fn once(all: impl Iterator<Item = Synced>) -> Vec<Synced> {
    let mut out: Vec<Synced> = Vec::new();
    for s in all {
        // (a drive's root is no such folder, whatever a value says that was left empty)
        if s.folder.parent().is_some() && s.folder.is_absolute() && !out.iter().any(|o| is_same(&o.folder, &s.folder)) {
            out.push(s);
        }
    }
    out
}

/// The same in one scan.
#[derive(Default, Debug)]
pub struct Here {
    /// All of it lies in such a folder.
    whole: Option<Arc<str>>,
    at: HashMap<NodeId, Arc<str>>,
    /// Those known on this computer, and those that were known by what is in this scan.
    pub folders: Vec<Synced>,
}

impl Here {
    /// Not on the interface thread.
    pub fn of(tree: &Tree, all: Vec<Synced>) -> Here {
        let around = |f: &Path| tree.root().ancestors().any(|a| is_same(a, f));
        let is_googles = |f: &Path| GOOGLES.iter().any(|g| f.join(g).is_dir());
        let whole = all.iter().find(|s| around(&s.folder)).map(|s| s.service.clone()).or_else(|| tree.root().ancestors().any(is_googles).then(|| GOOGLE.into()));
        let mut at: HashMap<NodeId, Arc<str>> = (0..tree.len()).filter(|&n| GOOGLES.iter().any(|g| tree.name_bytes(n) == g.as_bytes()) && tree.is_dir(n) && !tree.is_gone(n)).filter_map(|n| Some((tree.parent(n)?, GOOGLE.into()))).collect();
        let folders = once(all.iter().cloned().chain(at.iter().map(|(&n, s)| Synced { folder: tree.path(n), service: s.clone() })));
        at.extend(all.iter().filter_map(|s| Some((tree.find(&s.folder).filter(|&n| n > 0)?, s.service.clone()))));
        Here { whole, at, folders }
    }

    /// The service that has this entry too, or something that lies in it.
    pub fn of_entry(&self, tree: &Tree, n: NodeId) -> Option<&Arc<str>> {
        if self.whole.is_some() || self.at.is_empty() {
            return self.whole.as_ref();
        }
        let up = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n));
        up(n).find_map(|n| self.at.get(&n)).or_else(|| self.at.iter().find(|a| up(*a.0).any(|x| x == n)).map(|a| a.1))
    }

    pub fn is_empty(&self) -> bool {
        self.whole.is_none() && self.at.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_people_know_comes_from_the_key() {
        let of = |id: &str| service(id).to_string();
        assert_eq!(of("OneDrive!S-1-5-21-1-2-3-1001!Personal"), "OneDrive");
        assert_eq!(of("Dropbox!S-1-5-21-1-2-3-1001!Business"), "Dropbox");
        assert_eq!(of("GoogleDriveFS!S-1-5-21!x"), "Google Drive");
        assert_eq!(of("Some Other Sync!S-1-5-21!x"), "Some Other Sync");
        assert_eq!(of(""), "");
    }

    #[test]
    fn dropbox_says_where_its_folders_are() {
        let both = r#"{"personal": {"path": "C:\\Users\\me\\Dropbox (Personal)", "host": 1, "is_team": false}, "business": {"path": "D:\\Dropbox (Work)", "host": 2}}"#;
        let mut all = of_dropbox(both);
        all.sort();
        assert_eq!(all, [PathBuf::from(r"C:\Users\me\Dropbox (Personal)"), PathBuf::from(r"D:\Dropbox (Work)")]);
        assert!(of_dropbox("").is_empty() && of_dropbox("[1]").is_empty() && of_dropbox(r#"{"personal": {"host": 1}}"#).is_empty());
    }

    #[test]
    fn a_folder_counts_once_and_a_drive_never() {
        let of = |f: &str, s: &str| Synced { folder: f.into(), service: s.into() };
        let all = once([of(r"C:\Users\me\OneDrive", "OneDrive"), of(r"c:\users\ME\onedrive", ""), of(r"D:\", "x"), of("", "y"), of("Sync", "z"), of(r"D:\Mirror", "")].into_iter());
        assert_eq!(all, [of(r"C:\Users\me\OneDrive", "OneDrive"), of(r"D:\Mirror", "")]);
    }

    #[test]
    fn what_lies_in_such_a_folder_or_around_it_is_known() {
        let dir = std::env::temp_dir().join(format!("rustytree-cloud-{}", std::process::id()));
        for f in [r"mirror\.tmp.driveupload", r"mirror\deep\er", r"named\in", "beside"] {
            std::fs::create_dir_all(dir.join(f)).unwrap();
        }
        for f in [r"mirror\deep\er\a.txt", r"named\in\b.txt", r"beside\c.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let scan = |p: &Path| rustytree_scan::Scan::start(p, rustytree_scan::Options { method: rustytree_scan::Method::Walk, ..Default::default() }).wait().unwrap().0;
        let tree = scan(&dir);
        let here = Here::of(&tree, vec![Synced { folder: dir.join("NAMED"), service: "Mine".into() }]);
        let of = |p: &str| here.of_entry(&tree, tree.find(&dir.join(p)).unwrap()).map(|s| s.to_string());
        assert_eq!(of(r"mirror\deep\er\a.txt").as_deref(), Some("Google Drive"));
        assert_eq!(of("mirror").as_deref(), Some("Google Drive"));
        assert_eq!(of(r"named\in\b.txt").as_deref(), Some("Mine"));
        assert_eq!(of(r"beside\c.txt"), None);
        assert_eq!(here.folders.len(), 2);
        // all of the scan goes with what is in it; and a scan that begins further in is in it whole
        assert!(here.of_entry(&tree, 0).is_some());
        let inner = scan(&dir.join(r"mirror\deep"));
        assert_eq!(Here::of(&inner, Vec::new()).of_entry(&inner, 0).map(|s| s.to_string()).as_deref(), Some("Google Drive"));
        assert!(Here::of(&scan(&dir.join("beside")), Vec::new()).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
