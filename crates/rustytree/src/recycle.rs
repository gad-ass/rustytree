//! Moving something to the Recycle Bin, and only there. Whenever it is not certain that Windows will keep it in the bin, that it is
//! what the scan saw, or that nobody needs it to start the computer, nothing is touched and the reason is said.
//!
//! WHY NOT JUST ASK WINDOWS: its engine deletes for good what the bin does not take, and answers its own question with "yes" once the
//! confirmation is ours. `FOF_WANTNUKEWARNING` changes nothing about that (measured in rustyfiles, its issue 3806: a 100 GB file was
//! gone without a word). So, after rustyfiles' `crates/rf-win/src/{fileops,organize}.rs` (MIT, (c) 2026 Özer Güzel): the bin's settings
//! are read and the size compared BEFORE the engine sees anything, and the engine is ended when it announces a delete for good.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

use rustytree_scan::{FileId, NodeId, Totals, Tree};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::UI::Shell::{
    FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NO_CONNECTED_ELEMENTS, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows_core::{HRESULT, PCWSTR, Ref, implement};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_SkyDrive, FOLDERID_Videos, FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_Public, FOLDERID_RoamingAppData, FOLDERID_UserProfiles, FOLDERID_Windows, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHFILEINFOW, SHGFI_DISPLAYNAME, SHGetFileInfoW, SHGetKnownFolderPath, SHQUERYRBINFO, SHQueryRecycleBinW};

use crate::ask::{Row, Said, Tone};
use crate::lang::say;
use crate::putback::Writing;
use crate::text;

/// The one switch of deleting. Off: no menu line, no key, and [`recycle`] refuses; all the rest of the program stays as it is.
pub const DELETING: bool = true;

static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Held while something is on its way to the bin, the settings are written, or a newer version takes this one's place: the program does not
/// end in the middle of that.
pub struct Busy(());

impl Busy {
    pub fn new() -> Busy {
        BUSY.fetch_add(1, SeqCst);
        Busy(())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, SeqCst);
    }
}

/// Ends the program after this time, or later, once nobody is [`Busy`] any more.
pub fn end_after(time: std::time::Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(time);
        wait_until_done();
        std::process::exit(0);
    });
}

#[cfg(test)]
pub fn is_busy() -> bool {
    BUSY.load(SeqCst) > 0
}

/// Returns when nobody is [`Busy`] any more.
pub fn wait_until_done() {
    while BUSY.load(SeqCst) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Why something is not moved. Nothing was touched, except for [`No::Unsure`] and [`No::Partly`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// Deleting is off in this version.
    Off,
    /// This window has administrator rights: it only looks.
    Admin,
    /// The name means something else to Windows' shell than to the disk.
    Name,
    LongPath,
    /// Windows, a program or the account needs it.
    Vital,
    /// Windows did not say where the accounts and its own folders are, so it is not known what is needed.
    NoPlaces,
    /// Another item lies there now.
    Changed,
    /// The same item, but not of the size the question showed: to be asked again, with these numbers.
    Grown(Box<Checked>),
    /// A junction or a symbolic link. What it leads to is not asked about, so it stays.
    Link,
    /// The scan does not know the file's id, so it cannot be told from another one of the same name.
    Unknown,
    /// No drive with a Recycle Bin: a network drive, a memory stick.
    NoBin,
    BinOff,
    TooLarge { size: u64, room: u64 },
    BinFull { size: u64, room: u64 },
    /// Each of them would go, but not all of them together.
    Together { size: u64, room: u64 },
    /// Windows has a smaller limit of its own for the folder it lies in (Downloads, Documents).
    OwnLimit { size: u64, room: u64 },
    /// What the bin takes could not be found out.
    BinUnknown,
    /// Something in it could not be read, so its size is not known.
    Unreadable,
    /// It lies in the cloud: the bin of this computer cannot hold it.
    Cloud,
    /// Windows was about to delete it for good and was stopped.
    ForGood,
    /// Windows was about to take something along that nobody asked for.
    Other,
    /// Windows could not do it: the item is where it was.
    Failed(i32),
    /// It is gone, and it could not be seen that the bin has it.
    Unsure,
    /// It is still there, but not all of it as it was.
    Partly,
    /// No other copy of it is there any more as it was read.
    Last,
}

impl No {
    /// The message for it. `of`: what was asked about. When only all of them together are too much, no single one is named: `less` says
    /// what to do then, with `{more}` for how much it is too much.
    pub fn said(&self, of: Option<Row>, less: &str) -> Said {
        let tone = if matches!(self, No::Failed(_) | No::Unsure | No::Partly | No::ForGood | No::Other) { Tone::Error } else { Tone::Warning };
        // (not where it is not known)
        let title = if matches!(self, No::Unsure | No::Partly) { say("Recycle Bin") } else { say("Nothing was deleted.") };
        match self {
            No::Together { size, room } => Said::new(tone, title, format!("{} {}", self.why(), less.replace("{more}", &text::size(size.saturating_sub(*room)))).trim()),
            _ => Said::new(tone, title, self.why()).about(of),
        }
    }

    /// Whether the others could go without this one: then it loses its mark.
    pub fn is_its_own(&self) -> bool {
        !matches!(self, No::BinFull { .. } | No::Together { .. })
    }

    /// The reason alone.
    pub fn why(&self) -> String {
        match self {
            No::Off => say("Nothing was deleted.").to_string(),
            No::Admin => say("This window has administrator rights and only shows things.").into(),
            No::Name => say("Windows could take its name, or a name in its path or inside it, for another one.").into(),
            No::LongPath => say("Its path, or a path inside it, is too long for the Recycle Bin.").into(),
            No::Link => say("This is a link, and RustyTree does not delete links.").into(),
            No::Vital => say("Windows, a program or your account needs this, so it stays.").into(),
            No::NoPlaces | No::Unknown | No::BinUnknown | No::Unreadable => say("It could not be checked whether this can be deleted safely.").into(),
            No::Grown(_) | No::Changed => say("It has changed since the scan. Scan again.").into(),
            No::NoBin => say("This drive has no Recycle Bin").into(),
            No::BinOff => say("The Recycle Bin is off or too small for this file").into(),
            No::TooLarge { size, room } | No::OwnLimit { size, room } => format!("{} ({} > {})", say("The Recycle Bin is off or too small for this file"), text::size(*size), text::size(*room)),
            No::BinFull { size, room } => format!("{} ({} > {})", say("The Recycle Bin is too full. Empty it first."), text::size(*size), text::size(*room)),
            No::Together { size, room } => say("Together {size}, the Recycle Bin takes {room}.").replace("{size}", &text::size(*size)).replace("{room}", &text::size(*room)),
            No::Cloud => say("Some of it is only in the cloud.").into(),
            No::ForGood | No::Other => say("Windows was about to delete more than asked, or for good, so it was stopped.").into(),
            No::Failed(code) => format!("{}: {}", say("Could not be sent to the Recycle Bin"), reason(*code)),
            No::Unsure | No::Partly => say("It could not be confirmed that all of it was moved. Look in the Recycle Bin and scan again (F5).").into(),
            No::Last => say("One copy of each file stays: the last one can't be ticked.").into(),
        }
    }
}

/// What lies at a path now, checked: it can go to the bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// As the disk names it, with links, `subst` drives and short names on the way resolved.
    pub path: PathBuf,
    pub id: FileId,
    pub dir: bool,
    /// Every name counts here, also a further one of the same file.
    pub size: u64,
    pub files: u64,
    /// What it takes in the bin, in whole clusters.
    room: u64,
    /// The last change of a file in it, in seconds since 1970.
    pub newest: u32,
    /// The user's own main folders that go whole with it: Desktop, Documents and so on, by name.
    pub main: Vec<String>,
}

impl Checked {
    /// To be looked at once more.
    fn again(&self) -> Asked {
        Asked { path: self.path.clone(), id: Some(self.id), dir: self.dir, was: None }
    }

    /// What it takes in the bin.
    pub fn room(&self) -> u64 {
        self.room
    }

    #[cfg(test)]
    pub fn for_tests(path: PathBuf, id: FileId, size: u64) -> Checked {
        Checked { path, id, dir: false, size, files: 1, room: size, newest: 0, main: Vec::new() }
    }
}

/// What the scan knew of an entry: the user decided by that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Was {
    files: u64,
    /// `None` where one of the files has a further name elsewhere, which is where the scan counted its size.
    size: Option<u64>,
    newest: u32,
}

impl Was {
    fn is(&self, files: u64, size: u64, newest: u32) -> bool {
        self.files == files && self.size.is_none_or(|s| s == size) && self.newest == newest
    }
}

/// An entry of the scan that is to be moved, or that has to stay.
#[derive(Debug, Clone)]
pub struct Asked {
    pub path: PathBuf,
    pub id: Option<FileId>,
    pub dir: bool,
    /// `None`: only its id is compared.
    pub was: Option<Was>,
}

impl Asked {
    /// Goes through all that is in a folder, whatever a filter hides: not on the interface thread.
    pub fn of(tree: &Tree, n: NodeId) -> Asked {
        let (totals, mut was) = (Totals::default(), Was { files: 0, size: Some(0), newest: 0 });
        let mut open = vec![n];
        while let Some(n) = open.pop() {
            if tree.is_dir(n) {
                open.extend(tree.children(n).filter(|&c| !tree.is_gone(c)));
                continue;
            }
            let t = tree.total(n, &totals);
            was.files += 1;
            was.size = was.size.filter(|_| !tree.is_extra_name(n)).map(|s| s.saturating_add(t.size));
            was.newest = was.newest.max(t.mtime);
        }
        Asked { was: Some(was), ..Asked::by_id(tree, n) }
    }

    /// For an entry that is compared with something newer than the scan.
    pub fn by_id(tree: &Tree, n: NodeId) -> Asked {
        Asked { path: tree.path(n), id: tree.file_id(n), dir: tree.is_dir(n), was: None }
    }
}

/// What a failure's number means. The engine has numbers of its own, for which Windows has no words.
pub fn reason(code: i32) -> String {
    match code as u32 {
        // COPYENGINE_E_SHARING_VIOLATION_SRC and _DEST, and the same said plainly
        0x8027_0027 | 0x8027_0028 | 0x8007_0020 => say("It can't be deleted because it is open in another program.").into(),
        // COPYENGINE_E_REQUIRES_ELEVATION, _ACCESS_DENIED_SRC and _DEST
        0x8027_0002 | 0x8027_0021 | 0x8027_0022 | 0x8007_0005 => say("Access denied").into(),
        _ => Some(windows_core::Error::from_hresult(HRESULT(code)).message()).filter(|m| !m.trim().is_empty()).unwrap_or_else(|| format!("{} 0x{code:08X}.", say("Error"))),
    }
}

fn wide(p: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    p.as_ref().encode_wide().chain([0]).collect()
}

/// What lies in the bin of a drive, or in all of them: this user's part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub items: u64,
    pub size: u64,
}

/// `None`, for all drives together, or a drive's root. Not on the interface thread.
pub fn held(root: Option<&Path>) -> Option<Held> {
    #[cfg(feature = "trial_bin")]
    if true {
        return Some(trial::held());
    }
    let w = root.map(wide);
    let mut i = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
    let ok = unsafe { SHQueryRecycleBinW(w.as_ref().map_or(null(), |w| w.as_ptr()), &mut i) } == 0;
    ok.then_some(Held { items: i.i64NumItems.max(0) as u64, size: i.i64Size.max(0) as u64 })
}

/// Why the bin was not emptied, or not all of it.
#[derive(Debug, PartialEq, Eq)]
pub enum Full {
    Admin,
    /// Something else is in it than the question said: to be asked again, with this.
    Other(Held),
    Failed(i32),
}

/// Empties the bin of a drive, or all of them, when there is still in it what the question said. It cannot be taken back. Not on the
/// interface thread.
pub fn empty(root: Option<&Path>, asked: Held) -> Result<(), Full> {
    empty_by(crate::win::is_admin() || cfg!(feature = "trial_bin"), asked, || held(root), || {
        let w = root.map(wide);
        unsafe { SHEmptyRecycleBinW(null_mut(), w.as_ref().map_or(null(), |w| w.as_ptr()), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }
    })
}

/// [`empty`], with the two questions to Windows given: a test never calls the real one.
fn empty_by(admin: bool, asked: Held, held: impl Fn() -> Option<Held>, call: impl FnOnce() -> i32) -> Result<(), Full> {
    if admin {
        return Err(Full::Admin);
    }
    match held() {
        Some(now) if now == asked => {}
        // (somebody else emptied it: then it is as it was to be)
        Some(Held { items: 0, .. }) => return Ok(()),
        Some(now) => return Err(Full::Other(now)),
        None => return Err(Full::Failed(0x8000_4005_u32 as i32)),
    }
    let code = call();
    // (what counts is what is left, not the number: Windows says "done" also when a file in use stayed)
    match held() {
        Some(Held { items: 0, .. }) => Ok(()),
        _ if code < 0 => Err(Full::Failed(code)),
        _ => Err(Full::Failed(0x8007_0020_u32 as i32)),
    }
}

/// The path that Windows takes letter by letter.
pub fn literal(p: &Path) -> PathBuf {
    let s = p.as_os_str();
    if s.to_string_lossy().starts_with(r"\\") {
        return p.into();
    }
    let mut out = OsString::from(r"\\?\");
    out.push(s);
    out.into()
}

// ---- names

/// Whether the shell could read a name on the way as another one: it cuts dots and spaces at the end, takes `*` and `?` for a pattern,
/// and `nul` for a device. Such names come from Linux or from programs that go around the shell.
pub fn odd_name(p: &Path) -> bool {
    p.components().any(|c| {
        let Component::Normal(n) = c else { return matches!(c, Component::ParentDir | Component::CurDir) };
        // (half a character: no text at all)
        let Some(n) = n.to_str() else { return true };
        let stem = n.split('.').next().unwrap_or(n).trim_end().to_lowercase();
        let device = ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.as_str())
            || ["com", "lpt"].iter().any(|d| stem.strip_prefix(d).is_some_and(|r| r.chars().count() == 1 && r.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))));
        device || n.ends_with(['.', ' ']) || n.chars().any(|c| c < ' ' || "*?<>|\":/\\".contains(c))
    })
}

// ---- what is needed

pub fn low(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase();
    s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches('\\').to_string()
}

/// Is `a` the folder `b`, or in it?
fn within(a: &str, b: &str) -> bool {
    a.strip_prefix(b).is_some_and(|r| r.is_empty() || r.starts_with('\\'))
}

/// The places nothing is deleted from. All in lower case, without a backslash at the end, and each also as the disk names it (`C:\Users`
/// can be a link to another drive) and by its short name (a scan keeps the path it was opened with).
#[derive(Debug, Default)]
struct Places {
    /// With all that is in them.
    whole: Vec<String>,
    /// Themselves only: what lies in them is the user's.
    only: Vec<String>,
    /// The folder of the accounts, the user's own, and the one for everybody.
    users: Vec<String>,
    me: Vec<String>,
    public: Vec<String>,
}

/// Where one of Windows' own folders is, in lower case.
fn known_folder(id: &GUID) -> Option<String> {
    folder_as_named(id).map(|p| low(&p))
}

fn folder_as_named(id: &GUID) -> Option<PathBuf> {
    let mut p: *mut u16 = null_mut();
    let ok = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut p) } == 0;
    let s = (ok && !p.is_null()).then(|| {
        let n = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        PathBuf::from(OsString::from_wide(unsafe { std::slice::from_raw_parts(p, n) }))
    });
    unsafe { CoTaskMemFree(Some(p as _)) };
    s
}

/// Whether it lies where browsers put what they fetch: in a folder called Downloads, in that of this computer wherever it was moved to, or in
/// one that is called what Windows calls that here ("Pobrane"). Not on the interface thread the first time.
pub fn is_fetched(p: &Path) -> bool {
    static AT: LazyLock<(Vec<String>, String)> = LazyLock::new(|| {
        let Some(p) = folder_as_named(&FOLDERID_Downloads) else { return Default::default() };
        let name: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut i: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let ok = unsafe { SHGetFileInfoW(name.as_ptr(), 0, &mut i, size_of::<SHFILEINFOW>() as u32, SHGFI_DISPLAYNAME) } != 0;
        let shown = if ok { String::from_utf16_lossy(&i.szDisplayName).split('\0').next().unwrap_or_default().to_lowercase() } else { String::new() };
        (both_names(low(&p)).collect(), shown)
    });
    is_in_downloads(p, &AT.0, &AT.1)
}

fn is_in_downloads(p: &Path, at: &[String], shown: &str) -> bool {
    let p = low(p);
    at.iter().any(|d| within(&p, d)) || p.rsplit('\\').skip(1).any(|n| n == "downloads" || !shown.is_empty() && n == shown)
}

/// The 8.3 name of all that is in a path (`c:\users\runner~1`), when the drive has one that is not the path itself.
fn short_name(p: &str) -> Option<String> {
    let long: Vec<u16> = p.encode_utf16().chain([0]).collect();
    let mut short = [0u16; 1024];
    let n = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), short.len() as u32) } as usize;
    (n > 0 && n < short.len()).then(|| low(Path::new(&OsString::from_wide(&short[..n])))).filter(|s| s != p)
}

/// A folder's path, how the disk names it when that is another one, and its short name.
fn both_names(p: String) -> impl Iterator<Item = String> {
    let real = see(Path::new(&p)).ok().map(|s| low(&s.path)).filter(|r| *r != p);
    let short = short_name(&p).filter(|s| real.as_ref() != Some(s));
    [Some(p), real, short].into_iter().flatten()
}

/// The user's main folders where Windows has them now, also moved to another drive or into OneDrive, with their names.
fn main_folders() -> Vec<(String, String)> {
    let ids = [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Videos, &FOLDERID_Music, &FOLDERID_SkyDrive];
    let vars = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    ids.into_iter().filter_map(folder_as_named).chain(vars).filter_map(|p| Some((low(&p), p.file_name()?.to_string_lossy().into_owned())))
        .flat_map(|(p, name)| both_names(p).map(move |p| (p, name.clone())).collect::<Vec<_>>()).collect()
}

/// Which of `all` go whole when `p` goes: the one it is itself, else those that lie in it.
fn whole_in(all: &[(String, String)], p: &Path) -> Vec<String> {
    let p = low(p);
    if let Some((_, name)) = all.iter().find(|a| a.0 == p) {
        return vec![name.clone()];
    }
    let mut names: Vec<String> = all.iter().filter(|a| within(&a.0, &p)).map(|a| a.1.clone()).collect();
    names.sort();
    names.dedup();
    names
}

/// The same for this computer. Not on the interface thread: the first call asks Windows, and one of them can be on a slow drive.
fn main_folders_in(p: &Path) -> Vec<String> {
    static MAIN: LazyLock<Vec<(String, String)>> = LazyLock::new(main_folders);
    whole_in(&MAIN, p)
}

/// The folders that are all this program's own: installed by rustyfiles, but not when it is run from Downloads.
fn own_folders(me: &[String]) -> Vec<String> {
    me.iter().filter(|p| p.contains(r"\rustyfiles-addons\")).filter_map(|p| Some(p.rsplit_once('\\')?.0.to_string())).collect()
}

impl Places {
    fn read() -> Places {
        let env = |k: &str| std::env::var_os(k).map(|v| low(Path::new(&v)));
        let list = |a: &[&GUID], b: &[&str]| a.iter().filter_map(|id| known_folder(id)).chain(b.iter().filter_map(|k| env(k))).filter(|s| s.len() > 2).collect::<Vec<_>>();
        let me = std::env::current_exe().ok().map(|p| low(&p));
        // (started through the add-on's `current`, a link, its own path is not where its files are: the real one counts as well)
        let me: Vec<String> = me.into_iter().flat_map(both_names).collect();
        let own = own_folders(&me);
        let both = |l: Vec<String>| l.into_iter().flat_map(both_names).collect::<Vec<_>>();
        let one = |id, var: &str| both(known_folder(id).or_else(|| env(var)).into_iter().collect());
        Places {
            whole: both(list(&[&FOLDERID_Windows, &FOLDERID_ProgramFilesX64, &FOLDERID_ProgramFilesX86, &FOLDERID_ProgramData], &["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"]).into_iter().chain(own).collect()),
            only: both(list(&[&FOLDERID_Profile, &FOLDERID_RoamingAppData, &FOLDERID_LocalAppData, &FOLDERID_LocalAppDataLow, &FOLDERID_Public], &["USERPROFILE", "APPDATA", "LOCALAPPDATA"])
                .into_iter().chain(me).collect()),
            users: both(known_folder(&FOLDERID_UserProfiles).into_iter().collect()),
            me: one(&FOLDERID_Profile, "USERPROFILE"),
            public: one(&FOLDERID_Public, "PUBLIC"),
        }
    }

    /// Whether enough is known to say what is not needed.
    fn known(&self) -> bool {
        !self.users.is_empty() && !self.whole.is_empty()
    }

    fn keep(&self, p: &Path) -> bool {
        let p = low(p);
        if p.len() <= 2 {
            return true;
        }
        if self.whole.iter().any(|w| within(&p, w) || within(w, &p)) || self.only.iter().any(|o| within(o, &p)) {
            return true;
        }
        // what Windows keeps for itself at the top of a drive
        let top = p.get(3..).and_then(|r| r.split('\\').next()).unwrap_or("");
        let system = self.whole.first().and_then(|w| w.get(..2)).is_some_and(|d| p.starts_with(d));
        if ["$recycle.bin", "system volume information", "config.msi", "pagefile.sys", "swapfile.sys", "hiberfil.sys"].contains(&top)
            || system && (["recovery", "boot", "efi", "$winreagent", "documents and settings", "bootmgr", "bootnxt"].contains(&top) || top.starts_with("dumpstack.log"))
        {
            return true;
        }
        self.users.iter().any(|users| {
            if within(users, &p) {
                return true;
            }
            let Some(rest) = p.strip_prefix(users.as_str()).and_then(|r| r.strip_prefix('\\')) else { return false };
            // every account's folder itself, all of another's, and the user's own part of the registry
            let Some((_, inside)) = rest.split_once('\\') else { return true };
            let mine = self.me.iter().any(|m| within(&p, m));
            !(mine || self.public.iter().any(|m| within(&p, m))) || mine && inside.starts_with("ntuser.")
        })
    }
}

/// Why nothing at this path is deleted, whatever it is: Windows, the programs or the account need it, or something in it. (The first
/// call asks Windows for its folders; the later ones read no disk.)
pub fn kept(p: &Path) -> Option<No> {
    static PLACES: LazyLock<Places> = LazyLock::new(Places::read);
    if !PLACES.known() {
        return Some(No::NoPlaces);
    }
    PLACES.keep(p).then_some(No::Vital)
}

// ---- the bin

/// What a drive's Recycle Bin takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bin {
    off: bool,
    max: u64,
    used: u64,
}

impl Bin {
    fn takes(&self, size: u64) -> Result<(), No> {
        if self.off {
            return Err(No::BinOff);
        }
        // (a little less than its limit: how Windows counts at the very edge is not known, and there it deletes for good)
        let max = self.max - self.max / 20;
        if size > max {
            return Err(No::TooLarge { size, room: max });
        }
        let room = max.saturating_sub(self.used);
        if size > room { Err(No::BinFull { size, room }) } else { Ok(()) }
    }
}

/// The bin's limit where nobody set one: a tenth of the first 40 GB and a twentieth of the rest.
fn usual_limit(drive: u64) -> u64 {
    let first = drive.min(40 << 30);
    first / 10 + (drive - first) / 20
}

/// The limit that counts: the drive's own setting, or the usual one, and never more than a policy leaves.
fn limit(set: Option<u64>, policy: Option<u64>, drive: u64) -> u64 {
    set.unwrap_or(usual_limit(drive)).min(policy.unwrap_or(u64::MAX))
}

/// A number in the registry: `Ok(None)` when it is not there, `Err` when it could not be read.
fn number(root: HKEY, key: &str, name: &str) -> Result<Option<u32>, No> {
    let (k, n, mut v, mut len) = (wide(key), wide(name), 0u32, 4u32);
    match unsafe { RegGetValueW(root, k.as_ptr(), n.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut v).cast(), &mut len) } {
        ERROR_SUCCESS => Ok(Some(v)),
        // (3: the key is not there either)
        ERROR_FILE_NOT_FOUND | 3 => Ok(None),
        _ => Err(No::BinUnknown),
    }
}

const BITBUCKET: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket";

/// What Windows' settings say of the bin for one of its own folders, such as Downloads: beside the drive's setting there can be one for
/// the folder. Whether Windows heeds it while the folder is on this computer is not known, so the smaller limit counts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Own {
    folder: String,
    off: bool,
    max: Option<u64>,
}

/// Whether the settings for the folders around `p` let it go to the bin. (How much of the limit is used up is not known: the bin's size
/// is known for the whole drive only.)
fn own_takes(own: &[Own], p: &Path, size: u64) -> Result<(), No> {
    let p = low(p);
    for o in own.iter().filter(|o| within(&p, &o.folder)) {
        if o.off {
            return Err(No::BinOff);
        }
        if let Some(room) = o.max.map(|m| m - m / 20).filter(|&m| size > m) {
            return Err(No::OwnLimit { size, room });
        }
    }
    Ok(())
}

/// Whether the bin takes these together, each of which it takes alone. In a folder with a limit of its own, those that lie there count.
fn all_take(bin: &Bin, own: &[Own], list: &[(&Path, u64)]) -> Result<(), No> {
    let together = |no| match no {
        No::TooLarge { size, room } | No::BinFull { size, room } | No::OwnLimit { size, room } => No::Together { size, room },
        no => no,
    };
    let sum = |of: &mut dyn Iterator<Item = u64>| of.fold(0u64, |a, s| a.saturating_add(s));
    bin.takes(sum(&mut list.iter().map(|x| x.1))).map_err(together)?;
    own.iter().try_for_each(|o| {
        let there: Vec<_> = list.iter().filter(|x| within(&low(x.0), &o.folder)).collect();
        there.first().map_or(Ok(()), |x| own_takes(std::slice::from_ref(o), x.0, sum(&mut there.iter().map(|x| x.1))).map_err(together))
    })
}

/// `{374DE290-123F-4565-9164-39C4925E467B}`.
fn guid(s: &str) -> Option<GUID> {
    let hex: String = s.strip_prefix('{')?.strip_suffix('}')?.split('-').collect();
    (hex.len() == 32).then(|| u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128))?
}

/// Reads those settings. Nothing is written.
fn read_own() -> Result<Vec<Own>, No> {
    let key = format!(r"{BITBUCKET}\KnownFolder");
    let (k, mut h): (_, HKEY) = (wide(&key), null_mut());
    match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_READ, &mut h) } {
        ERROR_SUCCESS => {}
        ERROR_FILE_NOT_FOUND | 3 => return Ok(Vec::new()),
        _ => return Err(No::BinUnknown),
    }
    let mut names = Vec::new();
    let end = loop {
        let (mut name, mut n) = ([0u16; 256], 256u32);
        match unsafe { RegEnumKeyExW(h, names.len() as u32, name.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) } {
            ERROR_SUCCESS => names.push(String::from_utf16_lossy(&name[..n as usize])),
            e => break e,
        }
    };
    unsafe { RegCloseKey(h) };
    if end != ERROR_NO_MORE_ITEMS {
        return Err(No::BinUnknown);
    }
    let mut own = Vec::new();
    for n in names {
        // (one this computer does not have lies around nothing)
        let Some(folder) = guid(&n).and_then(|g| known_folder(&g)) else { continue };
        let of = format!(r"{key}\{n}");
        let off = number(HKEY_CURRENT_USER, &of, "NukeOnDelete")?.is_some_and(|v| v != 0);
        let max = number(HKEY_CURRENT_USER, &of, "MaxCapacity")?.map(|mb| (mb as u64) << 20);
        own.extend(both_names(folder).map(|folder| Own { folder, off, max }));
    }
    Ok(own)
}

/// Reads what the bin of a drive (`C:\`) is set to, not what is in it (`used` is 0). Nothing is written.
fn read_bin(root: &str) -> Result<Bin, No> {
    #[cfg(feature = "trial_bin")]
    if let Some(max) = trial::limit() {
        return Ok(Bin { off: false, max, used: 0 });
    }
    let r = wide(root);
    if unsafe { GetDriveTypeW(r.as_ptr()) } != 3 {
        return Err(No::NoBin);
    }
    let mut all = 0;
    if unsafe { GetDiskFreeSpaceExW(r.as_ptr(), null_mut(), &mut all, null_mut()) } == 0 || all == 0 {
        return Err(No::BinUnknown);
    }
    const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    let mut policy = None;
    for h in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if number(h, POLICY, "NoRecycleFiles")?.is_some_and(|v| v != 0) {
            return Ok(Bin { off: true, max: 0, used: 0 });
        }
        if let Some(percent) = number(h, POLICY, "RecycleBinSize")? {
            let most = all / 100 * percent.min(100) as u64;
            policy = Some(policy.map_or(most, |p: u64| p.min(most)));
        }
    }
    let mut name = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(r.as_ptr(), name.as_mut_ptr(), 64) } == 0 {
        return Err(No::BinUnknown);
    }
    let name = String::from_utf16_lossy(&name);
    let id = name.split_once('{').and_then(|(_, r)| r.split_once('}')).ok_or(No::BinUnknown)?.0;
    let key = format!(r"{BITBUCKET}\Volume\{{{id}}}");
    if number(HKEY_CURRENT_USER, &key, "NukeOnDelete")?.is_some_and(|v| v != 0) {
        return Ok(Bin { off: true, max: 0, used: 0 });
    }
    Ok(Bin { off: false, max: limit(number(HKEY_CURRENT_USER, &key, "MaxCapacity")?.map(|mb| (mb as u64) << 20), policy, all), used: 0 })
}

/// How much lies in the bin of a drive now. Windows looks at every single thing in it for that: about 0.08 ms for each, so 180 ms with
/// 2,300 things in it (measured).
fn read_used(root: &str) -> Result<u64, No> {
    #[cfg(feature = "trial_bin")]
    return {
        let _ = root;
        Ok(trial::used())
    };
    #[cfg(not(feature = "trial_bin"))]
    {
        let r = wide(root);
        let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
        if unsafe { SHQueryRecycleBinW(r.as_ptr(), &mut q) } != 0 {
            return Err(No::BinUnknown);
        }
        u64::try_from(q.i64Size).map_err(|_| No::BinUnknown)
    }
}

/// How much is in the bin of a drive while many things go there. Asked before each of them, thousands took longer and longer: every one
/// that went made the next question slower. So what went is added here, and Windows is asked anew after some seconds, for others use the
/// bin too, and before every move once there is little room left.
#[derive(Debug, Clone, Copy)]
struct Fill {
    /// What Windows said, when, and how long it took.
    used: u64,
    at: Instant,
    took: Duration,
    /// What was sent there since, also what may not have arrived.
    ours: u64,
}

impl Fill {
    /// What it holds, when `size` more can go there without a new question.
    fn still(&self, max: u64, size: u64, now: Instant) -> Option<u64> {
        // (a tenth of the time at most goes into the questions)
        let good = (self.took * 10).clamp(Duration::from_secs(2), Duration::from_secs(15));
        let used = self.used.saturating_add(self.ours);
        // (what the bin takes ends a twentieth before its limit; from another twentieth before that on nothing is reckoned any more)
        (now.saturating_duration_since(self.at) < good && used.saturating_add(size) <= max - max / 10).then_some(used)
    }
}

/// Many moves, one after another: everything is looked at anew before each, only how much is in the bin is not asked for every time.
#[derive(Default)]
pub struct Run {
    fills: Vec<(String, Fill)>,
    /// The bin's settings for the files that are looked at for one go of the engine.
    bins: Bins,
    /// Where it is written down what went, and where in the bin it lies.
    lot: Option<Arc<Writing>>,
}

impl Run {
    pub fn noted(lot: Option<Arc<Writing>>) -> Run {
        Run { lot, ..Default::default() }
    }

    fn note(&self, c: &Checked, at: &Path) {
        self.lot.iter().for_each(|l| l.note(c, at));
    }

    fn used(&mut self, root: &str, max: u64, size: u64) -> Result<u64, No> {
        self.used_by(root, max, size, read_used)
    }

    fn used_by(&mut self, root: &str, max: u64, size: u64, ask: impl FnOnce(&str) -> Result<u64, No>) -> Result<u64, No> {
        let there = self.fills.iter().position(|f| f.0 == root);
        let at = Instant::now();
        if let Some(used) = there.and_then(|i| self.fills[i].1.still(max, size, at)) {
            return Ok(used);
        }
        // (also when the question fails: what was known before does not hold any longer)
        there.map(|i| self.fills.swap_remove(i));
        let used = ask(root)?;
        self.fills.push((root.to_string(), Fill { used, at: Instant::now(), took: at.elapsed(), ours: 0 }));
        Ok(used)
    }

    /// So much was handed to Windows' engine, whatever came of it.
    fn sent(&mut self, p: &Path, size: u64) {
        let p = low(p);
        self.fills.iter_mut().filter(|f| p.starts_with(&f.0.to_lowercase())).for_each(|f| f.1.ours = f.1.ours.saturating_add(size));
    }

    /// Moves it to the Recycle Bin when it is still what the question showed. Not on the interface thread.
    pub fn recycle(&mut self, asked: &Checked) -> Result<(), No> {
        self.recycle_if(DELETING, crate::win::is_admin(), asked)
    }

    fn recycle_if(&mut self, on: bool, admin: bool, asked: &Checked) -> Result<(), No> {
        may(on, admin)?;
        let now = check_by(&asked.again(), &mut None, Some(self))?;
        if now != *asked {
            return Err(No::Grown(Box::new(now)));
        }
        self.sent(&asked.path, asked.room);
        send(asked, &mut |_, at| self.note(asked, at))
    }

    /// Moves a single file that nobody asked about by itself, such as one of many copies: it has to have this id and size.
    pub fn recycle_file(&mut self, p: &Path, known: Option<FileId>, id: FileId, size: u64) -> Result<(), No> {
        may(DELETING, crate::win::is_admin())?;
        let now = check_by(&Asked { path: p.into(), id: known, dir: false, was: None }, &mut None, Some(self))?;
        if (now.id, now.size) != (id, size) {
            return Err(No::Changed);
        }
        self.sent(&now.path, now.room);
        send(&now, &mut |_, at| self.note(&now, at))
    }

    /// Whether this file can go together with others: looked at as before a move of its own. `None` says only that it has to go alone,
    /// where the reason is found. `first`: the bin's settings are read anew.
    pub fn look(&mut self, asked: &Checked, first: bool) -> Option<Checked> {
        self.look_by(&asked.again(), first).filter(|now| now == asked)
    }

    /// The same for one that [`Run::recycle_file`] would move.
    pub fn look_at_file(&mut self, p: &Path, known: Option<FileId>, id: FileId, size: u64, first: bool) -> Option<Checked> {
        self.look_by(&Asked { path: p.into(), id: known, dir: false, was: None }, first).filter(|now| (now.id, now.size) == (id, size))
    }

    fn look_by(&mut self, asked: &Asked, first: bool) -> Option<Checked> {
        // (a folder is counted and looked at with all that is in it: it goes alone)
        if asked.dir || may(DELETING, crate::win::is_admin()).is_err() {
            return None;
        }
        let mut bins = if first { None } else { self.bins.take() };
        let now = check_by(asked, &mut bins, Some(self)).ok();
        self.bins = bins;
        // (Windows tries a file that is open elsewhere for a second, and one that fails ends the go of the others)
        now.filter(|c| !is_held(&c.path))
    }

    /// Moves files that were looked at just now in one go of Windows' engine, which takes most of its time to get ready. `on` is asked
    /// right before each of them, and told when one is in the bin. For each what came of it: `None` where the engine did not get to it,
    /// for the first one that fails ends it. Empty: they cannot go together, and none was touched.
    pub fn recycle_many(&mut self, list: &[Checked], on: &mut dyn FnMut(On) -> Answer) -> Vec<Option<Result<(), No>>> {
        if self.fit(list).is_err() {
            return Vec::new();
        }
        list.iter().for_each(|c| self.sent(&c.path, c.room));
        send_many(list, on, &mut |i, at| self.note(&list[i], at))
    }

    /// Whether the bin has room for all of these together. They lie on one drive.
    fn fit(&mut self, list: &[Checked]) -> Result<(), No> {
        let Some((root, bin, own)) = self.bins.take() else { return Err(No::BinUnknown) };
        if !list.iter().all(|c| is_on(&c.path, &root)) {
            return Err(No::BinUnknown);
        }
        let all = list.iter().fold(0u64, |a, c| a.saturating_add(c.room));
        let used = self.used(&root, bin.max, all)?;
        all_take(&Bin { used, ..bin }, &own, &list.iter().map(|c| (c.path.as_path(), c.room)).collect::<Vec<_>>())
    }

    /// [`check_all`], a moment before they are moved.
    pub fn check_all(&mut self, files: &[Asked]) -> Result<Vec<Checked>, (usize, No)> {
        check_all_by(files, &[], Some(self))
    }
}

fn may(on: bool, admin: bool) -> Result<(), No> {
    if !on { Err(No::Off) } else if admin { Err(No::Admin) } else { Ok(()) }
}

// ---- what lies there

pub struct Seen {
    pub id: FileId,
    pub dir: bool,
    pub size: u64,
    pub written: u32,
    /// The file has other names. A listing can be late for them: the size and the time are written where it was changed.
    pub names: bool,
    attrs: u32,
    /// Another name for something elsewhere (a junction, a symbolic link). Other marks, such as OneDrive's, are on folders like any other.
    pub link: bool,
    pub path: PathBuf,
}

/// An open file or folder, the entry itself and not where a link leads. Nobody else is kept from it.
pub struct Opened(HANDLE);

impl Opened {
    pub fn at(p: &Path, rights: u32) -> std::io::Result<Opened> {
        let w = wide(literal(p));
        let h = unsafe { CreateFileW(w.as_ptr(), rights, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, null_mut()) };
        if h == INVALID_HANDLE_VALUE { Err(std::io::Error::last_os_error()) } else { Ok(Opened(h)) }
    }

    pub fn handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Looks at what a path names now: the entry itself, not where a link leads.
pub fn see(p: &Path) -> Result<Seen, No> {
    let h = Opened::at(p, FILE_READ_ATTRIBUTES).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { No::Changed } else { No::Unreadable })?;
    see_open(&h)
}

/// The same for one that is open already: what is done with it then is done with this very entry.
pub fn see_open(h: &Opened) -> Result<Seen, No> {
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let mut name = vec![0u16; 32768];
    let n = unsafe { GetFinalPathNameByHandleW(h.0, name.as_mut_ptr(), name.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) } as usize;
    if unsafe { GetFileInformationByHandle(h.0, &mut i) } == 0 || n == 0 || n >= name.len() {
        return Err(No::Unreadable);
    }
    let mut tag = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
    let marked = i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    if marked && unsafe { GetFileInformationByHandleEx(h.0, FileAttributeTagInfo, (&raw mut tag).cast(), size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) } == 0 {
        return Err(No::Unreadable);
    }
    let full = OsString::from_wide(&name[..n]);
    let text = full.to_str().ok_or(No::Name)?;
    // (what is left of a network path keeps its prefix and has no drive letter)
    let path = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text));
    Ok(Seen {
        id: FileId { volume: i.dwVolumeSerialNumber, file: (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64 },
        dir: i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        size: (i.nFileSizeHigh as u64) << 32 | i.nFileSizeLow as u64,
        written: rustytree_scan::unix((i.ftLastWriteTime.dwHighDateTime as i64) << 32 | i.ftLastWriteTime.dwLowDateTime as i64),
        names: i.nNumberOfLinks > 1,
        attrs: i.dwFileAttributes,
        link: marked && rustytree_scan::is_link_tag(tag.ReparseTag),
        path,
    })
}

pub const IN_THE_CLOUD: u32 = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

/// The longest path the shell works with.
const LONGEST: usize = 259;

/// `X:\$Recycle.Bin\`, the longest account number, and `\$RXXXXXX`: what stands in the bin before the ending of a name.
const IN_THE_BIN: usize = 80;

/// Counts what lies in a folder now: (files, bytes, bytes in whole clusters, the last change of one of them). Links are not followed. Anything unreadable is an error,
/// and so is what the shell could not keep: for a path too long, here or in the bin, it asks "delete for good?", and the answer it is
/// given is yes.
fn measure(folder: &Path, cluster: u64) -> Result<(u64, u64, u64, u32), No> {
    use std::os::windows::fs::MetadataExt;
    let long = |p: &Path| p.as_os_str().encode_wide().count();
    let base = literal(folder);
    // (the ending is kept in the bin)
    let bin = IN_THE_BIN + folder.extension().map_or(0, |e| e.encode_wide().count() + 1);
    let (from, here) = (long(&base), long(folder).max(bin));
    let (mut files, mut size, mut room, mut newest) = (0u64, 0u64, 0u64, 0u32);
    let mut open = vec![base];
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(&d).map_err(|_| No::Unreadable)? {
            let e = e.map_err(|_| No::Unreadable)?;
            if odd_name(Path::new(&e.file_name())) {
                return Err(No::Name);
            }
            let path = e.path();
            if here + long(&path) - from > LONGEST {
                return Err(No::LongPath);
            }
            // (out of the listing: no file is opened)
            let m = e.metadata().map_err(|_| No::Unreadable)?;
            if m.file_attributes() & IN_THE_CLOUD != 0 {
                return Err(No::Cloud);
            }
            if m.is_dir() {
                open.push(path);
            } else {
                files += 1;
                size = size.saturating_add(m.len());
                room = room.saturating_add(m.len().checked_next_multiple_of(cluster).unwrap_or(u64::MAX));
                newest = newest.max(rustytree_scan::unix(m.last_write_time() as i64));
            }
        }
    }
    Ok((files, size, room, newest))
}

/// What lies in a folder now, as the scan counts it: also where the bin could not take it.
fn inside(folder: &Path) -> std::io::Result<(u64, u64, u32)> {
    use std::os::windows::fs::MetadataExt;
    let (mut files, mut size, mut newest) = (0u64, 0u64, 0u32);
    let mut open = vec![literal(folder)];
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let m = e.metadata()?;
            if m.is_dir() {
                open.push(e.path());
            } else {
                (files, size, newest) = (files + 1, size.saturating_add(m.len()), newest.max(rustytree_scan::unix(m.last_write_time() as i64)));
            }
        }
    }
    Ok((files, size, newest))
}

/// [`measure`] for whatever it is.
fn count(seen: &Seen) -> Result<(u64, u64, u64, u32), No> {
    let (mut per, mut bytes) = (0, 0);
    let root = wide(seen.path.ancestors().last().unwrap_or(&seen.path));
    let ok = unsafe { GetDiskFreeSpaceW(root.as_ptr(), &mut per, &mut bytes, null_mut(), null_mut()) } != 0;
    let cluster = if ok { (per as u64 * bytes as u64).max(1) } else { 4096 };
    match (seen.dir, seen.link) {
        // (a folder that is a link goes alone, what it points at stays)
        (true, true) => Ok((0, 0, 0, 0)),
        (true, false) => measure(&seen.path, cluster),
        _ => Ok((1, seen.size, seen.size.checked_next_multiple_of(cluster).unwrap_or(u64::MAX), seen.written)),
    }
}

/// Whether this very entry can go to the Recycle Bin now, whatever is in it by now. Reads only. Not on the interface thread.
#[cfg(test)]
pub fn check(p: &Path, known: Option<FileId>, dir: bool) -> Result<Checked, No> {
    check_by(&Asked { path: p.into(), id: known, dir, was: None }, &mut None, None)
}

/// The same for an entry of the scan, which has to be as the scan saw it.
pub fn check_asked(a: &Asked) -> Result<Checked, No> {
    check_by(a, &mut None, None)
}

/// What a drive's bin takes, and the limits of the user's own folders: asked for once in a question about many files. (Before each move
/// the settings are read anew, and [`Run`] says how much is in it.)
type Bins = Option<(String, Bin, Vec<Own>)>;

fn check_by(asked: &Asked, bins: &mut Bins, mut run: Option<&mut Run>) -> Result<Checked, No> {
    let (p, known, dir) = (asked.path.as_path(), asked.id, asked.dir);
    if odd_name(p) {
        return Err(No::Name);
    }
    if let Some(no) = kept(p) {
        return Err(no);
    }
    let seen = see(p)?;
    // (the path on the disk can be another one: a junction or a `subst` drive on the way, a short name)
    if odd_name(&seen.path) {
        return Err(No::Name);
    }
    if let Some(no) = kept(&seen.path) {
        return Err(no);
    }
    let known = known.ok_or(No::Unknown)?;
    if seen.id != known {
        return Err(No::Changed);
    }
    // (also a folder that was made into one since: it keeps its id)
    if seen.link {
        return Err(No::Link);
    }
    if seen.dir != dir {
        return Err(No::Changed);
    }
    if seen.path.as_os_str().encode_wide().count() > LONGEST {
        return Err(No::LongPath);
    }
    let text = seen.path.to_string_lossy();
    let root = match text.as_bytes() {
        [d, b':', b'\\', _, ..] if d.is_ascii_alphabetic() => &text[..3],
        _ => return Err(No::NoBin),
    };
    // a drive hung into a folder has a bin of its own, and no letter to ask by
    let (w, mut vol) = (wide(&seen.path), [0u16; 261]);
    let ok = unsafe { GetVolumePathNameW(w.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) } != 0;
    if !ok || !String::from_utf16_lossy(&vol[..vol.iter().position(|&c| c == 0).unwrap_or(0)]).eq_ignore_ascii_case(root) {
        return Err(No::NoBin);
    }
    if bins.as_ref().is_none_or(|b| b.0 != root) {
        let bin = read_bin(root)?;
        bin.takes(0)?;
        let used = if run.is_none() { read_used(root)? } else { 0 };
        *bins = Some((root.to_string(), Bin { used, ..bin }, read_own()?));
    }
    let Some((_, bin, own)) = bins else { return Err(No::BinUnknown) };
    own_takes(own, &seen.path, 0)?;
    if seen.attrs & IN_THE_CLOUD != 0 {
        return Err(No::Cloud);
    }
    let (files, size, room, newest) = count(&seen)?;
    // (somebody saved it again, or put something into the folder: what was decided was about something else)
    if !seen.names && asked.was.is_some_and(|w| !w.is(files, size, newest)) {
        return Err(No::Changed);
    }
    let used = run.as_mut().map_or(Ok(bin.used), |r| r.used(root, bin.max, room))?;
    Bin { used, ..*bin }.takes(room)?;
    own_takes(own, &seen.path, room)?;
    let main = if dir { main_folders_in(&seen.path) } else { Vec::new() };
    Ok(Checked { path: seen.path, id: seen.id, dir, size, files, room, newest, main })
}

/// [`check_asked`] for each of several entries, and whether the bin has room for all of them together: else the last ones would push
/// out the first. All or none: with the first that cannot go, its place in the list and why.
/// `before`: what still goes there before them, with what it takes, on whatever drive: that has its room first.
pub fn check_all(files: &[Asked], before: &[(PathBuf, u64)]) -> Result<Vec<Checked>, (usize, No)> {
    check_all_by(files, before, None)
}

/// Whether the drive's letter is the same.
fn is_on(p: &Path, root: &str) -> bool {
    p.to_str().and_then(|p| p.get(..3)).is_some_and(|d| d.eq_ignore_ascii_case(root))
}

/// Whether the bins still have room for all of these together. Only that: whatever else speaks against one of them is found right before
/// it is moved. Not on the interface thread.
pub fn fits(list: &[(&Path, u64)]) -> Result<(), No> {
    let mut roots: Vec<String> = Vec::new();
    for (p, _) in list {
        if let Some(root) = p.to_str().and_then(|p| p.get(..3)).filter(|d| d.ends_with(r":\") && !roots.iter().any(|r| r.eq_ignore_ascii_case(d))) {
            roots.push(root.to_string());
        }
    }
    let Ok(own) = read_own() else { return Ok(()) };
    for root in roots {
        let Ok(bin) = read_bin(&root).and_then(|b| Ok(Bin { used: read_used(&root)?, ..b })) else { continue };
        let there: Vec<_> = list.iter().filter(|x| is_on(x.0, &root)).copied().collect();
        match all_take(&bin, &own, &there) {
            Err(no @ No::Together { .. }) => return Err(no),
            _ => {}
        }
    }
    Ok(())
}

fn check_all_by(files: &[Asked], before: &[(PathBuf, u64)], mut run: Option<&mut Run>) -> Result<Vec<Checked>, (usize, No)> {
    let mut bins = None;
    let list = files.iter().enumerate().map(|(i, a)| check_by(a, &mut bins, run.as_deref_mut()).map_err(|no| (i, no))).collect::<Result<Vec<_>, _>>()?;
    if let Some((root, bin, own)) = &bins {
        let before = before.iter().filter(|b| is_on(&b.0, root)).map(|b| (b.0.as_path(), b.1));
        let list: Vec<_> = list.iter().map(|c| (c.path.as_path(), c.room)).chain(before).collect();
        let all = list.iter().fold(0u64, |a, x| a.saturating_add(x.1));
        let used = run.map_or(Ok(bin.used), |r| r.used(root, bin.max, all)).map_err(|no| (0, no))?;
        all_take(&Bin { used, ..*bin }, own, &list).map_err(|no| (0, no))?;
    }
    Ok(list)
}

/// Whether this very entry still lies there as the scan saw it, not empty. Without an id nobody knows.
pub fn is_there(a: &Asked) -> bool {
    let Some(seen) = see(&a.path).ok().filter(|s| Some(s.id) == a.id && !s.link && s.dir == a.dir) else { return false };
    if !seen.dir {
        return seen.size > 0 && (seen.names || a.was.is_none_or(|w| w.is(1, seen.size, seen.written)));
    }
    inside(&seen.path).is_ok_and(|(files, size, newest)| size > 0 && a.was.is_none_or(|w| w.is(files, size, newest)))
}

// ---- the engine

/// What Windows' engine says to its sink before a delete: this goes to the bin (`TSF_DELETE_RECYCLE_IF_POSSIBLE`).
const WILL_BE_RECYCLED: u32 = 0x80;

/// No questions, none answered with "yes, for good" that is not ended by the sink, nothing that merely belongs to it (Windows takes
/// `page_files` for a part of `page.htm`, and moves it without a word to the sink: only the flag keeps it out, seen in the tests), and an end at the first failure instead of going on without that item.
const HOW: u32 = FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0 | FOF_NO_CONNECTED_ELEMENTS.0 | FOFX_RECYCLEONDELETE.0 | FOFX_ADDUNDORECORD.0 | FOFX_EARLYFAILURE.0;

/// What is said of the files of one go, by their places in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// It is about to go: may it?
    Before(usize),
    /// It was seen in the bin.
    Went(usize),
}

/// `Err(None)`: not now, and nothing is wrong with it.
pub type Answer = Result<(), Option<No>>;

#[derive(Debug, Default)]
struct Heard {
    for_good: bool,
    other: bool,
    /// Another item came to lie there since the check.
    changed: bool,
    failed: Option<i32>,
    /// Something was moved.
    moved: bool,
    /// What the engine gave for each item. (Several numbers are no error and no "done" either: ignored, not handled.)
    codes: Vec<i32>,
    /// The very item that was asked for was seen in the bin.
    kept: bool,
    /// It was not to go, or not now ([`Answer`]).
    refused: Option<Option<No>>,
}

/// How the place looks afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// The item is there with all that was in it.
    Whole,
    /// The item is there, and it cannot be said that nothing is missing.
    Touched,
    /// It is not there. (Something new may be: a program makes its folder again at once.)
    Gone,
}

impl Heard {
    /// Whether the engine may go on with a delete it announces. After one no there is no yes.
    fn allows(&mut self, flags: u32, asked_for: bool, same: bool) -> bool {
        self.for_good |= flags & WILL_BE_RECYCLED == 0;
        self.other |= !asked_for;
        self.changed |= !same;
        !(self.for_good || self.other || self.changed)
    }

    /// What it came to.
    fn verdict(&self, after: After, code: i32) -> Result<(), No> {
        match after {
            After::Gone if self.kept => Ok(()),
            After::Gone => Err(if self.changed && !self.moved { No::Changed } else { No::Unsure }),
            // (it was looked at right before, and stopped)
            After::Touched | After::Whole if self.changed && !self.moved && !self.other && !self.for_good => Err(No::Changed),
            After::Touched => Err(No::Partly),
            After::Whole if self.moved => Err(No::Partly),
            After::Whole if self.other => Err(No::Other),
            After::Whole if self.for_good => Err(No::ForGood),
            After::Whole => Err(No::Failed(self.failed.unwrap_or(if code < 0 { code } else { 0x8000_4005u32 as i32 }))),
        }
    }

    /// Nothing was said of it but, at most, that it has to wait.
    fn is_untouched(&self) -> bool {
        self.codes.is_empty() && !(self.for_good || self.other || self.changed || self.moved) || matches!(self.refused, Some(None))
    }

    /// The same for one of several: `None` when the engine did not get to it.
    fn outcome(&self, asked: &Checked, code: i32) -> Option<Result<(), No>> {
        let after = look_after(asked);
        // (something lies there: what it is by now is found when it is looked at again)
        if self.is_untouched() && (after != After::Gone || std::fs::symlink_metadata(literal(&asked.path)).is_ok()) {
            return None;
        }
        Some(match &self.refused {
            Some(Some(no)) if after != After::Gone => Err(no.clone()),
            _ => self.verdict(after, code),
        })
    }
}

fn look_after(asked: &Checked) -> After {
    match see(&asked.path) {
        Ok(s) if s.id == asked.id => match count(&s) {
            Ok(c) if c == (asked.files, asked.size, asked.room, asked.newest) => After::Whole,
            _ => After::Touched,
        },
        Ok(_) | Err(No::Changed) => After::Gone,
        Err(_) => After::Touched,
    }
}

fn is_same(p: &Path, asked: &Checked) -> bool {
    see(p).is_ok_and(|s| (s.id, s.dir, s.link) == (asked.id, asked.dir, false))
}

/// The same item, and for a file also as it was looked at: the last of many waits a little for its turn.
fn is_as_it_was(p: &Path, asked: &Checked) -> bool {
    is_same(p, asked) && (asked.dir || look_after(asked) == After::Whole)
}

/// Whether it cannot be opened to be deleted: another program has it open, or it is not allowed. (Where the folder allows it, the
/// engine can still take it.)
fn is_held(p: &Path) -> bool {
    let w = wide(literal(p));
    let h = unsafe { CreateFileW(w.as_ptr(), DELETE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, null_mut()) };
    if h != INVALID_HANDLE_VALUE {
        unsafe { CloseHandle(h) };
    }
    h == INVALID_HANDLE_VALUE
}

/// Whether a thing that was moved to the bin could lie there: right in an account's part of a drive's bin, under a name Windows gives.
pub fn is_a_place_in_a_bin(p: &Path) -> bool {
    #[cfg(test)]
    if let Some(a) = ASIDE.with_borrow(|a| a.clone()) {
        return p.parent().is_some_and(|d| low(d) == low(&a));
    }
    #[cfg(feature = "trial_bin")]
    return trial::bin().is_some_and(|b| p.parent().is_some_and(|d| low(d) == low(&b)));
    #[cfg(not(feature = "trial_bin"))]
    {
        let p = low(p);
        let parts: Vec<&str> = p.split('\\').collect();
        matches!(parts[..], [drive, "$recycle.bin", user, name] if drive.len() == 2 && user.starts_with("s-1-") && name.len() > 2 && name.starts_with("$r"))
    }
}

/// It is no longer in the bin: the one that stands for it in trials keeps count.
pub fn came_back(room: u64) {
    #[cfg(feature = "trial_bin")]
    trial::came_back(room);
    #[cfg(not(feature = "trial_bin"))]
    let _ = room;
}

/// Is it in the Recycle Bin of its drive, and the same item? (On one NTFS drive a move keeps the id.)
fn is_in_the_bin(p: &Path, asked: &Checked) -> bool {
    low(p).get(3..).is_some_and(|r| r.starts_with(r"$recycle.bin\")) && is_same(p, asked)
}

fn path_of(i: &Ref<IShellItem>) -> Option<PathBuf> {
    let p = unsafe { i.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as _)) };
    s.map(PathBuf::from)
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    heard: Arc<Mutex<Vec<Heard>>>,
    asked: Vec<Checked>,
    /// Their paths, as they are compared.
    paths: Vec<String>,
    ask: mpsc::Sender<Word>,
    #[cfg(test)]
    aside: Option<PathBuf>,
}

/// From the engine's thread to the one that waits for it.
enum Word {
    Ask(On, mpsc::Sender<Answer>),
    /// It was seen in the bin, there.
    Kept(usize, PathBuf),
    End,
}

impl Sink_Impl {
    fn heard(&self) -> std::sync::MutexGuard<'_, Vec<Heard>> {
        self.heard.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Which of them this is, or lies in.
    fn which(&self, p: Option<&PathBuf>) -> Option<usize> {
        let p = low(p?);
        self.paths.iter().position(|a| within(&p, a))
    }

    fn ask(&self, on: On) -> Answer {
        let (to, answer) = mpsc::channel();
        // (nobody there to answer: no)
        self.ask.send(Word::Ask(on, to)).map_err(|_| None)?;
        answer.recv().unwrap_or(Err(None))
    }

    fn before(&self, flags: u32, item: Ref<IShellItem>) -> windows_core::Result<()> {
        // CANCELLED, not a plain failure: after one the engine tries the same item again, announced as recycled, and deletes it for
        // good (measured in rustyfiles, issue 3806)
        let no = || Err(ERROR_CANCELLED.to_hresult().into());
        let at = path_of(&item);
        let which = self.which(at.as_ref());
        // (what belongs to none of several is no fault of one of them: all of them are looked at again, alone)
        let Some(i) = which.or((self.asked.len() == 1).then_some(0)) else { return no() };
        let asked = &self.asked[i];
        // (looked at here, a moment before the move: counting a large folder takes long, and it could have been exchanged)
        let same = at.as_ref().is_none_or(|p| low(p) != self.paths[i] || is_as_it_was(p, asked));
        if !self.heard()[i].allows(flags, which.is_some(), same) {
            return no();
        }
        // (a test that goes wrong ends here, and not in the user's bin: only those that are asked for by name and with this get there)
        #[cfg(test)]
        if self.aside.is_none() && std::env::var_os("RUSTYTREE_REAL_BIN").is_none() {
            return no();
        }
        match self.ask(On::Before(i)) {
            Ok(()) => Ok(()),
            Err(why) => {
                self.heard()[i].refused = Some(why);
                no()
            }
        }
    }

    fn after(&self, item: Ref<IShellItem>, hr: HRESULT, kept: Ref<IShellItem>) {
        let Some(i) = self.which(path_of(&item).as_ref()).or((self.asked.len() == 1).then_some(0)) else { return };
        let at = path_of(&kept);
        let kept = hr.is_ok() && at.as_ref().is_some_and(|p| self.is_kept(p, &self.asked[i]));
        {
            let h = &mut self.heard()[i];
            if hr.is_err() {
                h.failed.get_or_insert(hr.0);
            }
            // (done, or a place in the bin named; what is missing without either is found by counting anew)
            h.moved |= hr.0 == 0 || hr.is_ok() && at.is_some();
            h.codes.push(hr.0);
            h.kept |= kept;
        }
        if let Some(at) = at.filter(|_| kept) {
            _ = self.ask.send(Word::Kept(i, at));
            _ = self.ask(On::Went(i));
        }
    }

    fn is_kept(&self, p: &Path, asked: &Checked) -> bool {
        #[cfg(test)]
        if let Some(a) = &self.aside {
            return within(&low(p), &low(a)) && is_same(p, asked);
        }
        is_in_the_bin(p, asked)
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> windows_core::Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> windows_core::Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    #[cfg(not(test))]
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    #[cfg(not(test))]
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    // (in the tests a folder stands for the bin, and Windows says the same words of a move)
    #[cfg(test)]
    fn PreMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { self.before(WILL_BE_RECYCLED, item) }
    #[cfg(test)]
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, kept: Ref<IShellItem>) -> windows_core::Result<()> {
        self.after(item, hr, kept);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> windows_core::Result<()> { self.before(flags, item) }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, hr: HRESULT, kept: Ref<IShellItem>) -> windows_core::Result<()> {
        self.after(item, hr, kept);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows_core::Result<()> { Ok(()) }
    fn ResetTimer(&self) -> windows_core::Result<()> { Ok(()) }
    fn PauseTimer(&self) -> windows_core::Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> windows_core::Result<()> { Ok(()) }
}

/// Told where in the bin one of a list was seen, as soon as it was.
type Kept<'a> = &'a mut dyn FnMut(usize, &Path);

/// Hands a checked item to Windows' engine and looks what came of it.
fn send(asked: &Checked, kept: Kept) -> Result<(), No> {
    if !is_same(&asked.path, asked) {
        return Err(No::Changed);
    }
    let (heard, code) = engine(std::slice::from_ref(asked), HOW, &mut |_| Ok(()), kept);
    heard[0].verdict(look_after(asked), code)
}

/// The same for several files at once. Each is looked at by itself afterwards: the engine's one number says nothing of a single one.
fn send_many(list: &[Checked], on: &mut dyn FnMut(On) -> Answer, kept: Kept) -> Vec<Option<Result<(), No>>> {
    let (heard, code) = engine(list, HOW, on, kept);
    list.iter().zip(&heard).map(|(c, h)| h.outcome(c, code)).collect()
}

/// The engine, on a thread of its own (the shell wants one it can set up its way): what it said of each, and its error or 0.
fn engine(asked: &[Checked], how: u32, on: &mut dyn FnMut(On) -> Answer, kept: Kept) -> (Vec<Heard>, i32) {
    #[cfg(feature = "trial_bin")]
    return {
        let _ = how;
        (trial::engine(asked, on, kept), 0)
    };
    #[cfg(not(feature = "trial_bin"))]
    windows_engine(asked, how, on, kept)
}

#[cfg(test)]
thread_local! {
    /// The folder that stands for the bin in what this thread sends: Windows' own engine moves things there.
    pub static ASIDE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg_attr(feature = "trial_bin", allow(dead_code))]
fn windows_engine(asked: &[Checked], how: u32, on: &mut dyn FnMut(On) -> Answer, kept: Kept) -> (Vec<Heard>, i32) {
    /// Said also when the engine's thread breaks.
    struct End(mpsc::Sender<Word>);
    impl Drop for End {
        fn drop(&mut self) {
            _ = self.0.send(Word::End);
        }
    }
    #[cfg(test)]
    let aside = ASIDE.with_borrow(|a| a.clone());
    #[cfg(test)]
    assert!(aside.is_some() || asked.len() < 2, "no test puts a list into the real bin");
    let heard = Arc::new(Mutex::new(asked.iter().map(|_| Heard::default()).collect::<Vec<_>>()));
    let (h, asked, (ask, words)) = (heard.clone(), asked.to_vec(), mpsc::channel());
    let ran = std::thread::spawn(move || {
        let _end = End(ask.clone());
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let r = (|| -> windows_core::Result<()> {
            unsafe {
                let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                let item = |p: &Path| -> windows_core::Result<IShellItem> { SHCreateItemFromParsingName(PCWSTR(wide(p).as_ptr()), None) };
                #[cfg(test)]
                let how = if aside.is_some() { how & !(FOFX_ADDUNDORECORD.0 | FOFX_RECYCLEONDELETE.0 | FOF_ALLOWUNDO.0) } else { how };
                op.SetOperationFlags(FILEOPERATION_FLAGS(how))?;
                let paths: Vec<PathBuf> = asked.iter().map(|a| a.path.clone()).collect();
                #[cfg(test)]
                let to = aside.as_ref().map(|a| item(a)).transpose()?;
                let sink: IFileOperationProgressSink = Sink {
                    heard: h.clone(),
                    paths: paths.iter().map(|p| low(p)).collect(),
                    asked,
                    ask,
                    #[cfg(test)]
                    aside,
                }.into();
                let (mut any, mut failed) = (false, Ok(()));
                for (i, p) in paths.iter().enumerate() {
                    // (one that is gone by now does not keep the others)
                    match item(p) {
                        #[cfg(test)]
                        Ok(it) if to.is_some() => op.MoveItem(&it, to.as_ref(), None, &sink)?,
                        Ok(it) => op.DeleteItem(&it, &sink)?,
                        Err(e) => {
                            let h = &mut h.lock().unwrap_or_else(|e| e.into_inner())[i];
                            h.changed = std::fs::symlink_metadata(literal(p)).is_err();
                            h.failed = Some(e.code().0);
                            h.codes.push(e.code().0);
                            failed = Err(e);
                            continue;
                        }
                    }
                    any = true;
                }
                if any { op.PerformOperations() } else { failed }
            }
        })();
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        r.err().map_or(0, |e| e.code().0)
    });
    loop {
        match words.recv() {
            Ok(Word::Ask(what, answer)) => _ = answer.send(on(what)),
            Ok(Word::Kept(i, at)) => kept(i, &at),
            Ok(Word::End) | Err(_) => break,
        }
    }
    let ran = ran.join();
    let h = std::mem::take(&mut *heard.lock().unwrap_or_else(|e| e.into_inner()));
    (h, ran.unwrap_or(0x8000_4005u32 as i32))
}

// ---- for trials

/// A folder stands for the bin (`RUSTYTREE_TRIAL_BIN`, on the drive of what is moved): built with it, the program has no way to the real
/// one. Without that folder nothing is moved. `RUSTYTREE_TRIAL_DELAY` is how long Windows takes for one thing, in ms,
/// `RUSTYTREE_TRIAL_ROOM` the bin's limit in MB, and `RUSTYTREE_TRIAL_ITEMS` how many things are said to be in it from the start.
#[cfg(feature = "trial_bin")]
mod trial {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static ITEMS: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);

    fn number(name: &str) -> Option<u64> {
        std::env::var(name).ok()?.trim().parse().ok()
    }

    pub fn limit() -> Option<u64> {
        Some(number("RUSTYTREE_TRIAL_ROOM").unwrap_or(100 << 10) << 20)
    }

    /// As long as Windows takes for it.
    pub fn used() -> u64 {
        std::thread::sleep(Duration::from_micros(80 * held().items));
        BYTES.load(SeqCst)
    }

    pub fn held() -> Held {
        Held { items: ITEMS.load(SeqCst) + number("RUSTYTREE_TRIAL_ITEMS").unwrap_or(0), size: BYTES.load(SeqCst) }
    }

    pub fn bin() -> Option<PathBuf> {
        std::env::var_os("RUSTYTREE_TRIAL_BIN").map(PathBuf::from).filter(|b| b.is_dir())
    }

    /// (what an earlier start of the program put there was never counted)
    pub fn came_back(room: u64) {
        for (n, by) in [(&ITEMS, 1), (&BYTES, room)] {
            _ = n.try_update(SeqCst, SeqCst, |n| Some(n.saturating_sub(by)));
        }
    }

    /// Like Windows' engine it takes its time to get ready, then little for each, and the first no ends it.
    pub fn engine(list: &[Checked], on: &mut dyn FnMut(On) -> Answer, kept: Kept) -> Vec<Heard> {
        let delay = Duration::from_millis(number("RUSTYTREE_TRIAL_DELAY").unwrap_or(80));
        std::thread::sleep(delay);
        let mut all: Vec<Heard> = list.iter().map(|_| Heard::default()).collect();
        for (i, asked) in list.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(delay / 40);
            }
            all[i] = match on(On::Before(i)) {
                Ok(()) => one(asked, &mut |at| kept(i, at)),
                Err(why) => Heard { refused: Some(why), codes: vec![ERROR_CANCELLED.to_hresult().0], ..Default::default() },
            };
            if !all[i].kept {
                break;
            }
            _ = on(On::Went(i));
        }
        all
    }

    fn one(asked: &Checked, kept: &mut dyn FnMut(&Path)) -> Heard {
        let failed = |code: u32| Heard { failed: Some(code as i32), codes: vec![code as i32], ..Default::default() };
        let Some(bin) = bin() else { return failed(0x8007_0005) };
        if !is_as_it_was(&asked.path, asked) {
            return Heard { changed: true, ..Default::default() };
        }
        let n = ITEMS.fetch_add(1, SeqCst);
        let to = bin.join(format!("{}-{n:06} {}", std::process::id(), asked.path.file_name().unwrap_or_default().to_string_lossy()));
        if let Err(e) = std::fs::rename(literal(&asked.path), literal(&to)) {
            ITEMS.fetch_sub(1, SeqCst);
            return failed(0x8007_0000 | e.raw_os_error().unwrap_or(5) as u32);
        }
        BYTES.fetch_add(asked.room, SeqCst);
        let is_there = is_same(&to, asked);
        if is_there {
            kept(&to);
        }
        Heard { moved: true, kept: is_there, codes: vec![0], ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{Options, Scan};
    use std::fs;

    #[test]
    fn what_a_browser_fetched_is_known_by_its_folder() {
        let at = [r"d:\from the net".to_string()];
        let is = |p: &str| is_in_downloads(Path::new(p), &at, "pobrane");
        assert_eq!([r"C:\Users\x\Downloads\a.zip", r"E:\old pc\DOWNLOADS\b\a.zip", r"D:\From the net\a.zip", r"D:\Pobrane\a.zip"].map(is), [true; 4]);
        // (a file with that name, and a folder that only begins like it)
        assert_eq!([r"C:\work\downloads", r"C:\work\Downloads list\a.zip", r"D:\From the nets\a.zip"].map(is), [false; 3]);
        assert!(!is_in_downloads(Path::new(r"C:\a\b.zip"), &[], ""));
    }

    /// A folder of the tests' own, beside the build.
    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Temp {
            let t = std::path::absolute(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bin-tests")).unwrap().join(format!("{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(literal(&t));
            fs::create_dir_all(&t).unwrap();
            Temp(t)
        }
        fn file(&self, name: &str, text: &str) -> PathBuf {
            let p = self.0.join(name);
            fs::write(literal(&p), text).unwrap();
            p
        }
        /// What a scan knows of an entry: its id, and whether it is a folder.
        fn scanned(&self, p: &Path) -> (Option<FileId>, bool) {
            let t = Scan::start(&self.0, Options::default()).wait().unwrap().0;
            let n = t.find(p).unwrap_or_else(|| panic!("{p:?} is not in the tree"));
            (t.file_id(n), t.is_dir(n))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(literal(&self.0));
        }
    }

    /// Windows' engine with a single item.
    fn engine_of_one(c: &Checked, how: u32) -> (Heard, i32) {
        let (mut h, code) = engine(std::slice::from_ref(c), how, &mut |_| Ok(()), &mut |_, _| {});
        (h.remove(0), code)
    }

    /// Whether this computer has a bin to try (a build server may have none).
    fn no_bin_here(no: &No) -> bool {
        let none = matches!(no, No::NoBin | No::BinOff | No::BinUnknown | No::BinFull { .. });
        if none {
            eprintln!("no bin to try here: {no:?}");
        }
        none
    }

    #[test]
    fn the_bin_takes_only_what_it_can_keep() {
        const GB: u64 = 1 << 30;
        let bin = Bin { off: false, max: 100 * GB, used: 0 };
        assert_eq!(bin.takes(90 * GB), Ok(()));
        // (the report: 93.8 GB, a bin of about 95 GB, deleted for good)
        assert!(matches!(Bin { max: 95 * GB, ..bin }.takes(93 * GB), Err(No::TooLarge { .. })));
        assert!(matches!(bin.takes(100 * GB), Err(No::TooLarge { .. })));
        assert!(matches!(Bin { used: 80 * GB, ..bin }.takes(20 * GB), Err(No::BinFull { .. })));
        assert_eq!(Bin { off: true, ..bin }.takes(1), Err(No::BinOff));
        assert!(Bin { max: 0, ..bin }.takes(1).is_err());
        assert_eq!((usual_limit(40 * GB), usual_limit(1040 * GB)), (4 * GB, 54 * GB));
        // an old setting of the drive does not lift what a policy says, nor the other way round
        assert_eq!((limit(Some(50 * GB), Some(20 * GB), 1000 * GB), limit(Some(5 * GB), Some(20 * GB), 1000 * GB)), (20 * GB, 5 * GB));
        assert_eq!((limit(None, Some(GB), 40 * GB), limit(None, None, 40 * GB)), (GB, 4 * GB));
    }

    #[test]
    fn the_bin_is_asked_seldom_while_many_go_and_always_near_its_limit() {
        let (mut run, asked) = (Run::default(), std::cell::Cell::new(0));
        let ask = |used: u64| { let asked = &asked; move |_: &str| { asked.set(asked.get() + 1); Ok(used) } };
        let max = 1000;
        assert_eq!((run.used_by(r"D:\", max, 10, ask(100)), asked.get()), (Ok(100), 1));
        // what went is added, not asked for; what goes to another drive counts there
        run.sent(Path::new(r"D:\a"), 10);
        run.sent(Path::new(r"C:\a"), 500);
        assert_eq!((run.used_by(r"D:\", max, 10, ask(0)), asked.get()), (Ok(110), 1));
        assert_eq!((run.used_by(r"C:\", max, 10, ask(7)), asked.get()), (Ok(7), 2));
        assert_eq!((run.used_by(r"D:\", max, 10, ask(0)), asked.get()), (Ok(110), 2));
        // one that would come near the limit, by what is reckoned here, is asked about first, each time
        assert_eq!((run.used_by(r"D:\", max, 800, ask(110)), asked.get()), (Ok(110), 3));
        run.sent(Path::new(r"d:\b"), 791);
        assert_eq!((run.used_by(r"D:\", max, 1, ask(901)), run.used_by(r"D:\", max, 1, ask(901)), asked.get()), (Ok(901), Ok(901), 5));
        // after some seconds Windows is asked in any case: another program may have filled it
        let (now, sec) = (Instant::now(), Duration::from_secs);
        let f = Fill { used: 100, at: now, took: Duration::ZERO, ours: 50 };
        assert_eq!([0, 1, 2].map(|s| f.still(max, 1, now + sec(s))), [Some(150), Some(150), None]);
        // a question that takes long is asked less often, but never less than every 15 seconds
        let slow = |ms| Fill { took: Duration::from_millis(ms), ..f };
        assert_eq!([slow(400).still(max, 1, now + sec(3)), slow(400).still(max, 1, now + sec(4)), slow(9000).still(max, 1, now + sec(15))], [Some(150), None, None]);
        // no answer: nothing is known any more, and nothing goes
        assert_eq!((run.used_by(r"C:\", max, 990, |_| Err(No::BinUnknown)), run.fills.iter().any(|f| f.0 == r"C:\")), (Err(No::BinUnknown), false));
    }

    /// Where the time of a move goes. Nothing goes to the bin: the engine is given everything and never told to begin, and what it does
    /// perform is a move from one of the test's folders to another.
    #[test]
    #[ignore = "measures, for a person to read"]
    fn how_long_the_parts_of_a_move_take() {
        let t = Temp::new("parts");
        let files: Vec<PathBuf> = (0..200).map(|i| t.file(&format!("f{i:03}.bin"), "some text")).collect();
        let to = t.0.join("to");
        fs::create_dir_all(&to).unwrap();
        let root = files[0].to_string_lossy()[..3].to_string();
        let _ = (kept(&files[0]), main_folders_in(&files[0]));
        let time = |name: &str, n: usize, f: &mut dyn FnMut(usize)| {
            let at = Instant::now();
            (0..n).for_each(|i| f(i));
            println!("{name:<60} {:>8.2} ms", at.elapsed().as_secs_f64() * 1000. / n as f64);
        };
        println!("each, on {root} with {:?} in the bin", held(Some(Path::new(&root))));
        time("how much is in the bin", 10, &mut |_| { read_used(&root).unwrap(); });
        time("the bin's settings (registry)", 200, &mut |_| { read_bin(&root).unwrap(); });
        time("the settings of the user's own folders (registry)", 200, &mut |_| { read_own().unwrap(); });
        time("which file it is (see)", 200, &mut |i| { see(&files[i]).unwrap(); });
        time("which file it is, and its size (see, count)", 200, &mut |i| { count(&see(&files[i]).unwrap()).unwrap(); });
        time("the version that stays (is_there)", 200, &mut |i| { is_there(&Asked { path: files[i].clone(), id: None, dir: false, was: None }); });
        let id = |p: &Path| Some(see(p).unwrap().id);
        let mut run = Run::default();
        time("a whole check, the bin asked every time", 10, &mut |i| { check(&files[i], id(&files[i]), false).unwrap(); });
        time("a whole check, the bin remembered", 200, &mut |i| { check_by(&Asked { path: files[i].clone(), id: id(&files[i]), dir: false, was: None }, &mut None, Some(&mut run)).unwrap(); });
        let on_a_thread = |f: &(dyn Fn(&IFileOperation) -> windows_core::Result<()> + Sync), n: usize| std::thread::scope(|s| s.spawn(|| unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            for _ in 0..n {
                let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
                op.SetOperationFlags(FILEOPERATION_FLAGS(HOW & !FOFX_RECYCLEONDELETE.0)).unwrap();
                f(&op).unwrap();
            }
            if com.is_ok() { CoUninitialize() }
        }).join().unwrap());
        let item = |p: &Path| -> windows_core::Result<IShellItem> { let w = wide(p); unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) } };
        time("a thread with COM, nothing else", 50, &mut |_| on_a_thread(&|_| Ok(()), 0));
        time("a thread with COM and the engine made", 50, &mut |_| on_a_thread(&|_| Ok(()), 1));
        time("  and the file named to it", 50, &mut |i| on_a_thread(&|_| item(&files[i]).map(|_| ()), 1));
        time("the engine made, on a thread that stays", 1, &mut |_| on_a_thread(&|_| Ok(()), 100));
        println!("  (that is for 100)");
        let folder = item(&to);
        drop(folder);
        time("a thread, the engine, and one file moved to another folder", 50, &mut |i| on_a_thread(&|op| unsafe { op.MoveItem(&item(&files[i])?, &item(&to)?, None, None)?; op.PerformOperations() }, 1));
        let (stays, done) = (AtomicUsize::new(100), AtomicUsize::new(0));
        let one = |op: &IFileOperation, i: usize| unsafe { op.MoveItem(&item(&files[i])?, &item(&to)?, None, None)?; op.PerformOperations() };
        time("a thread that stays, an engine for each of 50 (all 50)", 1, &mut |_| on_a_thread(&|op| one(op, stays.fetch_add(1, SeqCst)), 50));
        std::thread::scope(|s| {
            // (COM is up on another thread meanwhile: what the engine has loaded stays loaded)
            s.spawn(|| unsafe {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                while done.load(SeqCst) == 0 { std::thread::sleep(Duration::from_millis(5)) }
                if com.is_ok() { CoUninitialize() }
            });
            time("a thread for each, COM up on another one meanwhile", 50, &mut |i| on_a_thread(&|op| one(op, 150 + i), 1));
            done.store(1, SeqCst);
        });
        time("one engine for 50 files (all 50)", 1, &mut |_| on_a_thread(&|op| unsafe {
            let to = item(&to)?;
            files[50..100].iter().try_for_each(|f| op.MoveItem(&item(f)?, &to, None, None))?;
            op.PerformOperations()
        }, 1));
        assert_eq!(fs::read_dir(&to).unwrap().count(), 200);
    }

    /// The same list on the bin that stands in for Windows' one, asked before every file as it was once, and as it is now.
    #[cfg(feature = "trial_bin")]
    #[test]
    #[ignore = "measures, for a person to read"]
    fn a_long_list_before_and_now() {
        let t = Temp::new("pace");
        let bin = t.0.join("bin");
        fs::create_dir_all(&bin).unwrap();
        // (only this test runs, by its name)
        unsafe { std::env::set_var("RUSTYTREE_TRIAL_BIN", &bin) };
        let move_all = |name: &str, once: bool| {
            let files: Vec<PathBuf> = (0..200).map(|i| t.file(&format!("{name}{i:03}.bin"), "some text")).collect();
            let list: Vec<Checked> = files.iter().map(|f| check(f, Some(see(f).unwrap().id), false).unwrap()).collect();
            let (at, mut run) = (Instant::now(), Run::default());
            for c in &list {
                if !once {
                    run = Run::default();
                }
                run.recycle(c).unwrap();
            }
            println!("{name:<8} {:>6.1} ms each, {:>5.2} a second, {} in the bin at the end", at.elapsed().as_secs_f64() * 5., 200. / at.elapsed().as_secs_f64(), trial::held().items);
        };
        move_all("before", false);
        move_all("now", true);
    }

    #[test]
    fn the_bin_is_emptied_only_as_it_was_asked_about() {
        use std::cell::Cell;
        let of = |items| Held { items, size: items * 10 };
        let go = |admin, before: Option<Held>, after: u64, code| {
            let (now, called) = (Cell::new(before), Cell::new(false));
            let r = empty_by(admin, of(3), || now.get(), || {
                called.set(true);
                now.set(Some(of(after)));
                code
            });
            (r, called.get())
        };
        assert_eq!(go(false, Some(of(3)), 0, 0), (Ok(()), true));
        // the window with administrator rights empties nothing, and nothing goes that nobody saw
        assert_eq!(go(true, Some(of(3)), 0, 0), (Err(Full::Admin), false));
        assert_eq!(go(false, Some(of(4)), 0, 0), (Err(Full::Other(of(4))), false));
        assert!(!go(false, None, 0, 0).1);
        assert_eq!(go(false, Some(of(0)), 0, 0), (Ok(()), false));
        // what stayed is said, whatever Windows answers
        assert!(matches!(go(false, Some(of(3)), 1, 0), (Err(Full::Failed(_)), true)));
        assert_eq!(go(false, Some(of(3)), 3, -5), (Err(Full::Failed(-5)), true));
    }

    #[test]
    fn a_folder_s_own_smaller_limit_counts() {
        const MB: u64 = 1 << 20;
        let own = |folder: &str, off, max| Own { folder: folder.into(), off, max };
        let l = [own(r"c:\users\anna\downloads", false, Some(204 * MB)), own(r"c:\users\anna\music", true, None), own(r"c:\users\anna\videos", false, None)];
        let at = |p: &str, size| own_takes(&l, Path::new(p), size);
        assert!(matches!(at(r"C:\Users\Anna\Downloads\a.iso", 300 * MB), Err(No::OwnLimit { .. })));
        assert_eq!((at(r"C:\Users\Anna\Downloads\a.iso", 100 * MB), at(r"C:\Users\Anna\Downloads2\a.iso", 300 * MB)), (Ok(()), Ok(())));
        assert_eq!((at(r"C:\Users\Anna\Music\a.mp3", 0), at(r"C:\Users\Anna\Videos\a.mp4", 300 * MB)), (Err(No::BinOff), Ok(())));
        // the key's names: Downloads
        let g = guid("{374DE290-123F-4565-9164-39C4925E467B}").unwrap();
        assert_eq!((g.data1, g.data2, g.data4[7]), (0x374D_E290, 0x123F, 0x7B));
        assert!(guid("374DE290").is_none() && guid("{x}").is_none() && known_folder(&g).is_some());
        assert!(read_own().is_ok());
    }

    #[test]
    fn a_name_the_shell_reads_differently_is_refused() {
        for p in [r"C:\x\foo.", r"C:\x\foo ", r"C:\x\a.\b.txt", r"C:\x\*", r"C:\x\a?b", r"C:\x\nul", r"C:\x\NUL.txt", r"C:\x\com1.log", r"C:\x\aux .c", r"C:\x\LPT³", r"C:\x\..\y"] {
            assert!(odd_name(Path::new(p)), "{p}");
        }
        for p in [r"C:\x\foo", r"C:\x\.git", r"C:\x\ a", r"C:\x\nullable.txt", r"C:\x\com10", r"C:\x\Zażółć.txt", r"C:\x\console", r"C:\x\[1]~$a"] {
            assert!(!odd_name(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn beside_a_twin_with_a_dot_nothing_is_deleted() {
        let t = Temp::new("twins");
        let (dot, plain) = (t.file("foo.", "with a dot"), t.file("foo", "without"));
        let (id, dir) = t.scanned(&dot);
        assert!(id.is_some());
        assert_eq!(check(&dot, id, dir), Err(No::Name));
        assert!(literal(&dot).exists() && literal(&plain).exists());
    }

    /// Two folders a dot apart. The shell takes the first for the second: each is scanned as itself, and only the plain one can go.
    #[test]
    fn a_folder_with_a_dot_at_its_end_is_not_taken_for_its_neighbour() {
        let t = Temp::new("studio");
        let (dot, plain) = (t.0.join("Studio Inc."), t.0.join("Studio Inc"));
        for (d, text) in [(&dot, "of the one with a dot"), (&plain, "the neighbour's")] {
            fs::create_dir(literal(d)).unwrap();
            fs::write(literal(&d.join("a.txt")), text).unwrap();
        }
        let tree = Scan::start(&t.0, Options::default()).wait().unwrap().0;
        let all = tree.totals();
        let size = |p: &Path| tree.total(tree.find(p).unwrap(), &all).size;
        assert_eq!((size(&dot), size(&plain)), (21, 15));
        // the folder, and a file in it, are refused by their name
        for (p, dir) in [(dot.clone(), true), (dot.join("a.txt"), false)] {
            let id = tree.file_id(tree.find(&p).unwrap());
            assert!(id.is_some());
            assert_eq!(check(&p, id, dir), Err(No::Name), "{p:?}");
        }
        // the neighbour is itself, with its own size
        match check(&plain, tree.file_id(tree.find(&plain).unwrap()), true) {
            Err(no) if no_bin_here(&no) => {}
            r => assert_eq!(r.map(|c| (c.size, c.path.file_name().map(|n| n.to_owned()))), Ok((15, Some("Studio Inc".into())))),
        }
        // and the id of the one with a dot does not pass for the neighbour
        assert!(matches!(check(&plain, tree.file_id(tree.find(&dot).unwrap()), true), Err(No::Changed)));
        // scanned alone it is that one too
        assert_eq!(Scan::start(&dot, Options::default()).wait().unwrap().0.totals().root().size, 21);
        assert_eq!(fs::read_to_string(literal(&dot.join("a.txt"))).unwrap(), "of the one with a dot");
    }

    fn places() -> Places {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        Places {
            whole: v(&[r"c:\windows", r"c:\program files", r"c:\program files (x86)", r"c:\programdata"]),
            only: v(&[r"c:\users\anna", r"c:\users\anna\appdata\roaming", r"c:\users\anna\appdata\local", r"d:\tools\rustytree\rustytree.exe"]),
            users: v(&[r"c:\users", r"e:\accounts"]),
            me: v(&[r"c:\users\anna", r"e:\accounts\anna"]),
            public: v(&[r"c:\users\public"]),
        }
    }

    #[test]
    fn a_main_folder_is_known_by_its_place_and_not_by_its_name() {
        // (Documents were moved to another drive)
        let all: Vec<_> = [(r"c:\users\anna\desktop", "Desktop"), (r"d:\papers\my documents", "My Documents"), (r"d:\papers\onedrive", "OneDrive"), (r"d:\papers\onedrive\pictures", "Pictures")].map(|(p, n)| (p.to_string(), n.to_string())).into();
        let of = |p: &str| whole_in(&all, Path::new(p));
        assert_eq!([of(r"C:\Users\Anna\Desktop"), of(r"D:\Papers\My Documents\"), of(r"D:\Papers\OneDrive")], [["Desktop"], ["My Documents"], ["OneDrive"]]);
        assert_eq!(of(r"D:\Papers"), ["My Documents", "OneDrive", "Pictures"]);
        // only something in one of them, or a folder that is only called like that
        for p in [r"C:\Users\Anna\Desktop\old", r"H:\Backup\Desktop", r"C:\Users\Anna\Desktop 2", r"D:\Paper"] {
            assert!(of(p).is_empty(), "{p}");
        }
        // Windows says where they are
        assert!(!main_folders().is_empty() && main_folders().iter().all(|m| m.0.len() > 3 && !m.1.is_empty()));
    }

    #[test]
    fn what_windows_and_the_account_need_stays() {
        let l = places();
        for p in [
            r"C:\", "C:", r"D:\", r"C:\Windows", r"c:\windows\System32", r"\\?\C:\Windows\System32\drivers\etc\hosts", r"C:\Program Files", r"C:\Program Files\Common Files", r"C:\Program Files (x86)\x\y.dll",
            r"C:\ProgramData\Microsoft", r"C:\Users", r"C:\Users\Anna\", r"C:\Users\Anna\AppData", r"C:\Users\Anna\AppData\Local", r"C:\Users\anna\NTUSER.DAT", r"C:\Users\Tom", r"C:\Users\Tom\Desktop\a.txt", r"C:\Users\Public",
            r"D:\Tools", r"D:\Tools\RustyTree", r"D:\Tools\RustyTree\rustytree.exe", r"D:\$RECYCLE.BIN\S-1-5", r"D:\System Volume Information", r"C:\Recovery", r"C:\pagefile.sys", r"C:\Boot\BCD",
            // the accounts' folder is a link to another drive, and that one is scanned
            r"E:\Accounts", r"E:\Accounts\Tom\Desktop\a.txt", r"E:\Accounts\Anna",
        ] {
            assert!(l.keep(Path::new(p)), "{p}");
        }
        for p in [
            r"C:\Windows.old", r"C:\Windows Kits", r"C:\Users\Anna\Downloads", r"C:\Users\Anna\AppData\Local\Temp\x", r"C:\Users\Public\Documents\a.txt", r"D:\Games", r"D:\Boot", r"D:\Tools\other", r"D:\Users\x", r"C:\Program Files Backup", r"E:\Accounts\Anna\Downloads\a.iso",
        ] {
            assert!(!l.keep(Path::new(p)), "{p}");
        }
        // (not knowing is no yes)
        assert!(l.known() && !Places { users: Vec::new(), ..places() }.known());
    }

    #[test]
    fn started_through_a_link_the_real_folder_is_its_own_too() {
        // (a junction needs no rights; the link is `current`, as rustyfiles makes it)
        let t = Temp::new("steady");
        let dir = t.0.join(r"rustyfiles-addons\rustytree");
        fs::create_dir_all(dir.join("0.2.0")).unwrap();
        fs::write(dir.join(r"0.2.0\rustytree.exe"), "x").unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(dir.join("current")).arg(dir.join("0.2.0")).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        let own = own_folders(&both_names(low(&dir.join(r"current\rustytree.exe"))).collect::<Vec<_>>());
        assert_eq!(own, [low(&dir.join("current")), low(&see(&dir.join("0.2.0")).unwrap().path)]);
        assert!(own_folders(&[r"c:\users\x\downloads\rustytree.exe".into()]).is_empty());
    }

    /// `%TEMP%` of an account with a long name reads `C:\Users\RUNNER~1\…`: opened that way, all the user's files were taken for another
    /// account's, and no two of them were ever shown as the same.
    #[test]
    fn a_folder_opened_by_its_short_name_is_the_same_folder() {
        // (as `C:\Users`: a name of eight letters at most has no other)
        let users = std::env::temp_dir().join(format!("rt{:06}", std::process::id() % 1_000_000));
        let (mine, other) = (users.join("somebody with a long name"), users.join("somebody else with one"));
        fs::create_dir_all(&mine).unwrap();
        fs::create_dir_all(&other).unwrap();
        let both = |p: &Path| both_names(low(p)).collect::<Vec<_>>();
        let places = Places { users: both(&users), me: both(&mine), whole: vec![r"c:\windows".into()], ..Default::default() };
        let short = |p: &Path| short_name(&low(p)).unwrap_or_else(|| low(p));
        // (a drive can be set to make no short names; on the usual C: there are some, and then this is the case that went wrong)
        for p in [low(&mine), short(&mine)] {
            assert!(!places.keep(Path::new(&p).join("a.txt").as_path()), "{p}");
            assert!(places.keep(Path::new(&p)), "{p}: the account's folder itself");
        }
        for p in [low(&other), short(&other)] {
            assert!(places.keep(Path::new(&p).join("a.txt").as_path()), "{p}");
        }
        fs::remove_dir_all(&users).unwrap();
    }

    #[test]
    fn this_computer_s_own_folders_are_known() {
        let env = |k: &str| PathBuf::from(std::env::var_os(k).unwrap());
        let me = std::env::current_exe().unwrap();
        for p in [env("SystemRoot").join("System32"), env("ProgramFiles"), env("ProgramData"), env("USERPROFILE"), env("LOCALAPPDATA"), me.clone(), me.parent().unwrap().into()] {
            assert_eq!(kept(&p), Some(No::Vital), "{p:?}");
            assert_eq!(check(&p, None, true), Err(No::Vital), "{p:?}");
        }
        // the same folder by its short name, or by a drive's literal path, is no way around it
        if let Ok(s) = see(Path::new(r"C:\PROGRA~1")) {
            assert!(kept(&s.path).is_some(), "{:?}", s.path);
        }
    }

    #[test]
    fn another_item_in_its_place_is_noticed() {
        let t = Temp::new("changed");
        let f = t.file("a.txt", "the scanned one");
        let d = t.0.join("folder");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("in.txt"), "1").unwrap();
        let (fid, did) = (t.scanned(&f).0, t.scanned(&d).0);
        let before = match check(&f, fid, false) {
            Err(no) if no_bin_here(&no) => return,
            r => r.unwrap(),
        };
        assert_eq!((before.size, before.files), (15, 1));
        let folder = check(&d, did, true).unwrap();
        assert_eq!((folder.size, folder.files), (1, 1));
        // a folder's file where the scan saw a folder, another file of the same name, one that is gone, one that is not known
        assert_eq!(check(&f, fid, true), Err(No::Changed));
        let aside = t.0.join("aside");
        fs::rename(&f, &aside).unwrap();
        assert_eq!(check(&f, fid, false), Err(No::Changed));
        t.file("a.txt", "the scanned one");
        assert_eq!(check(&f, fid, false), Err(No::Changed));
        assert_eq!(check(&f, None, false), Err(No::Unknown));
        // it grew after the question
        fs::write(d.join("more.txt"), "22").unwrap();
        let recycle_if = |on, admin, c: &Checked| Run::default().recycle_if(on, admin, c);
        match recycle_if(true, false, &folder) {
            Err(No::Grown(now)) => assert_eq!((now.size, now.files, now.id), (3, 2, folder.id)),
            r => panic!("{r:?}"),
        }
        // the switch and the administrator's window come before all else (and this holds whichever way the switch stands)
        assert_eq!((recycle_if(false, false, &folder), recycle_if(true, true, &folder)), (Err(No::Off), Err(No::Admin)));
        assert!(d.exists() && f.exists() && aside.exists());
    }

    /// Whoever decides by the list decides about what the scan saw.
    #[test]
    fn what_was_saved_again_since_the_scan_is_noticed() {
        let t = Temp::new("since");
        let (f, d, l) = (t.file("a_v02.mov", "second"), t.0.join("a_v03"), t.file("linked.txt", "one"));
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("1.exr"), "first").unwrap();
        fs::write(d.join(r"sub\2.exr"), "other").unwrap();
        fs::hard_link(&l, t.0.join("linked too.txt")).unwrap();
        let tree = rustytree_scan::Scan::start(&t.0, rustytree_scan::Options::default()).wait().unwrap().0;
        let of = |p: &Path| Asked::of(&tree, tree.find(p).unwrap());
        let (file, folder, linked) = (of(&f), of(&d), of(&l));
        assert_eq!((file.was.unwrap().files, folder.was.unwrap().files, folder.was.unwrap().size), (1, 2, Some(10)));
        // (where the bin takes nothing the question ends earlier: then only what stays is looked at)
        let bin = !matches!(check_asked(&file), Err(no) if no_bin_here(&no));
        let goes = |a: &Asked| if bin { check_asked(a).map(|_| ()) } else { Ok(()) };
        assert_eq!([goes(&file), goes(&folder), goes(&linked)], [Ok(()), Ok(()), Ok(())]);
        assert!(is_there(&file) && is_there(&folder) && is_there(&linked));
        // one more in the folder, older than the others
        let more = d.join("3.exr");
        fs::write(&more, "more").unwrap();
        fs::File::options().write(true).open(&more).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)).unwrap();
        assert!(!is_there(&folder));
        fs::remove_file(&more).unwrap();
        assert!(is_there(&folder));
        // of the same size, but written later
        let later = |p: &Path| fs::File::options().write(true).open(p).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        later(&f);
        later(&d.join(r"sub\2.exr"));
        assert!(!is_there(&file) && !is_there(&folder));
        if bin {
            assert_eq!([check_asked(&file).map(|_| ()), check_asked(&folder).map(|_| ())], [Err(No::Changed), Err(No::Changed)]);
            // (its id is the same)
            assert!(check(&f, file.id, false).is_ok());
        }
        fs::remove_dir_all(&d).unwrap();
        fs::create_dir(&d).unwrap();
        let empty = Asked { id: see(&d).ok().map(|s| s.id), was: None, ..folder };
        assert!(!is_there(&empty), "an empty folder is no version");
    }

    /// Each of them has room, all of them together have not: not one goes with the others.
    #[test]
    fn files_that_are_too_much_together_do_not_go_together() {
        let t = Temp::new("too-much");
        let files: Vec<PathBuf> = (0..3).map(|i| t.file(&format!("{i}.txt"), "some text")).collect();
        let mut run = Run::default();
        let mut list = Vec::new();
        for (i, f) in files.iter().enumerate() {
            match run.look_at_file(f, t.scanned(f).0, see(f).unwrap().id, 9, i == 0) {
                Some(c) => list.push(c),
                None => return eprintln!("no bin to try here"),
            }
        }
        let (root, _, own) = run.bins.take().unwrap();
        let mut try_with = |max: u64| {
            run.fills = vec![(root.clone(), Fill { used: 0, at: Instant::now(), took: Duration::ZERO, ours: 0 })];
            run.bins = Some((root.clone(), Bin { off: false, max, used: 0 }, own.clone()));
            run.fit(&list)
        };
        let room = list[0].room;
        assert_eq!(try_with(room * 10), Ok(()));
        assert_eq!((list.iter().try_for_each(|c| Bin { off: false, max: room * 2, used: 0 }.takes(c.room))), Ok(()));
        // (the bin is asked afresh near its limit, and holds something or nothing)
        assert!(matches!(try_with(room * 2), Err(No::Together { .. })));
        // without the settings read for them nothing is sent
        run.bins = None;
        assert!(run.recycle_many(&list, &mut |_| panic!("nothing goes")).is_empty() && files.iter().all(|f| f.exists()));
    }

    /// The case of the report: a file larger than the bin. It is sparse, takes no room, and never reaches Windows' engine.
    #[test]
    fn a_file_larger_than_the_bin_stays() {
        let t = Temp::new("large");
        let f = t.file("large.vhdx", "");
        let flagged = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&f).output().is_ok_and(|o| o.status.success());
        // (without the flag the length would be set aside for real)
        if !flagged {
            return eprintln!("no sparse files here, nothing tried");
        }
        fs::File::options().write(true).open(&f).unwrap().set_len(8 << 40).unwrap();
        let id = t.scanned(&f).0;
        match check(&f, id, false) {
            Err(no) if no_bin_here(&no) => {}
            r => assert!(matches!(r, Err(No::TooLarge { .. })), "{r:?}"),
        }
        assert!(f.exists());
    }

    #[test]
    fn the_engine_is_ended_when_it_goes_beyond_the_question() {
        let mut h = Heard::default();
        assert!(h.allows(0x80 | 2, true, true));
        assert!(!h.allows(2, true, true));
        // (and for all that comes after it, also when that is announced as recycled)
        assert!(!h.allows(0x80, true, true));
        assert_eq!(h.verdict(After::Whole, 0), Err(No::ForGood));
        let mut h = Heard::default();
        assert!(!h.allows(0x80, false, true) && h.verdict(After::Whole, 0) == Err(No::Other));
        assert!(!Heard::default().allows(0x80, true, false));
    }

    /// The report: 135 GB and 61 GB, a bin of 187 GB, and the first of the two was called too large.
    #[test]
    fn what_is_too_much_together_is_no_fault_of_the_first() {
        const GB: u64 = 1 << 30;
        let bin = Bin { off: false, max: 200 * GB, used: 0 };
        let (a, b) = (Path::new(r"D:\x\Footage"), Path::new(r"D:\down\Scenes"));
        assert!(bin.takes(135 * GB).is_ok() && bin.takes(61 * GB).is_ok());
        assert_eq!(all_take(&bin, &[], &[(a, 135 * GB), (b, 61 * GB)]), Err(No::Together { size: 196 * GB, room: 190 * GB }));
        assert_eq!(all_take(&bin, &[], &[(a, 129 * GB), (b, 61 * GB)]), Ok(()));
        assert_eq!(all_take(&Bin { used: 100 * GB, ..bin }, &[], &[(a, 60 * GB), (b, 61 * GB)]), Err(No::Together { size: 121 * GB, room: 90 * GB }));
        // a folder's own limit counts what lies in it, and nothing beside it
        let own = [Own { folder: r"d:\down".into(), off: false, max: Some(100 * GB) }];
        assert_eq!(all_take(&bin, &own, &[(a, 100 * GB), (b, 61 * GB)]), Ok(()));
        assert_eq!(all_take(&bin, &own, &[(b, 61 * GB), (a, GB), (b, 61 * GB)]), Err(No::Together { size: 122 * GB, room: 95 * GB }));
        // no name, how much too much, and no mark goes
        let no = No::Together { size: 196 * GB, room: 190 * GB };
        let row = || Some(Row { icon: rf_ui::IconName::File, name: "a.txt".into(), note: "".into(), under: "".into(), node: None });
        let said = no.said(row(), "Unmark at least {more}.");
        assert_eq!((said.title.as_str(), said.text.as_str(), said.rows.len()), ("Nothing was deleted", "Together 196 GB, the Recycle Bin takes 190 GB. Unmark at least 6.0 GB.", 0));
        assert!(!no.is_its_own() && !No::BinFull { size: 2, room: 1 }.is_its_own() && No::Changed.is_its_own());
        assert_eq!(No::Changed.said(row(), "").rows[0].name, "a.txt");
    }

    #[test]
    fn nothing_was_deleted_is_said_only_when_it_is_so() {
        let kept = Heard { kept: true, moved: true, ..Default::default() };
        // (also when a new item lies at its place by now)
        assert_eq!(kept.verdict(After::Gone, 0), Ok(()));
        assert_eq!(kept.verdict(After::Touched, 0), Err(No::Partly));
        let (none, moved) = (Heard::default(), Heard { moved: true, ..Default::default() });
        assert_eq!((none.verdict(After::Gone, 0), moved.verdict(After::Gone, 0)), (Err(No::Unsure), Err(No::Unsure)));
        assert_eq!((none.verdict(After::Whole, -5), moved.verdict(After::Whole, -5)), (Err(No::Failed(-5)), Err(No::Partly)));
        assert_eq!(Heard { for_good: true, ..Default::default() }.verdict(After::Touched, 0), Err(No::Partly));
        // (the engine's own numbers have no words in Windows: 0x80270028 is what it gave for a folder with an open file)
        let of = |c: u32| reason(c as i32);
        assert!(of(0x8027_0028).contains("program") && of(0x8027_00FF).contains("0x802700FF") && !of(0x8007_0070).starts_with("error"));
        for (no, sure) in [(No::Failed(-5), true), (No::ForGood, true), (No::Other, true), (No::Partly, false), (No::Unsure, false)] {
            let said = no.said(None, "");
            assert_eq!((said.title.contains("Nothing was deleted"), said.tone), (sure, Tone::Error), "{no:?}");
            assert!(!said.text.is_empty());
        }
    }

    /// A folder with a short path and, deep in it, one the shell cannot name; and what only the bin's longer path makes too long.
    #[test]
    fn a_folder_with_too_long_or_odd_names_in_it_is_refused() {
        let t = Temp::new("long");
        let made = |name: &str, inside: &str| {
            let p = t.0.join(name);
            let f = literal(&p.join(inside));
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, "x").unwrap();
            p
        };
        let deep = made("deep", &format!(r"{0}\{0}\{0}\x.txt", "n".repeat(90)));
        let (dot, device, fine) = (made("dot", r"sub\foo."), made("device", r"sub\nul"), made("fine", r"sub\x.txt"));
        assert_eq!(measure(&deep, 4096), Err(No::LongPath));
        assert_eq!((measure(&dot, 4096), measure(&device, 4096)), (Err(No::Name), Err(No::Name)));
        assert!(matches!(measure(&fine, 4096), Ok((1, 1, 4096, t)) if t > 0));
        // 185 more after a folder of 3 letters are within 259 there, not behind the bin's 80; the ending of the folder's name counts too
        let edge = |name: &str, n: usize| {
            let p = Path::new(r"C:\").join(name);
            IN_THE_BIN + p.extension().map_or(0, |e| e.len() + 1) + n
        };
        assert!(edge("abc", 185) > LONGEST && edge("abc", 175) <= LONGEST && edge("a.backup1", 175) > LONGEST);
        for (p, no) in [(&deep, No::LongPath), (&dot, No::Name)] {
            match check(p, t.scanned(p).0, true) {
                Err(e) if no_bin_here(&e) => {}
                r => assert_eq!(r, Err(no)),
            }
            assert!(p.exists());
        }
    }

    #[test]
    fn an_item_exchanged_before_the_move_stays() {
        let t = Temp::new("exchanged");
        let f = t.file("a.txt", "one");
        let c = match check(&f, t.scanned(&f).0, false) {
            Err(no) if no_bin_here(&no) => return,
            r => r.unwrap(),
        };
        fs::rename(&f, t.0.join("aside")).unwrap();
        t.file("a.txt", "two");
        assert_eq!(send(&c, &mut |_, _| {}), Err(No::Changed));
        // and when that happens after the last look here: Windows' engine is ended by the sink
        let (h, code) = engine_of_one(&c, HOW);
        eprintln!("exchanged: {h:?} {code:#x}");
        assert!(h.changed && !h.moved && !h.kept);
        assert_eq!(fs::read_to_string(&f).unwrap(), "two");
    }

    #[test]
    fn a_folder_exchanged_for_a_link_stays_and_so_does_what_it_leads_to() {
        let t = Temp::new("link");
        let (d, other) = (t.0.join("folder"), t.0.join("other"));
        for f in [&d, &other] {
            fs::create_dir(f).unwrap();
            fs::write(f.join("in.txt"), "1").unwrap();
        }
        let (did, fid) = (t.scanned(&d).0, t.scanned(&d.join("in.txt")).0);
        let before = match check(&d, did, true) {
            Err(no) if no_bin_here(&no) => return,
            r => r.unwrap(),
        };
        fs::rename(&d, t.0.join("aside")).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&d).arg(&other).output().unwrap();
        assert!(made.status.success());
        // the folder itself, and a file whose way leads through it by now
        assert_eq!((check(&d, did, true), check(&d.join("in.txt"), fid, false)), (Err(No::Changed), Err(No::Changed)));
        // exchanged after the question, and after the last look before the engine
        assert_eq!((Run::default().recycle_if(true, false, &before), send(&before, &mut |_, _| {})), (Err(No::Changed), Err(No::Changed)));
        let (h, _) = engine_of_one(&before, HOW);
        assert!(h.changed && !h.moved && !h.kept, "{h:?}");
        // scanned as the link it is by now, it is called one
        let (lid, dir) = t.scanned(&d);
        assert_eq!(check(&d, lid, dir), Err(No::Link));
        assert!(other.join("in.txt").exists() && t.0.join("aside").join("in.txt").exists() && d.exists());
        fs::remove_dir(&d).unwrap();
    }

    // What Windows does with our own small files in the cases of the second review: `--nocapture really` tells it.

    fn try_folder(tag: &str) -> Temp {
        Temp::new(&format!("RustyTree {tag}, can be deleted"))
    }

    fn checked(t: &Temp, p: &Path, dir: bool) -> Option<Checked> {
        match check(p, t.scanned(p).0, dir) {
            Err(no) if no_bin_here(&no) => None,
            r => Some(r.unwrap()),
        }
    }

    #[test]
    #[ignore = "puts two files in the Recycle Bin"]
    fn really_a_saved_page_goes_without_its_folder() {
        let t = try_folder("page");
        for ending in ["_pliki", "_files"] {
            let page = t.file(&format!("page{ending}.htm"), "<html>made by RustyTree's tests");
            let own = t.0.join(format!("page{ending}{ending}"));
            fs::create_dir(&own).unwrap();
            fs::write(own.join("x.css"), "made by RustyTree's tests").unwrap();
            let Some(c) = checked(&t, &page, false) else { return };
            assert_eq!(send(&c, &mut |_, _| {}), Ok(()));
            eprintln!("page with {ending}: page there {}, folder there {}", page.exists(), own.exists());
            assert!(!page.exists() && own.join("x.css").exists());
        }
    }

    #[test]
    #[ignore = "puts small files into the user's Recycle Bin"]
    fn really_a_saved_page_takes_its_folder_along_without_the_flag() {
        let t = try_folder("page");
        // Windows takes the folder too, and tells the sink nothing
        let page = t.file("other.htm", "<html>made by RustyTree's tests");
        let own = t.0.join("other_files");
        fs::create_dir(&own).unwrap();
        fs::write(own.join("x.css"), "made by RustyTree's tests").unwrap();
        let Some(c) = checked(&t, &page, false) else { return };
        let (h, code) = engine_of_one(&c, HOW & !FOF_NO_CONNECTED_ELEMENTS.0);
        eprintln!("page without the flag: {h:?} {code:#x}, page there {}, folder there {}", page.exists(), own.exists());
    }

    #[test]
    #[ignore = "may put a small folder in the Recycle Bin"]
    fn really_a_folder_with_an_open_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = try_folder("open");
        // a folder with a file another program holds
        let d = t.0.join("held");
        fs::create_dir(&d).unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            fs::write(d.join(n), "made by RustyTree's tests").unwrap();
        }
        let held = fs::File::options().read(true).share_mode(0).open(d.join("b.txt")).unwrap();
        let Some(c) = checked(&t, &d, true) else { return };
        let r = send(&c, &mut |_, _| {});
        let left = fs::read_dir(&d).map_or(0, |l| l.count());
        eprintln!("folder with an open file: {r:?}, {left} of 3 files there");
        drop(held);
        match r {
            Err(No::Failed(_)) => assert_eq!(left, 3),
            Err(No::Partly | No::Unsure) => {}
            r => panic!("{r:?}"),
        }
    }

    #[test]
    #[ignore = "puts small files into the user's Recycle Bin"]
    fn really_a_folder_made_again_at_once() {
        let t = try_folder("again");
        // a folder its program makes again at once
        let d = t.0.join("again");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("a.txt"), "made by RustyTree's tests").unwrap();
        let Some(c) = checked(&t, &d, true) else { return };
        let again = std::thread::spawn({
            let d = d.clone();
            move || {
                let from = std::time::Instant::now();
                while from.elapsed().as_secs() < 20 {
                    if fs::create_dir(&d).is_ok() {
                        return true;
                    }
                }
                false
            }
        });
        let r = send(&c, &mut |_, _| {});
        assert!(again.join().unwrap());
        eprintln!("folder made again at once: {r:?}, new one there {}", d.exists());
        assert_eq!(r, Ok(()));
        assert!(d.exists() && !d.join("a.txt").exists());
    }

    #[test]
    #[ignore = "may put a small folder in the Recycle Bin"]
    fn really_a_folder_with_too_long_names() {
        let t = try_folder("deep");
        // too long inside, past every check of ours: what the engine announces and does
        let d = t.0.join("deep");
        let f = literal(&d.join(format!(r"{0}\{0}\{0}\x.txt", "n".repeat(90))));
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "made by RustyTree's tests").unwrap();
        let s = see(&d).unwrap();
        let c = Checked { path: s.path, id: s.id, dir: true, size: 25, files: 1, room: 4096, newest: 0, main: Vec::new() };
        let (h, code) = engine_of_one(&c, HOW);
        eprintln!("too long inside: {h:?} {code:#x}, folder there {}, file there {}", d.exists(), f.exists());
        // (never gone without being in the bin)
        assert!(h.kept || f.exists());
    }

    #[test]
    #[ignore = "puts small files into the user's Recycle Bin"]
    fn a_file_and_a_folder_of_our_own_go_to_the_bin() {
        let t = Temp::new("RustyTree test, can be deleted");
        let f = t.file("made by RustyTree's tests.txt", "made by RustyTree's tests");
        let d = t.0.join("made by RustyTree's tests");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("sub").join("x.txt"), "made by RustyTree's tests").unwrap();
        for (p, dir) in [(&f, false), (&d, true)] {
            let c = match check(p, t.scanned(p).0, dir) {
                Err(no) if no_bin_here(&no) => return,
                r => r.unwrap(),
            };
            assert_eq!(send(&c, &mut |_, _| {}), Ok(()));
            assert!(!p.exists());
        }
    }
}
