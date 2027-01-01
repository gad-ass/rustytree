//! Says that something under a folder changed. Windows wakes the thread for it; between changes it sleeps and takes no time.
//!
//! Only that there was a change is kept, not what it was: the answer to it is a new scan, so a change that was lost (Windows drops them
//! when there are too many at once) costs nothing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

use crate::sys::{self, Handle};

#[derive(Default)]
struct Seen {
    changes: AtomicU64,
    ended: AtomicBool,
    /// Which change was the first, where Windows said so.
    first: Mutex<Option<PathBuf>>,
    /// What the program itself removes, below the folder: that is no news.
    own: Mutex<Vec<PathBuf>>,
    /// What the program itself puts there, each once: that is none either.
    coming: Mutex<HashSet<PathBuf>>,
}

impl Seen {
    fn own(&self) -> std::sync::MutexGuard<'_, Vec<PathBuf>> {
        self.own.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn coming(&self) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
        self.coming.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Ends when it is dropped.
pub struct Watch {
    root: PathBuf,
    seen: Arc<Seen>,
    stop: Arc<Handle>,
}

fn event() -> Option<Handle> {
    let h = unsafe { CreateEventW(null(), 0, 0, null()) };
    (!h.is_null()).then_some(Handle(h))
}

impl Watch {
    /// `None` where Windows cannot do it: some network drives and other file systems.
    pub fn start(root: &Path) -> Option<Watch> {
        let path = sys::long(root);
        // (it may be deleted and renamed while it is watched)
        let h = unsafe { CreateFileW(path.as_ptr(), FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, null_mut()) };
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let dir = Handle(h);
        let (stop, ready) = (Arc::new(event()?), event()?);
        let seen = Arc::new(Seen::default());
        let (s, st, drive) = (seen.clone(), stop.clone(), root.parent().is_none());
        // (asked on its own thread: Windows drops a question when the thread that asked it ends)
        let (says, hears) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("rustytree-watch".into()).spawn(move || {
            let first = Reading::ask(dir, ready);
            let _ = says.send(first.is_some());
            if let Some(first) = first {
                run(first, &st, &s, drive);
            }
        }).ok()?;
        hears.recv().is_ok_and(|on| on).then(|| Watch { root: root.to_path_buf(), seen, stop })
    }

    /// Grows with the changes; how many there were it does not say.
    pub fn changes(&self) -> u64 {
        self.seen.changes.load(Relaxed)
    }

    /// What changed first since [`forget_first`](Self::forget_first), as far as it is known.
    pub fn first(&self) -> Option<PathBuf> {
        self.seen.first.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| self.root.join(p))
    }

    pub fn forget_first(&self) {
        self.seen.first.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// Windows says no more: the folder itself is gone, or its drive.
    pub fn has_ended(&self) -> bool {
        self.seen.ended.load(Relaxed)
    }

    /// This program is about to remove it.
    pub fn is_own(&self, path: &Path) {
        if let Ok(p) = path.strip_prefix(&self.root) {
            self.seen.own().push(p.to_path_buf());
        }
    }

    /// This program is about to put these there.
    pub fn brings(&self, paths: &[PathBuf]) {
        let coming: HashSet<PathBuf> = paths.iter().filter_map(|p| p.strip_prefix(&self.root).ok()).map(Path::to_path_buf).collect();
        // (whoever removes one of them then is somebody else. One lock after the other: the thread that hears them takes both)
        self.seen.own().retain(|o| !coming.contains(o));
        self.seen.coming().extend(coming);
    }

    /// Something that this program did is not in the scan: it is news all the same.
    pub fn tell(&self, path: &Path) {
        if let Ok(p) = path.strip_prefix(&self.root) {
            self.seen.first.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| p.to_path_buf());
            self.seen.changes.fetch_add(1, Relaxed);
        }
    }

    /// It put these there after all not.
    pub fn did_not_bring(&self, paths: &[PathBuf]) {
        let mut coming = self.seen.coming();
        paths.iter().filter_map(|p| p.strip_prefix(&self.root).ok()).for_each(|p| _ = coming.remove(p));
    }

    /// These were not removed after all.
    pub fn are_not_own(&self, paths: &[PathBuf]) {
        let left: std::collections::HashSet<&Path> = paths.iter().filter_map(|p| p.strip_prefix(&self.root).ok()).collect();
        self.seen.own().retain(|o| !left.contains(o.as_path()));
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop.0) };
    }
}

/// A question to Windows that is not answered yet. Windows writes into the buffer until then, so both stay where they are, and the
/// buffer is let go only once the answer is there.
struct Reading {
    dir: Handle,
    ready: Handle,
    over: Box<OVERLAPPED>,
    /// (more than 64 KB fails on network drives; `u32` for the alignment Windows wants)
    buffer: Box<[u32]>,
    open: bool,
}

impl Reading {
    fn ask(dir: Handle, ready: Handle) -> Option<Reading> {
        let mut r = Reading { dir, ready, over: Box::default(), buffer: vec![0; 16 * 1024 - 1].into(), open: false };
        r.again().then_some(r)
    }

    fn again(&mut self) -> bool {
        *self.over = OVERLAPPED { hEvent: self.ready.0, ..Default::default() };
        // (no "last written": a folder's own time changes with everything in it)
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE;
        let bytes = size_of_val(&*self.buffer) as u32;
        self.open = unsafe { ReadDirectoryChangesW(self.dir.0, self.buffer.as_mut_ptr().cast(), bytes, 1, what, null_mut(), &mut *self.over, None) != 0 };
        self.open
    }

    /// The answer's bytes, waited for; `None` when there will be none.
    fn answer(&mut self) -> Option<&[u8]> {
        let mut n = 0;
        let ok = unsafe { GetOverlappedResult(self.dir.0, &*self.over, &mut n, 1) != 0 };
        self.open = false;
        // SAFETY: Windows wrote `n` bytes there and is done with it
        ok.then(|| unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast(), (n as usize).min(size_of_val(&*self.buffer))) })
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if self.open {
            unsafe { CancelIoEx(self.dir.0, &*self.over) };
            self.answer();
        }
    }
}

fn run(mut r: Reading, stop: &Handle, seen: &Seen, drive: bool) {
    let both: [HANDLE; 2] = [stop.0, r.ready.0];
    loop {
        if unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, INFINITE) } != WAIT_OBJECT_0 + 1 {
            // told to stop
            return;
        }
        let Some(bytes) = r.answer() else { break };
        // (no bytes: there were too many changes to list)
        let mut news = bytes.is_empty();
        let mut own = seen.own();
        for (action, path) in changes(bytes) {
            if matches!(action, FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME) {
                if seen.coming().remove(&path) {
                    continue;
                }
                // (a new thing in the removed one's place: from here on it is somebody else's)
                own.retain(|o| !path.starts_with(o));
            }
            if is_news(action, &path, drive, &own) {
                news = true;
                seen.first.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(path);
            }
        }
        drop(own);
        if news {
            seen.changes.fetch_add(1, Relaxed);
        }
        if !r.again() {
            break;
        }
    }
    seen.changes.fetch_add(1, Relaxed);
    seen.ended.store(true, Relaxed);
}

/// The FILE_NOTIFY_INFORMATION records in `bytes`: what happened, and to which path below the folder.
fn changes(bytes: &[u8]) -> impl Iterator<Item = (u32, PathBuf)> + '_ {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let at = next?;
        let (step, action, long) = (number(at)? as usize, number(at + 4)?, number(at + 8)? as usize);
        next = (step > 0).then_some(at + step);
        let name: Vec<u16> = bytes.get(at + 12..at + 12 + long)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((action, std::os::windows::ffi::OsStringExt::from_wide(&name)))
    })
    .map(|(action, name): (u32, std::ffi::OsString)| (action, name.into()))
}

/// Whether it is worth telling. On a whole drive Windows and the programs write all the time where they keep their own things.
fn is_news(action: u32, path: &Path, drive: bool, own: &[PathBuf]) -> bool {
    let part = |i: usize| path.components().nth(i).map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default();
    if drive {
        let first = part(0);
        let system = matches!(&*first, "$recycle.bin" | "system volume information" | "windows" | "programdata" | "pagefile.sys" | "swapfile.sys" | "hiberfil.sys");
        if system || first == "users" && (part(2) == "appdata" || part(2).starts_with("ntuser.")) {
            return false;
        }
    }
    let removed = matches!(action, FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME);
    !own.iter().any(|o| path.starts_with(o) && (removed || action == FILE_ACTION_MODIFIED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("rustytree-watch-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(p.join("inside")).unwrap();
            Temp(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Waits until there are more changes than `n`, and then until they stop.
    fn more_than(w: &Watch, n: u64) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while w.changes() <= n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200));
        w.changes() > n
    }

    #[test]
    fn what_others_do_is_told() {
        let t = Temp::new("told");
        fs::write(t.0.join("a"), "1").unwrap();
        let w = Watch::start(&t.0).unwrap();
        assert_eq!(w.changes(), 0);
        let steps: [&dyn Fn(); 4] = [
            &|| fs::write(t.0.join(r"inside\b"), "22").unwrap(),
            &|| fs::rename(t.0.join("a"), t.0.join("c")).unwrap(),
            &|| fs::write(t.0.join("c"), "longer").unwrap(),
            &|| fs::remove_file(t.0.join("c")).unwrap(),
        ];
        for step in steps {
            let n = w.changes();
            step();
            assert!(more_than(&w, n));
        }
        assert!(!w.has_ended());
    }

    #[test]
    fn what_this_program_removes_is_not() {
        let t = Temp::new("own");
        fs::write(t.0.join(r"inside\b"), "22").unwrap();
        fs::write(t.0.join("a"), "1").unwrap();
        let w = Watch::start(&t.0).unwrap();
        w.is_own(&t.0.join("inside"));
        w.is_own(&t.0.join("a"));
        w.are_not_own(&[t.0.join("a")]);
        fs::remove_dir_all(t.0.join("inside")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(w.changes(), 0);
        fs::remove_file(t.0.join("a")).unwrap();
        assert!(more_than(&w, 0));
        // made again under the same name and removed by another
        let steps: [&dyn Fn(); 2] = [&|| fs::create_dir(t.0.join("inside")).unwrap(), &|| fs::remove_dir(t.0.join("inside")).unwrap()];
        for step in steps {
            let n = w.changes();
            step();
            assert!(more_than(&w, n));
        }
    }

    #[test]
    fn what_this_program_puts_there_is_none_once() {
        let t = Temp::new("brings");
        let (seen, bin) = (t.0.join("seen"), t.0.join("bin"));
        fs::create_dir_all(&seen).unwrap();
        fs::create_dir_all(bin.join("folder").join("in it")).unwrap();
        fs::write(bin.join("a"), "1").unwrap();
        let w = Watch::start(&seen).unwrap();
        let (a, folder) = (seen.join("a"), seen.join("folder"));
        w.brings(&[a.clone(), folder.clone(), seen.join("b")]);
        w.did_not_bring(&[seen.join("b")]);
        fs::rename(bin.join("a"), &a).unwrap();
        fs::rename(bin.join("folder"), &folder).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((w.changes(), w.first()), (0, None));
        // the one that did not come, and another one under the same name
        let steps: [&dyn Fn(); 3] = [&|| fs::write(seen.join("b"), "").unwrap(), &|| fs::remove_file(&a).unwrap(), &|| fs::write(&a, "").unwrap()];
        for step in steps {
            let n = w.changes();
            step();
            assert!(more_than(&w, n));
        }
    }

    /// As when versions go to the bin: folders renamed out of the watched one and thousands of single files, each named before.
    #[test]
    fn thousands_of_its_own_are_no_news_either() {
        let t = Temp::new("own-many");
        let (seen, bin) = (t.0.join("seen"), t.0.join("bin"));
        fs::create_dir_all(&bin).unwrap();
        let folders: Vec<PathBuf> = (0..40).map(|i| seen.join(format!(r"renders\shot {i}"))).collect();
        for f in &folders {
            fs::create_dir_all(f).unwrap();
            (0..100).for_each(|i| fs::write(f.join(format!("a frame with quite a long name.{i:04}.exr")), "1234").unwrap());
        }
        let files: Vec<PathBuf> = folders[20..].iter().flat_map(|f| fs::read_dir(f).unwrap().map(|e| e.unwrap().path())).collect();
        let w = Watch::start(&seen).unwrap();
        folders[..20].iter().chain(&files).for_each(|p| w.is_own(p));
        folders[..20].iter().enumerate().for_each(|(i, f)| fs::rename(f, bin.join(i.to_string())).unwrap());
        files.iter().for_each(|f| fs::remove_file(f).unwrap());
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(w.changes(), 0);
        assert_eq!(w.first(), None);
        fs::write(seen.join(r"renders\new"), "").unwrap();
        assert!(more_than(&w, 0));
        assert_eq!(w.first(), Some(seen.join(r"renders\new")));
        w.forget_first();
        assert_eq!(w.first(), None);
    }

    #[test]
    fn thousands_at_once_and_the_end_of_the_folder() {
        let t = Temp::new("many");
        let w = Watch::start(&t.0).unwrap();
        for i in 0..3000 {
            fs::write(t.0.join("inside").join(format!("a file with quite a long name, number {i}")), "").unwrap();
        }
        assert!(more_than(&w, 0) && !w.has_ended());
        let n = w.changes();
        fs::remove_dir_all(&t.0).unwrap();
        assert!(more_than(&w, n));
        assert!(Watch::start(&t.0.join("not there")).is_none());
    }

    #[test]
    fn a_drive_is_quiet_where_windows_keeps_its_things() {
        let news = |p: &str, drive| is_news(FILE_ACTION_ADDED, Path::new(p), drive, &[]);
        assert!(!news(r"Windows\Temp\x", true) && !news(r"$Recycle.Bin\S-1\x", true) && !news(r"Users\me\AppData\Local\x", true) && !news("pagefile.sys", true));
        assert!(news(r"Users\me\Desktop\x", true) && news(r"Windows\x", false) && news(r"Projects\Windows\x", true));
        // a new thing under the name of the one that was removed is news
        let own = [PathBuf::from("a")];
        assert!(is_news(FILE_ACTION_ADDED, Path::new("a"), false, &own) && !is_news(FILE_ACTION_REMOVED, Path::new(r"a\b"), false, &own) && is_news(FILE_ACTION_REMOVED, Path::new("ab"), false, &own));
    }

    #[test]
    fn half_a_record_is_no_change() {
        let mut b = Vec::new();
        for (step, action, name) in [(16u32, 1u32, "ab"), (0, 2, "c")] {
            b.extend([step, action, name.len() as u32 * 2].into_iter().flat_map(u32::to_le_bytes));
            b.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        }
        assert_eq!(changes(&b).collect::<Vec<_>>(), [(1, "ab".into()), (2, "c".into())]);
        assert_eq!((changes(&b[..b.len() - 1]).count(), changes(&b[..7]).count(), changes(&[]).count()), (1, 0, 0));
    }
}
