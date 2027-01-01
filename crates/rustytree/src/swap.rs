//! The update of RustyTree itself, only after somebody pressed "Update": the newer version is fetched, looked at, put in the place of this
//! one and started. An add-on never comes here: rustyfiles updates it.
//!
//! WHAT IS TRUSTED: only the zip of a release of `gad-ass/rustytree`, asked for over HTTPS at an address made here from the number of the
//! version, whose size and SHA-256 are those GitHub names for it. (That finds a damaged file. Whoever could publish a release there could
//! also publish its sum.) Out of the zip comes one file, by its name, and never a path. It has to be a RustyTree for this kind of processor,
//! with just the version that was announced, newer than this one.
//!
//! WHAT IS WRITTEN: beside the program `rustytree.exe.new`, and `rustytree.exe.old` until the new one has shown its window. Both are written
//! down before (`updates`), and no other file is ever taken away. What fails on the way leaves the old program where it was.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_EXISTS, ERROR_SHARING_VIOLATION, ERROR_WRITE_PROTECT, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{CreateHardLinkW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
use windows_sys::Win32::System::Threading::{CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject};

use crate::fetch::{self, Bad, Fetch, Part, Sum};
use crate::updates::{self, Number};

/// The program in the zip, and the only name it is updated under: under another one somebody may have put it aside on purpose.
pub const EXE: &str = "rustytree.exe";
const ARCH: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
/// What the head of a program says about its processor.
const MACHINE: u16 = if cfg!(target_arch = "aarch64") { 0xAA64 } else { 0x8664 };
/// Of the zip, and of the program in it. None was ever near it.
const MOST: u64 = 80 << 20;
/// The words about a release are in the answer too.
const LONGEST: usize = 1 << 20;
/// In all: a server that sends a little now and then is not waited for forever.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// The new one has shown its window by then; if it still runs, it is only slow.
const START: Duration = Duration::from_secs(60);

/// Why it did not come to it.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    Fetch(Bad),
    /// The program has another name than ours.
    Named,
    /// Another window of it is open, or is updating it.
    Others,
    /// Nothing may be written there.
    NoRight,
}

impl From<Bad> for Why {
    fn from(b: Bad) -> Why {
        Why::Fetch(b)
    }
}

impl From<io::Error> for Why {
    fn from(e: io::Error) -> Why {
        match e.raw_os_error().map(|c| c as u32) {
            Some(ERROR_ACCESS_DENIED | ERROR_WRITE_PROTECT) => Why::NoRight,
            Some(ERROR_SHARING_VIOLATION) => Why::Others,
            _ => Why::Fetch(e.into()),
        }
    }
}

fn damaged(what: impl Into<String>) -> Why {
    Why::Fetch(Bad::Damaged(what.into()))
}

fn zip_name(n: Number) -> String {
    format!("rustytree-{n}-{ARCH}.zip")
}

/// What GitHub says about the release, and the file itself.
fn release_url(n: Number) -> String {
    format!("https://api.github.com/repos/gad-ass/rustytree/releases/tags/v{n}")
}

fn zip_url(n: Number) -> String {
    format!("https://github.com/gad-ass/rustytree/releases/download/v{n}/{}", zip_name(n))
}

/// The size and the SHA-256 of the file for this computer; no address is taken from there. `None` when anything is not as it should be.
fn promised(page: &[u8], n: Number) -> Option<(u64, String)> {
    let v: serde_json::Value = serde_json::from_slice(page).ok()?;
    if v["tag_name"].as_str()? != format!("v{n}") {
        return None;
    }
    let name = zip_name(n);
    let a = v["assets"].as_array()?.iter().find(|a| a["name"] == name.as_str())?;
    let sum = a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let size = a["size"].as_u64()?;
    (sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) && (1..=MOST).contains(&size)).then_some((size, sum))
}

/// `rustytree.exe.new` or `.old`, beside it.
fn beside(exe: &Path, what: &str) -> PathBuf {
    let mut p = OsString::from(exe);
    p.push(".");
    p.push(what);
    p.into()
}

/// A newer version that was looked at and lies beside the program.
#[derive(Debug)]
pub struct Ready {
    exe: PathBuf,
}

/// Fetches it and looks at it. The program itself is not touched yet. Not on the interface thread, like all here.
pub fn prepare(n: Number, f: &Fetch) -> Result<Ready, Why> {
    prepare_at(&std::env::current_exe()?, n, Number::own(), f, get)
}

#[cfg(not(feature = "trial_bin"))]
fn get(url: &str, part: Part) -> Result<(), Bad> {
    if url.starts_with("https://api.github.com/") { fetch::ask(url, part) } else { fetch::from_github(url, part) }
}

/// In a trial the files of a folder are the release, and nobody is asked: `release.json` and the zip.
#[cfg(feature = "trial_bin")]
fn get(url: &str, part: Part) -> Result<(), Bad> {
    let _ = (fetch::from_github, fetch::ask);
    let from = PathBuf::from(std::env::var_os("RUSTYTREE_TRIAL_RELEASE").ok_or(Bad::NoServer)?);
    let name = if url.starts_with("https://api.github.com/") { "release.json" } else { url.rsplit('/').next().unwrap_or_default() };
    let all = fs::read(from.join(name)).map_err(|_| Bad::NoServer)?;
    all.chunks((all.len() / 40).max(1)).try_for_each(|c| {
        if all.len() > 100_000 {
            std::thread::sleep(Duration::from_millis(std::env::var("RUSTYTREE_TRIAL_NET").ok().and_then(|d| d.parse().ok()).unwrap_or(50)));
        }
        part(c)
    })
}

/// Whether another window of this very program is open. (Another copy of it, in another folder, is none of it.)
fn has_others(exe: &Path) -> bool {
    crate::win::others_of(exe)
}

fn prepare_at(exe: &Path, n: Number, own: Number, f: &Fetch, get: impl Fn(&str, Part) -> Result<(), Bad>) -> Result<Ready, Why> {
    if !exe.file_name().is_some_and(|f| f.eq_ignore_ascii_case(EXE)) {
        return Err(Why::Named);
    }
    if n <= own {
        return Err(damaged(n.to_string()));
    }
    if fs::metadata(exe)?.permissions().readonly() {
        return Err(Why::NoRight);
    }
    if has_others(exe) {
        return Err(Why::Others);
    }
    let (new, old) = (beside(exe, "new"), beside(exe, "old"));
    for p in [&new, &old] {
        // (one an earlier update left behind goes; one that is not ours stays, and so does everything else)
        if p.symlink_metadata().is_ok() {
            if !updates::is_noted(exe) {
                return Err(Why::Fetch(Bad::Other(format!("{}: {}", io::Error::from_raw_os_error(ERROR_FILE_EXISTS as i32), p.display()))));
            }
            fs::remove_file(p)?;
        }
    }
    updates::note(exe, true).ok_or_else(|| io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32))?;
    let r = bring(&new, n, f, &get);
    if r.is_err() {
        let _ = fs::remove_file(&new);
        updates::note(exe, false);
    }
    r.map(|_| Ready { exe: exe.into() })
}

/// From the first byte to `rustytree.exe.new`, which is held open all the while: a second window that wants the same finds it taken, and
/// where nothing may be written that is known before anything is fetched. (First the zip is in it, and then what was in the zip: what was
/// looked at cannot be changed by anybody before it is unpacked.)
fn bring(new: &Path, n: Number, f: &Fetch, get: impl Fn(&str, Part) -> Result<(), Bad>) -> Result<(), Why> {
    let mut file = OpenOptions::new().read(true).write(true).create_new(true).share_mode(0).open(new)?;
    let from = Instant::now();
    let go_on = || if from.elapsed() > PATIENCE { Err(Bad::NoServer) } else { f.go_on() };
    let mut page = Vec::new();
    get(&release_url(n), &mut |part| {
        page.extend_from_slice(part);
        if page.len() > LONGEST { Err(Bad::Damaged("github.com".into())) } else { go_on() }
    })?;
    let name = zip_name(n);
    let (size, sum) = promised(&page, n).ok_or_else(|| damaged(format!("{name}, SHA-256")))?;
    f.expects(n.to_string(), size);
    let (mut came, mut summed) = (0, Sum::new()?);
    get(&zip_url(n), &mut |part| {
        came += part.len() as u64;
        if came > size {
            return Err(Bad::Damaged(format!("{name}, > {size}")));
        }
        summed.add(part)?;
        file.write_all(part)?;
        f.came(came);
        go_on()
    })?;
    if came != size || summed.end()? != sum {
        return Err(damaged(format!("{name}, SHA-256")));
    }
    f.checks();
    let program = unpack(&mut file)?;
    if machine(&program) != Some(MACHINE) {
        return Err(damaged(format!("{EXE}, {ARCH}")));
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(&program)?;
    file.sync_all()?;
    drop(file);
    if crate::preview::version_of_rustytree(new).and_then(Number::of) != Some(n) {
        return Err(damaged(format!("{EXE}, {n}")));
    }
    Ok(f.go_on()?)
}

/// The one file that is meant, out of the zip. Windows' own program reads it and hands it over: it writes nothing anywhere.
fn unpack(zip: &mut File) -> Result<Vec<u8>, Why> {
    zip.rewind()?;
    // (a file and no pipe: it goes back and forth in it)
    let mut c = Command::new(fetch::tar()).args(["-xOf", "-", EXE]).stdin(Stdio::from(zip.try_clone()?)).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()?;
    let mut out = Vec::new();
    // (let go after it: if there is more than that, it ends because nobody listens)
    let read = c.stdout.take().map_or(Ok(0), |from| from.take(MOST + 1).read_to_end(&mut out));
    let end = c.wait()?;
    read?;
    if end.success() && !out.is_empty() && out.len() as u64 <= MOST { Ok(out) } else { Err(damaged(EXE)) }
}

/// The kind of processor a program is for; `None` for what is no program.
fn machine(exe: &[u8]) -> Option<u16> {
    let at = u32::from_le_bytes(exe.get(0x3c..0x40)?.try_into().ok()?) as usize;
    let head = exe.get(at..at.checked_add(6)?)?;
    (exe.starts_with(b"MZ") && head.starts_with(b"PE\0\0")).then(|| u16::from_le_bytes([head[4], head[5]]))
}

// ---- the two change places

/// The steps of it, so that a test can let each of them fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The old one gets a second name.
    Link,
    /// Or, where a file can have only one, another one.
    Aside,
    /// The new one takes the name.
    Place,
    Start,
}

type Try<'a> = &'a dyn Fn(Step) -> io::Result<()>;

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// Gives it that name. `over`: in one step with taking it from the one that has it; else such a one is in the way.
fn rename(from: &Path, to: &Path, over: bool) -> io::Result<()> {
    let how = MOVEFILE_WRITE_THROUGH | if over { MOVEFILE_REPLACE_EXISTING } else { 0 };
    if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), how) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// A moment later it often works: whatever looks at new programs holds them for that long.
fn patiently(tries: u32, mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 1..tries {
        if f().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    f()
}

/// The new one gets the name of the program, and the old one is `.old`. After an error everything is as before.
fn change(exe: &Path, tries: u32, at: Try) -> io::Result<()> {
    let (new, old) = (beside(exe, "new"), beside(exe, "old"));
    // (Windows lets a running program be replaced as long as it has a second name. So there is no moment without a program under this name,
    // whenever the power should fail)
    let link = || {
        at(Step::Link)?;
        if unsafe { CreateHardLinkW(wide(&old).as_ptr(), wide(exe).as_ptr(), null()) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    };
    if link().is_ok() {
        return patiently(tries, || at(Step::Place).and_then(|_| rename(&new, exe, true))).inspect_err(|_| _ = fs::remove_file(&old));
    }
    // (a memory stick knows no second names)
    at(Step::Aside)?;
    rename(exe, &old, false)?;
    patiently(tries, || at(Step::Place).and_then(|_| rename(&new, exe, false))).inspect_err(|_| _ = patiently(20, || rename(&old, exe, false)))
}

/// The old one takes its name back, from one that did not start.
fn change_back(exe: &Path) -> io::Result<()> {
    patiently(20, || rename(&beside(exe, "old"), exe, true))
}

/// It was stopped after all.
pub fn leave(r: Ready) -> Result<(), Why> {
    let _ = fs::remove_file(beside(&r.exe, "new"));
    updates::note(&r.exe, false);
    Err(Why::Fetch(Bad::Stopped))
}

/// Puts it in place and starts it for that folder. Once this is `Ok` the new one shows its window, and this one has to end.
pub fn finish(r: Ready, folder: Option<&Path>) -> Result<(), Why> {
    let start = || Ok(Box::new(Started::new(&r.exe, folder)?) as Box<dyn New>);
    finish_at(&r.exe, 20, &|_| Ok(()), &start)
}

fn finish_at(exe: &Path, tries: u32, at: Try, start: &dyn Fn() -> io::Result<Box<dyn New>>) -> Result<(), Why> {
    let give_up = |why| {
        let _ = fs::remove_file(beside(exe, "new"));
        updates::note(exe, false);
        Err(why)
    };
    // (one may have been opened while it came)
    if has_others(exe) {
        return give_up(Why::Others);
    }
    if let Err(e) = change(exe, tries, at) {
        return give_up(e.into());
    }
    let r = at(Step::Start).and_then(|_| start()).and_then(|mut new| new.shows_up());
    let Err(e) = r else { return Ok(()) };
    match change_back(exe) {
        Ok(()) => give_up(e.into()),
        // (both stay, and stay written down)
        Err(e) => Err(e.into()),
    }
}

/// The new one, started.
trait New {
    /// Waits for its window.
    fn shows_up(&mut self) -> io::Result<()>;
}

/// An event of Windows, with a name both programs know.
struct Mark(HANDLE);

impl Drop for Mark {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn mark_name(id: u32) -> Vec<u16> {
    format!("Local\\RustyTree updated by {id}\0").encode_utf16().collect()
}

struct Started(Child, Mark);

impl Started {
    fn new(exe: &Path, folder: Option<&Path>) -> io::Result<Started> {
        let id = std::process::id();
        let h = unsafe { CreateEventW(null(), 1, 0, mark_name(id).as_ptr()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mark = Mark(h);
        // (one word: a version that does not know it passes over it)
        let child = Command::new(exe).args(folder).arg(format!("--updated={id}")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        Ok(Started(child, mark))
    }
}

impl New for Started {
    fn shows_up(&mut self) -> io::Result<()> {
        let from = Instant::now();
        loop {
            if unsafe { WaitForSingleObject(self.1.0, 50) } == WAIT_OBJECT_0 {
                return Ok(());
            }
            if let Some(end) = self.0.try_wait()? {
                return Err(io::Error::other(format!("{EXE}: {end}")));
            }
            if from.elapsed() > START {
                return Ok(());
            }
        }
    }
}

// ---- in the new one

/// Its window is there: whoever started it can end.
pub fn shown(id: u32) {
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, mark_name(id).as_ptr());
        if !h.is_null() {
            SetEvent(h);
            CloseHandle(h);
        }
    }
}

/// At a start that went well: what an update of this program left beside it goes, and only if it was written down.
pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        tidy_at(&exe, 120);
    }
}

fn tidy_at(exe: &Path, tries: u32) {
    if !updates::is_noted(exe) {
        return;
    }
    let gone = |p: PathBuf| match fs::remove_file(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    // (held open: another window is fetching one just now, and looks after both)
    if gone(beside(exe, "new")).is_err() {
        return;
    }
    // (the old one may need a while to end)
    if patiently(tries, || gone(beside(exe, "old"))).is_ok() {
        updates::note(exe, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    /// A folder with a program in it, and settings of its own. (They are one file for all tests, so one test at a time.)
    struct Place(PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static NR: AtomicU32 = AtomicU32::new(0);

    impl Place {
        fn new() -> Place {
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let d = std::env::temp_dir().join(format!("rustytree-swap-{}-{}", std::process::id(), NR.fetch_add(1, Relaxed)));
            fs::create_dir_all(&d).unwrap();
            updates::tests_note_in(Some(d.join("updates.json")));
            fs::write(d.join(EXE), OLD).unwrap();
            Place(d, one)
        }
        fn exe(&self) -> PathBuf {
            self.0.join(EXE)
        }
        /// The files of it, without the settings.
        fn files(&self) -> Vec<(String, Vec<u8>)> {
            let mut all: Vec<_> = fs::read_dir(&self.0).unwrap().flatten().filter(|e| e.file_name() != "updates.json").map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap())).collect();
            all.sort();
            all
        }
        fn is_as_before(&self) -> bool {
            self.files() == [(EXE.to_string(), OLD.to_vec())] && !updates::is_noted(&self.exe())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            updates::tests_note_in(None);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const OLD: &[u8] = b"the old program";
    const NEW: &[u8] = b"the new program";

    fn n(s: &str) -> Number {
        Number::read(s).unwrap()
    }

    fn sum_of(b: &[u8]) -> String {
        let mut s = Sum::new().unwrap();
        s.add(b).unwrap();
        s.end().unwrap()
    }

    fn page(v: &str, zip: &[u8]) -> String {
        format!(r#"{{"tag_name":"v{v}","assets":[{{"name":"rustytree-{v}-{ARCH}.zip.sha256","size":1}},{{"name":"rustytree-{v}-{ARCH}.zip","size":{},"digest":"sha256:{}","browser_download_url":"https://example.com/x.zip"}}]}}"#, zip.len(), sum_of(zip))
    }

    /// A zip with these files in it, made the way the releases are.
    fn zip(dir: &Path, files: &[(&str, &[u8])]) -> Vec<u8> {
        let from = dir.join("zip-of");
        let _ = fs::remove_dir_all(&from);
        fs::create_dir_all(&from).unwrap();
        for (name, what) in files {
            fs::create_dir_all(from.join(name).parent().unwrap()).unwrap();
            fs::write(from.join(name), what).unwrap();
        }
        let to = dir.join("made.zip");
        let _ = fs::remove_file(&to);
        assert!(Command::new(fetch::tar()).args(["-a", "-cf"]).arg(&to).arg("-C").arg(&from).args(files.iter().map(|f| f.0)).status().unwrap().success());
        let all = fs::read(&to).unwrap();
        fs::remove_dir_all(&from).unwrap();
        fs::remove_file(&to).unwrap();
        all
    }

    /// This test program itself is for the right processor, but it has no version of a RustyTree; the real one is tried in a window.
    fn own_program() -> Vec<u8> {
        fs::read(std::env::current_exe().unwrap()).unwrap()
    }

    #[test]
    fn only_the_sum_and_the_size_are_taken_from_what_github_says() {
        let zip = b"abc";
        assert_eq!(promised(page("2701.5.1", zip).as_bytes(), n("2701.5.1")), Some((3, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into())));
        assert_eq!((release_url(n("2701.5.1")).as_str(), zip_url(n("2701.05.01"))), ("https://api.github.com/repos/gad-ass/rustytree/releases/tags/v2701.5.1", format!("https://github.com/gad-ass/rustytree/releases/download/v2701.5.1/rustytree-2701.5.1-{ARCH}.zip")));
        let p = page("2701.5.1", zip);
        for bad in [p.replace("\"v2701.5.1\"", "\"v2701.5.2\""), p.replace("sha256:", "md5:"), p.replace("sha256:b", "sha256:"), p.replace("\"size\":3", "\"size\":0"), p.replace("\"size\":3", "\"size\":99999999999"), p.replace(ARCH, "mips"), p.replace("\"digest\"", "\"x\""), "{}".into(), "no".into()] {
            assert_eq!(promised(bad.as_bytes(), n("2701.5.1")), None, "{bad}");
        }
    }

    #[test]
    fn a_program_says_which_processor_it_is_for() {
        let own = own_program();
        assert_eq!(machine(&own), Some(MACHINE));
        for bad in [&own[..0x3c], &own[..0x40], b"", b"MZ", &own[1..]] {
            assert_eq!(machine(bad), None);
        }
        let mut odd = own[..0x200].to_vec();
        odd[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(machine(&odd), None);
    }

    #[test]
    fn one_file_comes_out_of_the_zip_and_nothing_is_written() {
        let p = Place::new();
        let z = zip(&p.0, &[("LICENSE", b"words"), (EXE, NEW), ("more/rustytree.exe", b"another")]);
        let unpack = |zip: &[u8]| {
            let at = p.0.join("x.zip");
            let mut f = OpenOptions::new().read(true).write(true).create_new(true).share_mode(0).open(&at).unwrap();
            f.write_all(zip).unwrap();
            let r = super::unpack(&mut f);
            drop(f);
            fs::remove_file(at).unwrap();
            r
        };
        assert_eq!(unpack(&z).unwrap(), NEW);
        for bad in [zip(&p.0, &[("LICENSE", b"words")]), zip(&p.0, &[("more/rustytree.exe", b"another")]), b"no zip".to_vec(), z[..z.len() / 2].to_vec(), Vec::new()] {
            assert!(matches!(unpack(&bad), Err(Why::Fetch(Bad::Damaged(_)))));
        }
        assert!(p.is_as_before());
    }

    #[test]
    fn what_is_not_as_promised_is_never_put_beside_the_program() {
        let p = Place::new();
        let (own, newer) = (n("2701.1.2"), n("2701.5.1"));
        let asked = RefCell::new(Vec::new());
        let go = |v: Number, page: &str, zip: &[u8], f: &Fetch| {
            asked.borrow_mut().clear();
            prepare_at(&p.exe(), v, own, f, |u, part| {
                asked.borrow_mut().push(u.to_string());
                // (while it comes the place is taken, and that is written down)
                assert!(beside(&p.exe(), "new").exists() && updates::is_noted(&p.exe()));
                if u.starts_with("https://api.") { part(page.as_bytes()) } else { zip.chunks(1 << 16).try_for_each(part) }
            }).map(|_| ())
        };
        let good = zip(&p.0, &[(EXE, &own_program())]);
        let said = page("2701.5.1", &good);
        // the same version and an older one: not even asked for
        for v in [own, n("2612.31.9")] {
            assert!(go(v, &said, &good, &Fetch::default()).is_err() && asked.borrow().is_empty());
        }
        // no sum, and one for another version: the file is not asked for
        assert!(go(newer, "{}", &good, &Fetch::default()).is_err() && asked.borrow().len() == 1);
        assert!(go(newer, &page("2701.5.2", &good), &good, &Fetch::default()).is_err() && asked.borrow().len() == 1);
        // one byte differs, one is missing, one too many
        let mut other = good.clone();
        other[100] ^= 1;
        for bad in [&other[..], &good[1..], &[&good[..], b"x"].concat()] {
            assert!(matches!(go(newer, &said, bad, &Fetch::default()), Err(Why::Fetch(Bad::Damaged(_)))));
            assert!(p.is_as_before());
        }
        // for another processor
        let mut exe = own_program();
        let at = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
        exe[at + 4..at + 6].copy_from_slice(&0x014cu16.to_le_bytes());
        let z = zip(&p.0, &[(EXE, &exe)]);
        assert_eq!(go(newer, &page("2701.5.1", &z), &z, &Fetch::default()), Err(damaged(format!("{EXE}, {ARCH}"))));
        // a program that is no RustyTree, or another version than was said
        assert_eq!(go(newer, &said, &good, &Fetch::default()), Err(damaged(format!("{EXE}, 2701.5.1"))));
        assert_eq!(*asked.borrow(), [release_url(newer), zip_url(newer)]);
        assert!(p.is_as_before());
        // stopped, and the connection breaks in the middle
        let f = Fetch::default();
        f.stop();
        assert_eq!(go(newer, &said, &good, &f), Err(Why::Fetch(Bad::Stopped)));
        let r = prepare_at(&p.exe(), newer, own, &Fetch::default(), |u, part| {
            if u.starts_with("https://api.") { part(said.as_bytes()) } else { part(&good[..good.len() / 2]).and(Err(Bad::NoServer)) }
        });
        assert_eq!(r.map(|_| ()), Err(Why::Fetch(Bad::NoServer)));
        assert!(p.is_as_before());
    }

    #[test]
    fn where_it_cannot_be_written_nothing_is_fetched() {
        let p = Place::new();
        let go = |exe: &Path| prepare_at(exe, n("2701.5.1"), n("2701.1.2"), &Fetch::default(), |_, _| panic!("nothing is asked for")).map(|_| ());
        // another name
        let named = p.0.join("rustytree-old.exe");
        fs::write(&named, OLD).unwrap();
        assert_eq!(go(&named), Err(Why::Named));
        fs::remove_file(&named).unwrap();
        // read only
        let mut r = fs::metadata(p.exe()).unwrap().permissions();
        r.set_readonly(true);
        fs::set_permissions(p.exe(), r.clone()).unwrap();
        assert_eq!(go(&p.exe()), Err(Why::NoRight));
        #[allow(clippy::permissions_set_readonly_false)]
        r.set_readonly(false);
        fs::set_permissions(p.exe(), r).unwrap();
        assert!(p.is_as_before());
        // a file of somebody else has one of the names: it stays
        for what in ["new", "old"] {
            fs::write(beside(&p.exe(), what), "mine").unwrap();
            assert!(matches!(go(&p.exe()), Err(Why::Fetch(Bad::Other(_)))));
            assert_eq!(fs::read(beside(&p.exe(), what)).unwrap(), b"mine");
            fs::remove_file(beside(&p.exe(), what)).unwrap();
        }
        // another window is fetching it already
        updates::note(&p.exe(), true).unwrap();
        let held = OpenOptions::new().write(true).create_new(true).share_mode(0).open(beside(&p.exe(), "new")).unwrap();
        assert_eq!(go(&p.exe()), Err(Why::Others));
        // (and a start does not take it away from it)
        tidy_at(&p.exe(), 1);
        assert!(beside(&p.exe(), "new").exists() && updates::is_noted(&p.exe()));
        drop(held);
        tidy_at(&p.exe(), 1);
        assert!(p.is_as_before());
    }

    /// The new one, which shows its window or does not.
    struct Pretended(bool);
    impl New for Pretended {
        fn shows_up(&mut self) -> io::Result<()> {
            if self.0 { Ok(()) } else { Err(io::Error::other("it ended")) }
        }
    }

    fn lay(p: &Place) {
        updates::note(&p.exe(), true).unwrap();
        fs::write(beside(&p.exe(), "new"), NEW).unwrap();
    }

    #[test]
    fn the_old_program_is_back_whichever_step_fails() {
        let no = || Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32));
        for fails in [&[Step::Place][..], &[Step::Link, Step::Aside], &[Step::Link, Step::Place], &[Step::Start], &[Step::Link, Step::Start]] {
            let p = Place::new();
            lay(&p);
            let r = finish_at(&p.exe(), 2, &|s| if fails.contains(&s) { no() } else { Ok(()) }, &|| Ok(Box::new(Pretended(true))));
            assert_eq!(r, Err(Why::NoRight), "{fails:?}");
            assert!(p.is_as_before(), "{fails:?}: {:?}", p.files());
        }
        // it starts and ends again at once
        for fails in [&[][..], &[Step::Link]] {
            let p = Place::new();
            lay(&p);
            assert!(finish_at(&p.exe(), 2, &|s| if fails.contains(&s) { no() } else { Ok(()) }, &|| Ok(Box::new(Pretended(false)))).is_err());
            assert!(p.is_as_before());
        }
    }

    #[test]
    fn the_new_program_takes_the_place_and_the_old_one_goes_at_its_start() {
        for links in [true, false] {
            let p = Place::new();
            lay(&p);
            let at = |s| if s == Step::Link && !links { Err(io::Error::from_raw_os_error(1)) } else { Ok(()) };
            finish_at(&p.exe(), 2, &at, &|| Ok(Box::new(Pretended(true)))).unwrap();
            assert_eq!(p.files(), [(EXE.to_string(), NEW.to_vec()), (format!("{EXE}.old"), OLD.to_vec())]);
            // (the old one still runs for a moment)
            let held = OpenOptions::new().read(true).share_mode(1).open(beside(&p.exe(), "old")).unwrap();
            tidy_at(&p.exe(), 1);
            assert_eq!((p.files().len(), updates::is_noted(&p.exe())), (2, true));
            drop(held);
            tidy_at(&p.exe(), 1);
            assert_eq!((p.files(), updates::is_noted(&p.exe())), (vec![(EXE.to_string(), NEW.to_vec())], false));
            // one that was not written down is not ours
            fs::write(beside(&p.exe(), "old"), "mine").unwrap();
            tidy_at(&p.exe(), 1);
            assert_eq!(fs::read(beside(&p.exe(), "old")).unwrap(), b"mine");
        }
    }

    #[test]
    fn whenever_the_power_fails_there_is_a_program() {
        // after each step everything stops: no error is handled any more
        for stops in [Step::Link, Step::Place, Step::Start] {
            let p = Place::new();
            lay(&p);
            let seen = Cell::new(false);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finish_at(&p.exe(), 1, &|s| {
                if s == stops {
                    seen.set(true);
                    // (what follows does not run, as when the power fails)
                    std::panic::resume_unwind(Box::new(()));
                }
                Ok(())
            }, &|| Ok(Box::new(Pretended(true))))));
            assert!(r.is_err() && seen.get());
            let there = fs::read(p.exe()).unwrap();
            assert_eq!(there, if stops == Step::Start { NEW } else { OLD });
            // the next start tidies up, whichever of them it is
            tidy_at(&p.exe(), 1);
            assert_eq!((p.files(), updates::is_noted(&p.exe())), (vec![(EXE.to_string(), there)], false));
        }
    }

    #[test]
    fn a_running_program_is_replaced_without_a_moment_without_one() {
        let p = Place::new();
        fs::copy(r"C:\Windows\System32\PING.EXE", p.exe()).unwrap();
        lay(&p);
        let mut c = Command::new(p.exe()).args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).creation_flags(0x0800_0000).spawn().unwrap();
        // it is another process of that very program, so a window of it would be told of
        assert!(has_others(&p.exe()) && !has_others(&p.0.join("other.exe")));
        change(&p.exe(), 1, &|s| if s == Step::Aside { panic!("the way without a second name") } else { Ok(()) }).unwrap();
        assert!(c.try_wait().unwrap().is_none());
        assert_eq!(fs::read(p.exe()).unwrap(), NEW);
        // it cannot be taken away while it runs
        tidy_at(&p.exe(), 1);
        assert!(beside(&p.exe(), "old").exists());
        c.kill().unwrap();
        c.wait().unwrap();
        tidy_at(&p.exe(), 8);
        assert!(!beside(&p.exe(), "old").exists());
    }

    /// Since RustyTree updates itself, everybody's program comes from a release.
    #[test]
    fn what_builds_a_release_cannot_write_to_the_repository() {
        let all = include_str!("../../../.github/workflows/release.yml").replace('\r', "");
        let (head, jobs) = all.split_once("\njobs:\n").unwrap();
        let (build, publish) = jobs.split_once("\n  publish:\n").unwrap();
        assert!(head.contains("\npermissions:\n  contents: read") && !head.contains(": write") && !build.contains("permissions:"));
        assert_eq!((publish.matches(": write").count(), publish.matches("    permissions:\n      contents: write\n").count()), (1, 1));
    }

    #[test]
    fn errors_are_told_apart() {
        let of = |c: u32| Why::from(io::Error::from_raw_os_error(c as i32));
        assert_eq!([of(ERROR_ACCESS_DENIED), of(ERROR_WRITE_PROTECT), of(ERROR_SHARING_VIOLATION)], [Why::NoRight, Why::NoRight, Why::Others]);
        // (a full disk, in Windows' words)
        assert!(matches!(of(112), Why::Fetch(Bad::Other(w)) if !w.is_empty()));
    }
}
