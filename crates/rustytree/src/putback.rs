//! Back from the Recycle Bin: only what RustyTree moved there itself. While a list goes, each thing that is seen in the bin is written
//! down at once, in `%LOCALAPPDATA%\RustyTree\bin`: where it was, where in the bin it lies, which item it is and how large. So the list is
//! there also after the program was closed, or ended in the middle of a move.
//!
//! WHY NOT ASK WINDOWS: its "Restore" opens a window of its own and, like its engine, leaves the bin's own note about the thing behind
//! (both measured). Here the item is opened once, looked at, and given its old name through that same handle, in one step that never takes
//! the place of anything: when something lies there Windows refuses, and the item is still in the bin. Nobody can exchange it between the
//! look and the move. Then the bin's note goes, when it is the one of this very item: nothing else in the bin is ever read or touched.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustytree_scan::FileId;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, GENERIC_READ, HANDLE};
use windows_sys::Win32::Storage::FileSystem::*;

use crate::lang::say;
use crate::recycle::{self, Checked, Opened, literal, low, see, see_open};
use crate::settings::write_whole;

/// So many lists are remembered, and no more than this of all together; the newest stays whatever it takes.
const LISTS: usize = 50;
const MOST: u64 = 20 << 20;
/// A file larger than that is none of ours.
const LARGEST: u64 = 1 << 30;
const ENDING: &str = "moved";

/// Something in the bin that can come back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binned {
    pub from: PathBuf,
    /// Where in the bin it lies.
    at: PathBuf,
    volume: u32,
    file: u64,
    pub dir: bool,
    pub size: u64,
    /// The files in it.
    files: u64,
    /// What it takes in the bin.
    room: u64,
    /// The last change of it, or of a file in it.
    newest: u32,
}

impl Binned {
    /// Where it lies tells it from all others. (Two names of one file are two things in the bin, and one file.)
    pub fn key(&self) -> PathBuf {
        self.at.clone()
    }

    pub fn id(&self) -> FileId {
        FileId { volume: self.volume, file: self.file }
    }
}

/// What a list was made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Of {
    Chosen,
    Older,
    Copies,
}

/// The first line of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Head {
    root: PathBuf,
    of: Of,
    /// In seconds since 1970.
    at: u64,
}

/// What was moved together and is still in the bin.
#[derive(Debug, Clone, PartialEq)]
pub struct Lot {
    pub file: PathBuf,
    /// The folder that was scanned, and when it went.
    pub root: PathBuf,
    pub of: Of,
    pub at: u64,
    pub items: u64,
    pub size: u64,
    /// The thing, where it is a single one, and whether that is a folder.
    pub single: Option<(PathBuf, bool)>,
    /// There are folders among them.
    pub folders: bool,
    /// The drive they are all from is not there.
    pub away: bool,
}

pub fn folder() -> Option<PathBuf> {
    #[cfg(test)]
    return FOLDER.with_borrow(|f| f.clone());
    #[cfg(not(test))]
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty())?).join("RustyTree").join("bin"))
}

#[cfg(test)]
thread_local! {
    /// (no test writes into the lists of whoever runs it)
    pub static FOLDER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

// ---- written down while it goes

/// A list on its way to the bin.
pub struct Writing {
    dir: PathBuf,
    head: Head,
    /// Made with the first thing that is in the bin.
    file: Mutex<Option<(PathBuf, File)>>,
}

impl Writing {
    pub fn new(root: &Path, of: Of) -> Option<Writing> {
        Some(Writing { dir: folder()?, head: Head { root: root.into(), of, at: 0 }, file: Mutex::default() })
    }

    /// This was seen in the bin, there. (That it could not be written down is no reason to stop: Windows' own way back is still there.)
    pub fn note(&self, c: &Checked, at: &Path) {
        let b = Binned { from: c.path.clone(), at: at.into(), volume: c.id.volume, file: c.id.file, dir: c.dir, size: c.size, files: c.files, room: c.room(), newest: c.newest };
        let Ok(line) = serde_json::to_string(&b) else { return };
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if file.is_none() {
            *file = self.begin().ok();
        }
        if let Some((_, f)) = file.as_mut() {
            _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    fn begin(&self) -> io::Result<(PathBuf, File)> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(&self.dir)?;
        for old in too_many(all(&self.dir)) {
            _ = fs::remove_file(old);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let p = self.dir.join(format!("{:013}-{}-{}.{ENDING}", now.as_millis(), std::process::id(), MADE.fetch_add(1, Relaxed)));
        // (whoever reads it meanwhile cannot put another one in its place)
        let mut f = OpenOptions::new().append(true).create_new(true).share_mode(FILE_SHARE_READ).open(&p)?;
        let head = Head { at: now.as_secs(), ..self.head.clone() };
        f.write_all(format!("{}\n", serde_json::to_string(&head)?).as_bytes())?;
        Ok((p, f))
    }

    /// The list is through: its file, when anything of it is in the bin.
    pub fn end(&self) -> Option<PathBuf> {
        self.file.lock().unwrap_or_else(|e| e.into_inner()).take().map(|f| f.0)
    }
}

// ---- the files

fn is_list(p: &Path) -> bool {
    let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(ENDING)).and_then(|n| n.strip_suffix('.')) else { return false };
    let parts: Vec<&str> = name.split('-').collect();
    parts.len() == 3 && parts[0].len() == 13 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// What [`write_whole`] calls one until it is whole.
fn is_unfinished(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "new") && is_list(&p.with_extension(ENDING))
}

/// (the file, its length), the newest first.
fn all(dir: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(list) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<_> = list.flatten().filter(|e| is_list(&e.path())).filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| m.is_file())?.len()))).collect();
    v.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    v
}

/// The oldest ones, where another one is to come.
fn too_many(list: Vec<(PathBuf, u64)>) -> Vec<PathBuf> {
    let mut sum = 0u64;
    list.into_iter().enumerate().filter(|(i, (_, n))| {
        sum = sum.saturating_add(*n);
        *i + 1 >= LISTS || *i > 0 && sum > MOST
    }).map(|(_, (p, _))| p).collect()
}

/// A line that was cut off, or is not one of ours, is passed over.
fn read(file: &Path) -> Option<(Head, Vec<Binned>)> {
    if fs::metadata(file).ok()?.len() > LARGEST {
        return None;
    }
    let text = String::from_utf8_lossy(&fs::read(file).ok()?).into_owned();
    let mut lines = text.lines();
    let head = serde_json::from_str(lines.next()?).ok()?;
    Some((head, lines.filter_map(|l| serde_json::from_str(l).ok()).collect()))
}

/// Takes these out of a list, and the list away when nothing is left of it. (It is read anew: another window may have done the same.)
fn settle(file: &Path, gone: &HashSet<PathBuf>) {
    let Some(_turn) = file.parent().and_then(turn) else { return };
    let long = || fs::metadata(file).map(|m| m.len()).ok();
    let was = long();
    let Some((head, mut items)) = read(file) else { return };
    let before = items.len();
    items.retain(|b| !gone.contains(&b.key()));
    if items.is_empty() {
        // (one that is being written to cannot be deleted: it is looked at again)
        _ = fs::remove_file(file);
    } else if items.len() < before && long() == was {
        // (what is written to it at this moment is not lost: it is looked at again another time)
        let lines: Vec<String> = serde_json::to_string(&head).into_iter().chain(items.iter().filter_map(|b| serde_json::to_string(b).ok())).collect();
        _ = write_whole(file, &(lines.join("\n") + "\n"));
    }
}

/// One window at a time writes a list anew.
fn turn(dir: &Path) -> Option<File> {
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        match OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(dir.join("lock")) {
            Ok(f) => return Some(f),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
}

/// How many lists there are, and how much they take.
pub fn held(dir: &Path) -> (u64, u64) {
    all(dir).iter().fold((0, 0), |a, x| (a.0 + 1, a.1 + x.1))
}

/// Takes all lists away, and nothing else that may lie there. What is in the bin stays in it.
pub fn forget(dir: &Path) -> io::Result<()> {
    let Ok(list) = fs::read_dir(dir) else { return Ok(()) };
    let mut r = Ok(());
    for e in list.flatten().filter(|e| is_list(&e.path()) || is_unfinished(&e.path())) {
        if let Err(e) = fs::remove_file(e.path()) {
            r = Err(e);
        }
    }
    r
}

// ---- what is still there

/// Which drives are there, each asked about once.
#[derive(Default)]
struct Drives(Vec<(String, Option<u32>)>);

impl Drives {
    /// Is it the drive that the item was on? (Another stick or disk can have its letter now.)
    fn has(&mut self, b: &Binned) -> bool {
        let Some(root) = b.at.to_str().and_then(|p| p.get(..3)).filter(|r| r.ends_with(r":\")) else { return false };
        if !self.0.iter().any(|d| d.0 == root) {
            self.0.push((root.into(), see(Path::new(root)).ok().map(|s| s.id.volume)));
        }
        self.0.iter().any(|d| d.0 == root && d.1 == Some(b.volume))
    }
}

/// Whether the item is not in the bin any more: it was emptied, or somebody put it back.
fn is_gone(b: &Binned) -> bool {
    match see(&b.at) {
        Ok(s) => s.id != b.id(),
        Err(no) => no == recycle::No::Changed,
    }
}

/// All lists with what of them is still in the bin, the newest first. Those that lost something say so from now on, and those with nothing
/// left are taken away. Not on the interface thread.
pub fn lots(dir: &Path) -> Vec<Lot> {
    let mut drives = Drives::default();
    all(dir).into_iter().filter_map(|(file, _)| {
        let (head, items) = read(&file)?;
        let (mut gone, mut left, mut there) = (HashSet::new(), Vec::new(), false);
        for b in items {
            let is_there = drives.has(&b);
            // (what cannot have been written by this program is passed over)
            if !recycle::is_a_place_in_a_bin(&b.at) {
                continue;
            }
            if is_there && is_gone(&b) {
                gone.insert(b.key());
                continue;
            }
            there |= is_there;
            left.push(b);
        }
        if !gone.is_empty() {
            settle(&file, &gone);
        }
        let single = if let [b] = &left[..] { Some((b.from.clone(), b.dir)) } else { None };
        (!left.is_empty()).then(|| Lot { file, root: head.root, of: head.of, at: head.at, items: left.len() as u64, size: left.iter().map(|b| b.size).sum(), single, folders: left.iter().any(|b| b.dir), away: !there })
    }).collect()
}

// ---- back

/// Why something stays in the bin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Its drive is not there.
    Away,
    /// Something lies where it was.
    Taken,
    /// It is not as it was when it was moved.
    Changed,
    /// The way to its folder leads somewhere else now, or cannot be one.
    Elsewhere,
    Failed(u32),
}

impl Why {
    pub fn said(self) -> String {
        match self {
            Why::Away => say("This drive is not connected.").into(),
            Why::Taken => say("Something with the same name is there now.").into(),
            Why::Changed => say("It is not as it was when it was moved.").into(),
            Why::Elsewhere => say("The path to its folder leads somewhere else now.").into(),
            Why::Failed(ERROR_SHARING_VIOLATION) => say("It is open in another program.").into(),
            Why::Failed(ERROR_ACCESS_DENIED) => say("Access denied").into(),
            Why::Failed(code) => io::Error::from_raw_os_error(code as i32).to_string(),
        }
    }
}

/// How far it is.
#[derive(Default)]
pub struct Back {
    pub done: AtomicU64,
    pub all: AtomicU64,
}

/// What came of putting a list back.
#[derive(Debug, Default)]
pub struct Came {
    /// With where they are now.
    pub back: Vec<(Binned, PathBuf)>,
    /// Their places are taken. They are in the bin as before.
    pub taken: Vec<Binned>,
    pub left: Vec<(Binned, Why)>,
}

/// What a list is about, as it was written down.
pub fn things(file: &Path) -> Vec<Binned> {
    read(file).map(|l| l.1).unwrap_or_default()
}

/// Puts the things of a list back, or only those in `only`. Nothing is ever replaced: where something lies, the thing stays in the bin, or
/// with `rename` comes back as "name (2)". Not on the interface thread.
pub fn put_back(file: &Path, only: Option<&HashSet<PathBuf>>, rename: bool, b: &Back) -> Came {
    let (mut came, mut gone, mut drives) = (Came::default(), HashSet::new(), Drives::default());
    let Some((_, items)) = read(file) else { return came };
    let items: Vec<Binned> = items.into_iter().filter(|i| only.is_none_or(|o| o.contains(&i.key()))).collect();
    b.all.store(items.len() as u64, Relaxed);
    for i in items {
        let r = if drives.has(&i) { one(&i, rename) } else { Err(Some(Why::Away)) };
        match r {
            Ok(to) => {
                gone.insert(i.key());
                recycle::came_back(i.room);
                came.back.push((i, to));
            }
            // (no longer in the bin: there is nothing to say of it)
            Err(None) => _ = gone.insert(i.key()),
            Err(Some(Why::Taken)) => came.taken.push(i),
            Err(Some(why)) => came.left.push((i, why)),
        }
        b.done.fetch_add(1, Relaxed);
    }
    settle(file, &gone);
    came
}

fn failed(e: io::Error) -> Why {
    Why::Failed(e.raw_os_error().unwrap_or(ERROR_ACCESS_DENIED as i32) as u32)
}

/// `Err(None)`: it is no longer there.
fn one(b: &Binned, rename: bool) -> Result<PathBuf, Option<Why>> {
    if !recycle::is_a_place_in_a_bin(&b.at) {
        return Err(None);
    }
    if !is_a_path(b) {
        return Err(Some(Why::Elsewhere));
    }
    let h = match Opened::at(&b.at, DELETE | FILE_READ_ATTRIBUTES) {
        Err(e) if matches!(e.raw_os_error().map(|c| c as u32), Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)) => return Err(None),
        h => h.map_err(failed)?,
    };
    let s = see_open(&h).map_err(|_| Why::Failed(ERROR_ACCESS_DENIED))?;
    if s.id != b.id() {
        return Err(None);
    }
    // (a file with further names elsewhere can have been written to there, and is the same file all the same)
    if s.dir != b.dir || s.link || !s.dir && !s.names && (s.size, s.written) != (b.size, b.newest) {
        return Err(Some(Why::Changed));
    }
    let (made, r) = way_to(&b.from, b.volume);
    let r = r.and_then(|_| name_it(&h, b, rename));
    if r.is_err() {
        // (only what was made for it just now, and only while nothing is in it)
        made.iter().rev().for_each(|d| _ = fs::remove_dir(literal(d)));
    } else {
        drop(h);
        forget_note(b);
    }
    Ok(r?)
}

/// Whether it is a path as they were written down: on the drive whose bin it lies in, and with no name in it that means something else.
fn is_a_path(b: &Binned) -> bool {
    let (Some(from), Some(at)) = (b.from.to_str(), b.at.to_str()) else { return false };
    let root = |p: &str| p.get(..3).filter(|r| r.as_bytes()[0].is_ascii_alphabetic() && r.ends_with(r":\")).map(str::to_lowercase);
    from.len() > 3 && root(from).is_some() && root(from) == root(at) && !recycle::odd_name(&b.from) && low(&b.from).get(3..).is_some_and(|p| !p.starts_with(r"$recycle.bin"))
}

/// Makes the folders around `to` that are missing, and says which. They have to lead where they say: a link in the place of one of them
/// would bring the thing somewhere else.
fn way_to(to: &Path, volume: u32) -> (Vec<PathBuf>, Result<(), Why>) {
    let mut made = Vec::new();
    let Some(folder) = to.parent() else { return (made, Err(Why::Elsewhere)) };
    let leads = |d: &Path| see(d).is_ok_and(|s| s.dir && !s.link && s.id.volume == volume && low(&s.path) == low(d));
    let missing: Vec<&Path> = folder.ancestors().take_while(|d| fs::symlink_metadata(literal(d)).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)).collect();
    let Some(first) = folder.ancestors().nth(missing.len()) else { return (made, Err(Why::Elsewhere)) };
    if !leads(first) {
        return (made, Err(Why::Elsewhere));
    }
    for d in missing.into_iter().rev() {
        match fs::create_dir(literal(d)) {
            Ok(()) => made.push(d.to_path_buf()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return (made, Err(failed(e))),
        }
    }
    let r = if leads(folder) { Ok(()) } else { Err(Why::Elsewhere) };
    (made, r)
}

fn name_it(h: &Opened, b: &Binned, rename: bool) -> Result<PathBuf, Why> {
    let names = std::iter::once(b.from.clone()).chain((2..1000).filter(|_| rename).map(|n| numbered(&b.from, b.dir, n)));
    for to in names {
        match give_name(h.handle(), &to, false) {
            Ok(()) => return Ok(to),
            Err(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => {}
            Err(code) => return Err(Why::Failed(code)),
        }
    }
    Err(Why::Taken)
}

/// `film (2).mov`, as Windows numbers them.
pub fn numbered(p: &Path, dir: bool, n: u32) -> PathBuf {
    let name = p.file_name().unwrap_or_default();
    let (stem, ending) = if dir { (name, None) } else { (p.file_stem().unwrap_or(name), p.extension()) };
    let mut out = stem.to_os_string();
    out.push(format!(" ({n})"));
    if let Some(e) = ending {
        out.push(".");
        out.push(e);
    }
    p.with_file_name(out)
}

/// The open item gets this path, on the same drive, in one step; an error when anything is there. `over`: a file there is replaced. (Never
/// for what comes back from the bin.)
pub fn give_name(h: HANDLE, to: &Path, over: bool) -> Result<(), u32> {
    let name: Vec<u16> = literal(to).as_os_str().encode_wide().collect();
    let long = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + (name.len() + 1) * 2;
    // (in eights, as the structure has to lie)
    let mut room = vec![0u64; long.max(size_of::<FILE_RENAME_INFO>()).div_ceil(8)];
    let i: *mut FILE_RENAME_INFO = room.as_mut_ptr().cast();
    // SAFETY: the structure and the name behind it lie in `room`, which is all zeros: so the name ends with one
    let ok = unsafe {
        (*i).Anonymous.ReplaceIfExists = over;
        (*i).FileNameLength = name.len() as u32 * 2;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*i).FileName).cast(), name.len());
        SetFileInformationByHandle(h, FileRenameInfo, i.cast(), long as u32)
    };
    if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error().raw_os_error().unwrap_or(ERROR_ACCESS_DENIED as i32) as u32) }
}

// ---- the bin's own note

/// Beside each item (`$RABC123.txt`) the bin has a small file that says where it was (`$IABC123.txt`). The one of an item that is back is
/// taken away: only when the item is gone, and only when what is written in it is this item's path.
fn forget_note(b: &Binned) {
    let Some(name) = b.at.file_name().and_then(|n| n.to_str()).filter(|n| n.get(..2).is_some_and(|r| r.eq_ignore_ascii_case("$R"))) else { return };
    if fs::symlink_metadata(literal(&b.at)).is_ok() {
        return;
    }
    let Ok(h) = Opened::at(&b.at.with_file_name(format!("$I{}", &name[2..])), GENERIC_READ | DELETE) else { return };
    if !see_open(&h).is_ok_and(|s| !s.dir && !s.link && s.size < 128 << 10) {
        return;
    }
    let (mut text, mut n) = (vec![0u8; 128 << 10], 0);
    let ok = unsafe { ReadFile(h.handle(), text.as_mut_ptr(), text.len() as u32, &mut n, std::ptr::null_mut()) } != 0;
    if ok && note_is_about(&text[..n as usize]).is_some_and(|p| low(&p) == low(&b.from)) {
        let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe { SetFileInformationByHandle(h.handle(), FileDispositionInfo, (&raw const gone).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) };
    }
}

/// The path in such a note, as Windows 10 and 11 write it: a 2, the size, the time, the length of the path and the path, which ends with a zero.
fn note_is_about(t: &[u8]) -> Option<PathBuf> {
    if t.get(..8)? != 2u64.to_le_bytes() {
        return None;
    }
    let n = u32::from_le_bytes(t.get(24..28)?.try_into().ok()?) as usize;
    let text: Vec<u16> = t.get(28..28usize.checked_add(n.checked_mul(2)?)?)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let (0, path) = text.split_last().map(|(l, p)| (*l, p))? else { return None };
    Some(OsString::from_wide(path).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder, one that stands for the bin and one for the lists.
    struct Trial {
        all: PathBuf,
        from: PathBuf,
        bin: PathBuf,
        lists: PathBuf,
    }

    impl Trial {
        fn new(tag: &str) -> Trial {
            let all = std::env::temp_dir().join(format!("rustytree-putback-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&all);
            fs::create_dir_all(&all).unwrap();
            let all: PathBuf = all.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\").into();
            let t = Trial { from: all.join("from"), bin: all.join("bin"), lists: all.join("lists"), all };
            [&t.from, &t.bin].iter().for_each(|d| fs::create_dir(d).unwrap());
            recycle::ASIDE.set(Some(t.bin.clone()));
            FOLDER.set(Some(t.lists.clone()));
            t
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let p = self.from.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, text).unwrap();
            p
        }

        /// As the engine does it, by hand: into the "bin" under a name of its own, with the bin's note.
        fn bin_one(&self, w: &Writing, p: &Path, at: &str) -> PathBuf {
            let s = see(p).unwrap();
            let to = self.bin.join(format!("$R{at}"));
            fs::write(self.bin.join(format!("$I{at}")), note(p)).unwrap();
            fs::rename(p, &to).unwrap();
            let mut c = Checked::for_tests(p.into(), s.id, s.size);
            (c.dir, c.newest) = (s.dir, if s.dir { 0 } else { s.written });
            w.note(&c, &to);
            to
        }

        fn bin_all(&self, of: Of, list: &[(&Path, &str)]) -> PathBuf {
            let w = Writing::new(&self.from, of).unwrap();
            list.iter().for_each(|(p, at)| _ = self.bin_one(&w, p, at));
            w.end().unwrap()
        }

        fn in_bin(&self) -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(&self.bin).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort_unstable();
            v
        }
    }

    /// For a folder of one's own on a drive with a bin, and only after its owner said yes: `RUSTYTREE_REAL_BIN=D:\some\folder`.
    #[test]
    #[ignore = "puts five small files and a folder into the user's Recycle Bin, and takes them back"]
    fn really_a_few_come_back_from_the_bin() {
        let all = PathBuf::from(std::env::var_os("RUSTYTREE_REAL_BIN").expect("RUSTYTREE_REAL_BIN"));
        assert!(all.is_dir() && fs::read_dir(&all).unwrap().next().is_none(), "an empty folder");
        let (from, lists) = (all.join("files"), all.join("lists"));
        fs::create_dir_all(from.join("folder")).unwrap();
        FOLDER.set(Some(lists.clone()));
        let text = |n: &str| format!("made by RustyTree's tests: {n}");
        let names = ["one.txt", "two words.txt", "żółw.txt", "taken.txt", r"folder\inside.txt"];
        names.iter().for_each(|n| fs::write(from.join(n), text(n)).unwrap());
        let (one, folder, taken) = (from.join("one.txt"), from.join("folder"), from.join("taken.txt"));
        let before = see(&one).unwrap();
        let w = std::sync::Arc::new(Writing::new(&from, Of::Chosen).unwrap());
        for p in [&one, &from.join("two words.txt"), &from.join("żółw.txt"), &taken, &folder] {
            let c = recycle::check(p, Some(see(p).unwrap().id), p.is_dir()).unwrap();
            assert_eq!(recycle::Run::noted(Some(w.clone())).recycle(&c), Ok(()), "{p:?}");
            assert!(!p.exists());
        }
        let file = w.end().unwrap();
        fs::write(&taken, "another one").unwrap();
        let places: Vec<_> = things(&file).into_iter().map(|b| b.at).collect();
        eprintln!("in the bin: {places:?}");
        assert_eq!(places.len(), 5);
        let notes = || places.iter().filter(|p| p.with_file_name(p.file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1)).exists()).count();
        assert_eq!(notes(), 5);
        let came = put_back(&file, None, false, &Back::default());
        eprintln!("back {}, taken {}, left {:?}", came.back.len(), came.taken.len(), came.left);
        assert_eq!((came.back.len(), came.taken.len(), came.left.len()), (4, 1, 0));
        assert_eq!((fs::read_to_string(&taken).unwrap().as_str(), notes()), ("another one", 1));
        let came = put_back(&file, None, true, &Back::default());
        assert_eq!((came.back.len(), came.taken.len(), came.left.len()), (1, 0, 0));
        assert_eq!(fs::read_to_string(from.join("taken (2).txt")).unwrap(), text("taken.txt"));
        names.iter().filter(|n| **n != "taken.txt").for_each(|n| assert_eq!(fs::read_to_string(from.join(n)).unwrap(), text(n)));
        let now = see(&one).unwrap();
        assert_eq!((now.id, now.size, now.written), (before.id, before.size, before.written));
        assert!(notes() == 0 && places.iter().all(|p| !p.exists()) && lots(&lists).is_empty());
        FOLDER.set(None);
        eprintln!("all are back, and nothing of them is in the bin");
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            recycle::ASIDE.set(None);
            FOLDER.set(None);
            let _ = fs::remove_dir_all(&self.all);
        }
    }

    fn note(p: &Path) -> Vec<u8> {
        let path: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        [&2u64.to_le_bytes()[..], &5u64.to_le_bytes(), &0u64.to_le_bytes(), &(path.len() as u32).to_le_bytes(), &path.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>()].concat()
    }

    fn all_of(file: &Path, rename: bool) -> Came {
        put_back(file, None, rename, &Back::default())
    }

    fn text(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }

    /// The whole way with Windows' own engine, which moves into a folder here: what is written down leads back to the same files.
    #[cfg(not(feature = "trial_bin"))]
    #[test]
    fn what_windows_moved_comes_back_whole() {
        if crate::win::is_admin() {
            return eprintln!("skipped: with administrator rights nothing is moved");
        }
        let t = Trial::new("whole");
        let (a, deep) = (t.file("a.txt", "one"), t.file(r"deep\in\it.txt", "two"));
        let tree = rustytree_scan::Scan::start(&t.from, Default::default()).wait().unwrap().0;
        let of = |p: &Path, dir| {
            let n = tree.find(p).unwrap();
            Some((n, recycle::check(p, tree.file_id(n), dir).ok()?))
        };
        let (Some(x), Some(y)) = (of(&a, false), of(&t.from.join("deep"), true)) else { return eprintln!("skipped: the bin of this drive takes nothing") };
        let mut m = crate::copies::Moving::of(2);
        m.lot = Writing::new(&t.from, Of::Chosen).map(Into::into);
        let moved = crate::copies::move_each(&[x.clone(), y.clone()], &m);
        assert_eq!(moved.gone.len(), 2, "{:?}", moved.left);
        let file = m.lot.as_ref().unwrap().end().unwrap();
        assert!(!a.exists() && !deep.exists());
        let found = lots(&t.lists);
        assert_eq!((found.len(), found[0].items, found[0].size, found[0].of, found[0].away, &found[0].root), (1, 2, 6, Of::Chosen, false, &t.from));
        let came = all_of(&file, false);
        assert_eq!((came.back.len(), came.taken.len(), came.left.len()), (2, 0, 0), "{came:?}");
        assert_eq!((text(&a), text(&deep), see(&a).unwrap().id), ("one".into(), "two".into(), x.1.id));
        assert!(!file.exists() && lots(&t.lists).is_empty() && t.in_bin().is_empty());
        // a second press finds nothing to do
        assert!(all_of(&file, false).back.is_empty());
    }

    #[test]
    fn nothing_is_ever_replaced() {
        let t = Trial::new("taken");
        let (a, b, d) = (t.file("a.tar.gz", "old a"), t.file("b.txt", "old b"), t.from.join("v1.2"));
        fs::create_dir(&d).unwrap();
        fs::write(d.join("x"), "old x").unwrap();
        let file = t.bin_all(Of::Chosen, &[(&a, "1.gz"), (&b, "2.txt"), (&d, "3.2")]);
        t.file("a.tar.gz", "new a");
        t.file("a.tar (2).gz", "another");
        // (an empty folder is something too, and a file where a folder was)
        t.file("v1.2", "a file now");
        let came = all_of(&file, false);
        assert_eq!((came.back.len(), came.taken.len(), came.left.len()), (1, 2, 0), "{came:?}");
        assert_eq!((text(&a), text(&b), text(&d)), ("new a".into(), "old b".into(), "a file now".into()));
        assert_eq!(t.in_bin(), ["$I1.gz", "$I3.2", "$R1.gz", "$R3.2"]);
        assert_eq!(lots(&t.lists)[0].items, 2);
        // one of them under another name
        let only = HashSet::from([came.taken[0].key()]);
        let came = put_back(&file, Some(&only), true, &Back::default());
        assert_eq!(came.back[0].1, t.from.join("a.tar (3).gz"));
        assert_eq!((text(&came.back[0].1), text(&a), text(&t.from.join("a.tar (2).gz"))), ("old a".into(), "new a".into(), "another".into()));
        assert_eq!(lots(&t.lists)[0].single, Some((d.clone(), true)));
        // a folder has no ending, and when the place is free again it gets its own name
        assert_eq!(all_of(&file, true).back[0].1, t.from.join("v1.2 (2)"));
        assert_eq!(text(&t.from.join("v1.2 (2)").join("x")), "old x");
        assert!(t.in_bin().is_empty() && !file.exists());
        let file = t.bin_all(Of::Chosen, &[(&b, "2.txt")]);
        assert_eq!(all_of(&file, true).back[0].1, b);
    }

    #[test]
    fn folders_that_are_gone_are_made_again_but_no_link_is_followed() {
        let t = Trial::new("folders");
        let (a, b) = (t.file(r"x\y\a.txt", "a"), t.file(r"z\y\b.txt", "b"));
        let file = t.bin_all(Of::Older, &[(&a, "1.txt"), (&b, "2.txt")]);
        fs::remove_dir_all(t.from.join("x")).unwrap();
        fs::remove_dir_all(t.from.join("z")).unwrap();
        // the way to b leads somewhere else by now
        let other = t.all.join("other");
        fs::create_dir(&other).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.from.join("z")).arg(&other).output().unwrap();
        assert!(made.status.success());
        let came = all_of(&file, false);
        assert_eq!((text(&a), came.back.len()), ("a".into(), 1));
        assert_eq!(came.left.iter().map(|l| l.1).collect::<Vec<_>>(), [Why::Elsewhere]);
        assert!(fs::read_dir(&other).unwrap().next().is_none(), "nothing was made or put behind the link");
        assert_eq!(t.in_bin(), ["$I2.txt", "$R2.txt"]);
        fs::remove_dir(t.from.join("z")).unwrap();
        // a file in the place of the folder
        t.file("z", "a file");
        assert_eq!(all_of(&file, true).left[0].1, Why::Elsewhere);
        assert_eq!(text(&t.from.join("z")), "a file");
    }

    #[test]
    fn what_could_not_come_back_leaves_no_folders_behind() {
        let t = Trial::new("held");
        let a = t.file(r"x\y\a.txt", "a");
        let file = t.bin_all(Of::Chosen, &[(&a, "1.txt")]);
        fs::remove_dir_all(t.from.join("x")).unwrap();
        let held = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(t.bin.join("$R1.txt")).unwrap();
        let came = all_of(&file, true);
        assert_eq!((came.back.len(), came.left[0].1), (0, Why::Failed(ERROR_SHARING_VIOLATION)));
        assert!(!t.from.join("x").exists());
        assert_eq!(lots(&t.lists)[0].items, 1);
        drop(held);
        assert_eq!((all_of(&file, true).back.len(), text(&a)), (1, "a".into()));
    }

    #[test]
    fn only_the_very_thing_that_went_comes_back() {
        let t = Trial::new("same");
        let list: Vec<PathBuf> = (0..5).map(|i| t.file(&format!("{i}.txt"), "text")).collect();
        let file = t.bin_all(Of::Copies, &list.iter().zip(["0.txt", "1.txt", "2.txt", "3.txt", "4.txt"]).map(|(p, a)| (p.as_path(), a)).collect::<Vec<_>>());
        let at = |i: usize| t.bin.join(format!("$R{i}.txt"));
        // put back by hand; another thing under its name in the bin; emptied; written to
        fs::rename(at(0), &list[0]).unwrap();
        fs::remove_file(at(1)).unwrap();
        fs::write(at(1), "someone else's").unwrap();
        fs::remove_file(at(2)).unwrap();
        fs::write(at(3), "another text").unwrap();
        let b = Back::default();
        let came = put_back(&file, None, false, &b);
        assert_eq!((came.back.len(), came.back[0].1.clone(), came.taken.len()), (1, list[4].clone(), 0));
        assert_eq!(came.left.iter().map(|l| (l.0.from.clone(), l.1)).collect::<Vec<_>>(), [(list[3].clone(), Why::Changed)]);
        assert_eq!((b.done.load(Relaxed), b.all.load(Relaxed)), (5, 5));
        assert_eq!((text(&at(1)), list[1].exists(), list[2].exists()), ("someone else's".into(), false, false));
        // those that are no longer there are on no list any more
        assert_eq!(read(&file).unwrap().1.iter().map(|b| b.from.clone()).collect::<Vec<_>>(), [list[3].clone()]);
    }

    #[test]
    fn a_list_says_what_is_still_there() {
        let t = Trial::new("there");
        let (a, b) = (t.file("a.txt", "12"), t.file("b.txt", "345"));
        let one = t.bin_all(Of::Chosen, &[(&a, "1.txt")]);
        std::thread::sleep(Duration::from_millis(5));
        let two = t.bin_all(Of::Older, &[(&b, "2.txt")]);
        let now = lots(&t.lists);
        assert_eq!(now.iter().map(|l| (&l.file, l.items, l.size, l.of, l.single.clone().unwrap().0)).collect::<Vec<_>>(), [(&two, 1, 3, Of::Older, b.clone()), (&one, 1, 2, Of::Chosen, a.clone())]);
        // its drive is not there, or another stick has the letter: it stays, and cannot be had now
        let (head, mut items) = read(&one).unwrap();
        items[0].volume ^= 1;
        fs::write(&one, format!("{}\n{}\n", serde_json::to_string(&head).unwrap(), serde_json::to_string(&items[0]).unwrap())).unwrap();
        fs::remove_file(t.bin.join("$R1.txt")).unwrap();
        assert!(lots(&t.lists)[1].away && one.exists());
        assert_eq!(all_of(&one, false).left[0].1, Why::Away);
        // the bin was emptied
        fs::remove_file(t.bin.join("$R2.txt")).unwrap();
        assert_eq!(lots(&t.lists).len(), 1);
        assert!(!two.exists());
    }

    /// Nothing that is written in such a file can bring anything but a thing of the bin to a place of its own drive.
    #[test]
    fn a_list_that_somebody_wrote_does_no_harm() {
        let t = Trial::new("foreign");
        let (a, secret) = (t.file("a.txt", "a"), t.file("secret.txt", "s"));
        let file = t.bin_all(Of::Chosen, &[(&a, "1.txt")]);
        let (head, items) = read(&file).unwrap();
        let s = see(&secret).unwrap();
        let bad = [
            Binned { at: secret.clone(), file: s.id.file, size: s.size, newest: s.written, ..items[0].clone() },
            Binned { at: t.bin.join("..").join("from").join("secret.txt"), file: s.id.file, size: s.size, newest: s.written, ..items[0].clone() },
            Binned { from: r"\\server\share\a.txt".into(), ..items[0].clone() },
            Binned { from: r"Q:\a.txt".into(), ..items[0].clone() },
            Binned { from: "a.txt".into(), ..items[0].clone() },
            // (a drive and nothing on it, written in another way)
            Binned { from: format!(r"{}\\", &t.from.to_str().unwrap()[..2]).into(), ..items[0].clone() },
            Binned { from: format!(r"{}\\\", &t.from.to_str().unwrap()[..2]).into(), ..items[0].clone() },
            Binned { from: t.from.join(r"..\a.txt"), ..items[0].clone() },
            Binned { from: t.from.join("a.txt:x"), ..items[0].clone() },
        ];
        for b in &bad {
            fs::write(&file, format!("{}\n{}\n", serde_json::to_string(&head).unwrap(), serde_json::to_string(b).unwrap())).unwrap();
            let came = all_of(&file, true);
            assert!(came.back.is_empty(), "{b:?}: {came:?}");
            assert!(secret.exists() && t.bin.join("$R1.txt").exists());
        }
        // no list at all, and one that was cut off in the middle of a line
        fs::write(&file, "nonsense").unwrap();
        assert!(all_of(&file, true).back.is_empty() && lots(&t.lists).is_empty());
        let lines = format!("{}\n{}\n{{\"from\":\"C:", serde_json::to_string(&head).unwrap(), serde_json::to_string(&items[0]).unwrap());
        fs::write(&file, lines).unwrap();
        assert_eq!(lots(&t.lists)[0].items, 1);
        assert_eq!(all_of(&file, true).back.len(), 1);
    }

    #[test]
    fn of_the_bins_notes_only_the_own_one_goes() {
        let t = Trial::new("notes");
        let list: Vec<PathBuf> = (0..4).map(|i| t.file(&format!("{i}.txt"), "text")).collect();
        let file = t.bin_all(Of::Chosen, &list.iter().zip(["0.txt", "1.txt", "2.txt", "3.txt"]).map(|(p, a)| (p.as_path(), a)).collect::<Vec<_>>());
        // about another thing, of a kind this program does not know, and one larger than any
        fs::write(t.bin.join("$I1.txt"), note(Path::new(r"C:\other.txt"))).unwrap();
        fs::write(t.bin.join("$I2.txt"), [1, 0, 0]).unwrap();
        fs::write(t.bin.join("$I3.txt"), [note(&list[3]), vec![0; 200 << 10]].concat()).unwrap();
        fs::write(t.bin.join("$IXYZ.txt"), note(&list[0])).unwrap();
        assert_eq!(all_of(&file, false).back.len(), 4);
        assert_eq!(t.in_bin(), ["$I1.txt", "$I2.txt", "$I3.txt", "$IXYZ.txt"]);
        // (with a length that is a lie)
        let mut n = note(&list[0]);
        assert_eq!(note_is_about(&n), Some(list[0].clone()));
        n[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!((note_is_about(&n), note_is_about(&n[..20]), note_is_about(&[])), (None, None, None));
    }

    #[test]
    fn two_names_of_one_file_are_two_things() {
        let t = Trial::new("names");
        let (a, b) = (t.file("a.txt", "a"), t.from.join("b.txt"));
        fs::hard_link(&a, &b).unwrap();
        let file = t.bin_all(Of::Chosen, &[(&a, "1.txt"), (&b, "2.txt")]);
        let first = read(&file).unwrap().1[0].key();
        assert_eq!(put_back(&file, Some(&HashSet::from([first])), false, &Back::default()).back.len(), 1);
        assert!(a.exists() && !b.exists());
        assert_eq!(all_of(&file, false).back.len(), 1);
        assert_eq!(text(&b), "a");
    }

    #[test]
    fn old_lists_go_and_what_is_not_ours_stays() {
        let t = Trial::new("many");
        fs::create_dir_all(&t.lists).unwrap();
        let name = |i: u64| t.lists.join(format!("{i:013}-1-0.{ENDING}"));
        (1..=60).for_each(|i| fs::write(name(i), "x").unwrap());
        let others = ["notes.txt", "1-2-3.moved", "0000000000001-1-0.moved.bak", "0000000000001-1-x.moved"];
        others.iter().for_each(|o| fs::write(t.lists.join(o), "mine").unwrap());
        let a = t.file("a.txt", "a");
        let file = t.bin_all(Of::Chosen, &[(&a, "1.txt")]);
        assert_eq!(held(&t.lists).0, LISTS as u64);
        assert!(file.exists() && name(60).exists() && !name(11).exists() && name(12).exists());
        assert_eq!(too_many(vec![("new".into(), MOST + 1), ("old".into(), 1)]), [PathBuf::from("old")]);
        fs::write(name(60).with_extension("new"), "cut off").unwrap();
        forget(&t.lists).unwrap();
        assert_eq!(held(&t.lists), (0, 0));
        let mut left: Vec<_> = fs::read_dir(&t.lists).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "lock").collect();
        left.sort_unstable();
        let mut others = others;
        others.sort_unstable();
        assert_eq!(left, others);
        // what lies in the bin stays there
        assert_eq!(t.in_bin(), ["$I1.txt", "$R1.txt"]);
        // nothing went: nothing is written
        assert_eq!(Writing::new(&t.from, Of::Chosen).unwrap().end(), None);
    }
}
