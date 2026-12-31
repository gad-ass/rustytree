//! A look at the chosen file with Space: rustyfiles' own preview (DirectLook), in a process of its own.
//!
//! WHY of its own: rustyfiles has one preview for itself. Sent there, our files would take the place of the one its list opened, and
//! the arrows and Delete in it would be meant for that list. So it is started with names that only this window uses
//! (`RUSTYFILES_LOOK_INSTANCE`, `RUSTYFILES_INSTANCE`): what is pressed in it comes here, and a preview of rustyfiles is never
//! touched. It ends when its last window is closed, and with this program at the latest.

use std::fs::OpenOptions;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, GetFileVersionInfoSizeW, GetFileVersionInfoW, PIPE_ACCESS_INBOUND, SECURITY_IDENTIFICATION, VS_FIXEDFILEINFO, VerQueryValueW};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};

use crate::beside::{self, Spot};
use crate::recycle;

/// The first rustyfiles whose own program is the preview too.
const FIRST: [u16; 3] = [1, 3, 3];

/// Whether this rustyfiles has the preview.
pub fn fits(p: &Path) -> bool {
    version(p).is_some_and(|v| v >= FIRST)
}

/// What the preview says, or what became of a question to it.
#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    /// Its last window is closed.
    Closed,
    /// An arrow key: the next entry (true) or the one before.
    Step(bool),
    /// Delete was pressed while it showed this.
    Delete(PathBuf),
    /// It was clicked: a Space that is held does not close it any more when it is let go.
    Used,
    /// Its button that opens the shown file in rustyfiles.
    Open(PathBuf),
    /// No rustyfiles here that has the preview.
    NoProgram,
    /// It was asked for a file that is only in the cloud: a look at it would fetch it.
    Away,
}

enum Do {
    /// Space with no preview open.
    Show(PathBuf),
    /// Space with one that is minimized: it comes back.
    Toggle(PathBuf),
    /// Something else was chosen.
    Follow(PathBuf),
    /// Closed by hand. One that was pinned in it stays.
    Close,
    /// The answer comes once its process has ended, or after a while.
    End(Option<Sender<()>>),
}

pub struct Preview {
    ask: Sender<Do>,
    shared: Arc<Shared>,
    /// What it was last told to show; `None`: it is closed.
    shown: Option<PathBuf>,
    /// By Space, and not by a choice while it was open.
    opened: bool,
}

/// What the window and the preview's threads know.
pub struct Shared {
    /// Our window.
    me: isize,
    /// The preview's process, 0 for none: nobody else is listened to.
    pub pid: AtomicU32,
    /// Its settings say that a Space held for a while closes it when it is let go.
    hold_closes: AtomicBool,
    /// Where the window that comes next is to lie; `None`: where the preview puts it.
    pub spot: Mutex<Option<Spot>>,
    /// Where somebody has put it, until this window is closed.
    pub own: Mutex<Option<beside::Box>>,
}

impl Shared {
    /// The preview's windows, the front one first, and whether each lies behind ours.
    fn windows(&self) -> Vec<(HWND, bool)> {
        struct Seen {
            pid: u32,
            me: isize,
            behind: bool,
            all: Vec<(HWND, bool)>,
        }
        unsafe extern "system" fn each(h: HWND, to: LPARAM) -> i32 {
            // (called while `EnumWindows` runs below, with what it was given)
            let s = unsafe { &mut *(to as *mut Seen) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            if h as isize == s.me {
                s.behind = true;
            } else if pid == s.pid && unsafe { IsWindowVisible(h) } != 0 {
                s.all.push((h, s.behind));
            }
            1
        }
        let mut s = Seen { pid: self.pid.load(SeqCst), me: self.me, behind: false, all: Vec::new() };
        if s.pid != 0 {
            unsafe { EnumWindows(Some(each), &mut s as *mut Seen as LPARAM) };
        }
        s.all
    }

    /// Puts the preview over our window, without the keyboard. Only while one of the two is in front: it does not come over other
    /// programs.
    fn raise(&self) {
        let all = self.windows();
        let front = unsafe { GetForegroundWindow() };
        if !front.is_null() && front as isize != self.me && all.iter().all(|w| w.0 != front) {
            return;
        }
        for &(h, _) in all.iter().rev().filter(|w| w.1 && unsafe { IsIconic(w.0) } == 0) {
            // (in and out of the windows that are always in front, as rustyfiles does it: only so Windows lets every process do it. Not
            // waited for: a preview that is busy with a file must not hold our window up)
            for at in [HWND_TOPMOST, HWND_NOTOPMOST] {
                unsafe { SetWindowPos(h, at, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
            }
        }
    }
}

impl Preview {
    /// `me`: the window it is to lie over.
    pub fn new(me: isize) -> (Preview, UnboundedReceiver<Told>) {
        let (ask, asked) = channel();
        let (tell, told) = unbounded();
        let shared = Arc::new(Shared { me, pid: AtomicU32::new(0), hold_closes: AtomicBool::new(true), spot: Mutex::new(None), own: Mutex::new(None) });
        let ours = shared.clone();
        std::thread::spawn(move || {
            // (nothing is started or opened before Space is pressed for the first time)
            if let Ok(first) = asked.recv() {
                Worker::new(tell, ours).work(first, &asked);
            }
        });
        (Preview { ask, shared, shown: None, opened: false }, told)
    }

    pub fn shown(&self) -> Option<&Path> {
        self.shown.as_deref()
    }

    /// The window it lies over.
    pub fn over(&self) -> isize {
        self.shared.me
    }

    /// Space was pressed on this entry. With the preview open it closes, whoever has the keyboard. A new one opens at `spot`.
    pub fn space(&mut self, p: PathBuf, spot: Option<Spot>) {
        if self.shown.is_some() {
            let all = self.shared.windows();
            if all.is_empty() || all.iter().any(|w| unsafe { IsIconic(w.0) } == 0) {
                return self.close();
            }
        }
        let _ = self.ask.send(if self.shown.is_some() {
            Do::Toggle(p.clone())
        } else {
            *self.shared.spot.lock().unwrap() = spot;
            Do::Show(p.clone())
        });
        (self.shown, self.opened) = (Some(p), true);
    }

    pub fn close(&mut self) {
        if self.shown.take().is_some() {
            let _ = self.ask.send(Do::Close);
        }
    }

    /// Our window came to the front, and may lie over it now.
    pub fn raise(&self) {
        if self.shown.is_some() {
            self.shared.raise();
        }
    }

    /// Where its windows lie on the screens.
    pub fn places(&self) -> Vec<beside::Box> {
        self.shared.windows().iter().filter(|w| unsafe { IsIconic(w.0) } == 0).filter_map(|w| beside::outer(w.0)).collect()
    }

    pub fn closes_after_hold(&self) -> bool {
        self.shared.hold_closes.load(SeqCst)
    }

    pub fn just_opened(&self) -> bool {
        self.opened
    }

    pub fn follow(&mut self, p: PathBuf) {
        let _ = self.ask.send(Do::Follow(p.clone()));
        (self.shown, self.opened) = (Some(p), false);
    }

    pub fn end(&mut self) {
        if self.shown.take().is_some() {
            let _ = self.ask.send(Do::End(None));
        }
    }

    /// Closes it before something is moved: it may hold the very file open.
    pub fn let_go(&mut self) -> LetGo {
        LetGo(self.shown.take().map(|_| {
            let (say, said) = channel();
            let _ = self.ask.send(Do::End(Some(say)));
            said
        }))
    }
}

pub struct LetGo(Option<Receiver<()>>);

impl LetGo {
    /// Until the preview has ended; not on the interface thread. (Never for long: a file still held is refused by the bin, and said.)
    pub fn wait(self) {
        if let Some(r) = self.0 {
            let _ = r.recv_timeout(Duration::from_secs(4));
        }
    }
}

struct Worker {
    tell: UnboundedSender<Told>,
    program: Option<PathBuf>,
    /// Ends the preview with this program, however that ends. What the preview opens for the user stays.
    job: HANDLE,
    /// The process, and where it listens.
    running: Option<(Child, String)>,
    shared: Arc<Shared>,
    count: u32,
}

impl Worker {
    fn new(tell: UnboundedSender<Told>, shared: Arc<Shared>) -> Worker {
        Worker { tell, program: None, job: job(), running: None, shared, count: 0 }
    }

    fn work(mut self, first: Do, asked: &Receiver<Do>) {
        let mut next = Some(first);
        while let Some(mut now) = next.take().or_else(|| asked.recv().ok()) {
            // (an arrow key held down: only the last one is shown)
            while let (Do::Follow(_), Ok(n)) = (&now, asked.try_recv()) {
                if matches!(n, Do::Follow(_)) {
                    now = n;
                } else {
                    next = Some(n);
                    break;
                }
            }
            self.act(now);
        }
    }

    fn act(&mut self, what: Do) {
        match what {
            Do::Show(ref p) | Do::Toggle(ref p) | Do::Follow(ref p) if is_away(p) => {
                self.end(None);
                self.say(Told::Away);
            }
            Do::Show(p) => self.show(&p),
            Do::Toggle(p) => if !self.is_running() { self.show(&p) } else if !self.send(&message("toggle|", &p)) { self.closed() },
            Do::Follow(p) => if !self.is_running() || !self.send(&message("follow|", &p)) { self.closed() },
            Do::Close => if self.shared.windows().len() < 2 || !self.send(&message("close", Path::new(""))) { self.end(None) },
            Do::End(answer) => self.end(answer),
        }
    }

    fn say(&self, t: Told) {
        let _ = self.tell.unbounded_send(t);
    }

    fn closed(&mut self) {
        self.end(None);
        self.say(Told::Closed);
    }

    fn is_running(&mut self) -> bool {
        self.running.as_mut().is_some_and(|(c, _)| matches!(c.try_wait(), Ok(None)))
    }

    fn show(&mut self, p: &Path) {
        // (`show` and not `toggle`: what is about to be deleted is worth a look also when its type is left out in rustyfiles)
        let m = message("show||", p);
        if self.is_running() && self.send(&m) {
            stay_over(self.shared.clone(), self.shared.pid.load(SeqCst));
            return;
        }
        self.end(None);
        if self.program.is_none() {
            // (the user's own first; the copy that was fetched for this only when there is none)
            self.program = crate::win::rustyfiles(fits).or_else(|| crate::fetch::program(fits));
            if let Some(p) = &self.program {
                listen(self.tell.clone(), self.shared.clone(), data_of(p));
            }
        }
        let Some(program) = &self.program else { return self.say(Told::NoProgram) };
        self.shared.hold_closes.store(settings_of(program).is_none_or(|f| closes_after_hold(&std::fs::read_to_string(f).unwrap_or_default())), SeqCst);
        let data = data_of(program);
        self.count += 1;
        let name = format!("{}-{}", own_name(), self.count);
        let started = Command::new(program).args(["--directlook", "--msg", &m, "--parent", &std::process::id().to_string()])
            .env("RUSTYFILES_LOOK_INSTANCE", &name).env("RUSTYFILES_INSTANCE", own_name())
            // (a folder that a program works in cannot be deleted, nor its drive taken out)
            .current_dir(program.parent().unwrap_or(program)).spawn();
        match started {
            Ok(c) => {
                unsafe { AssignProcessToJobObject(self.job, c.as_raw_handle() as HANDLE) };
                self.shared.pid.store(c.id(), SeqCst);
                beside::look_after(self.shared.clone(), c.id());
                stay_over(self.shared.clone(), c.id());
                unsafe { AllowSetForegroundWindow(c.id()) };
                self.running = Some((c, pipe(&format!("directlook-{name}"), data.as_deref())));
            }
            Err(_) => self.say(Told::NoProgram),
        }
    }

    /// Hands a message to the preview. Just started, it cannot listen yet: then this waits.
    fn send(&mut self, m: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let Some((c, name)) = &self.running else { return false };
            unsafe { AllowSetForegroundWindow(c.id()) };
            match hand_over(name, c.id(), m) {
                Ok(()) => return true,
                Err(_) if !self.is_running() || Instant::now() > until => return false,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    /// Asks it to end, and does not wait: the next one has another name. (It may still be saving a picture out of a film.) One that does not
    /// listen yet has shown nothing and is ended.
    fn end(&mut self, answer: Option<Sender<()>>) {
        self.shared.pid.store(0, SeqCst);
        let Some((mut c, name)) = self.running.take() else { return };
        std::thread::spawn(move || {
            let asked = (0..10).any(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(20));
                }
                hand_over(&name, c.id(), &message("quit", Path::new(""))).is_ok()
            });
            if !asked {
                let _ = c.kill();
            }
            let _ = c.wait();
            // (the sender is dropped, and that is the answer too)
            answer.iter().for_each(|a| _ = a.send(()));
        });
    }
}

/// The preview's window comes a while after its process, by itself and without the keyboard. Windows can leave it behind the window that is
/// in front, which is ours: so it is looked after until it lies over it.
fn stay_over(shared: Arc<Shared>, pid: u32) {
    std::thread::spawn(move || {
        let mut left = 750;
        while left > 0 && shared.pid.load(SeqCst) == pid {
            // (once it is there a second more: it moves and grows with the first picture)
            if !shared.windows().is_empty() {
                left = left.min(50);
                shared.raise();
            }
            left -= 1;
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// The folder a rustyfiles keeps its settings in when that is not the usual one: named for it, or that of a portable copy.
fn data_of(program: &Path) -> Option<PathBuf> {
    let named = std::env::var_os("RUSTYFILES_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    named.or_else(|| portable_data(program, |p| p.is_file()))
}

fn portable_data(program: &Path, there: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let current = program.parent().filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("current")))?;
    let root = current.parent()?;
    there(&root.join(".portable")).then(|| root.join("data"))
}

fn settings_of(program: &Path) -> Option<PathBuf> {
    let folder = data_of(program).or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("rustyfiles")))?;
    Some(folder.join("directlook.toml"))
}

/// Its switch for a Space that is held. On unless the file says otherwise, as there.
fn closes_after_hold(settings: &str) -> bool {
    !settings.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == "look_hold_to_close" && v.split('#').next().unwrap_or("").trim() == "false")
}

fn message(verb: &str, p: &Path) -> String {
    format!("\u{1}dl:{verb}{}", p.display())
}

/// Reads a line of the preview. `shown`: what a path in it is compared with is not known here, so whoever takes it does that.
fn read(line: &str) -> Option<Told> {
    let Some(rest) = line.strip_prefix("\u{1}directlook:") else {
        // (a packed file it opens in rustyfiles: its path, or that it is to be selected)
        let p = line.strip_prefix("\u{1}select:").unwrap_or(line);
        return Path::new(p).is_absolute().then(|| Told::Open(p.into()));
    };
    match rest.split_once('|') {
        Some(("delete" | "delete-permanently", p)) if !p.is_empty() => Some(Told::Delete(p.into())),
        None if rest == "closed" => Some(Told::Closed),
        None if rest == "used" => Some(Told::Used),
        None if rest == "next" => Some(Told::Step(true)),
        None if rest == "prev" => Some(Told::Step(false)),
        _ => None,
    }
}

/// Only in the cloud, or on a tape. Asking for this fetches nothing.
fn is_away(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & recycle::IN_THE_CLOUD != 0)
}

fn own_name() -> String {
    format!("rustytree-{}", std::process::id())
}

/// What rustyfiles puts behind its names: the account, and with a settings folder of its own (a portable copy, a trial) a number for that.
fn behind(user: &str, folder: Option<&str>) -> String {
    let Some(f) = folder else { return user.into() };
    let mut h = std::hash::DefaultHasher::new();
    f.to_lowercase().hash(&mut h);
    format!("{user}-{:08x}", h.finish() as u32)
}

fn named(app: &str, data: Option<&Path>) -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    format!("{app}-{}", behind(&user, data.map(|f| f.to_string_lossy()).as_deref()))
}

fn pipe(app: &str, data: Option<&Path>) -> String {
    format!(r"\\.\pipe\{}", named(app, data))
}

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Writes one message, if it is this process that listens there.
fn hand_over(pipe: &str, pid: u32, m: &str) -> std::io::Result<()> {
    // (whoever listens learns who asks, and cannot act in our name)
    let mut f = OpenOptions::new().write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe)?;
    let mut who = 0;
    if unsafe { GetNamedPipeServerProcessId(f.as_raw_handle() as HANDLE, &mut who) } == 0 || who != pid {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    f.write_all(format!("{m}\n").as_bytes())
}

fn job() -> HANDLE {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &l as *const _ as *const _, size_of_val(&l) as u32);
        job
    }
}

/// Takes what the preview sends to "its rustyfiles", for as long as this program runs.
fn listen(tell: UnboundedSender<Told>, shared: Arc<Shared>, data: Option<PathBuf>) {
    std::thread::spawn(move || unsafe {
        let app = format!("rustyfiles-{}", own_name());
        // rustyfiles' sign that it has an icon beside the clock: without it the preview would show one of its own
        let sign = wide(format!(r"Local\{}-here", named(&format!("{app}-tray"), data.as_deref())));
        CreateMutexW(null(), 1, sign.as_ptr());
        let name = wide(pipe(&app, data.as_deref()));
        let p = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 1 << 16, 0, null());
        if p == INVALID_HANDLE_VALUE {
            // (it still shows files, and ends when it is closed)
            return;
        }
        let mut file = std::mem::ManuallyDrop::new(std::fs::File::from_raw_handle(p as _));
        loop {
            // (0 also when somebody was there first: who it is is looked at below)
            ConnectNamedPipe(p, null_mut());
            let (mut who, mut bytes) = (0, Vec::new());
            if GetNamedPipeClientProcessId(p, &mut who) != 0 && who != 0 && who == shared.pid.load(SeqCst) {
                // (the end of what was sent is an error here)
                let _ = (&mut *file).take(1 << 16).read_to_end(&mut bytes);
            }
            DisconnectNamedPipe(p);
            for t in String::from_utf8_lossy(&bytes).lines().filter_map(read) {
                if tell.unbounded_send(t).is_err() {
                    CloseHandle(p);
                    return;
                }
            }
            if who == 0 {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
}

/// A program's version, as its file says.
pub fn version(p: &Path) -> Option<[u16; 3]> {
    version_if(p, |_| true)
}

/// The version of a RustyTree; `None` for any other program, whatever its file is called.
pub fn version_of_rustytree(p: &Path) -> Option<[u16; 3]> {
    version_if(p, |all| unsafe {
        let (mut at, mut len) = (null_mut(), 0);
        // (the block that build.rs writes; the length counts the zero at the end)
        VerQueryValueW(all.as_ptr().cast(), wide(r"\StringFileInfo\040904B0\ProductName").as_ptr(), &mut at, &mut len) != 0
            && std::slice::from_raw_parts(at as *const u16, len as usize) == wide("RustyTree")
    })
}

fn version_if(p: &Path, is_meant: impl Fn(&[u32]) -> bool) -> Option<[u16; 3]> {
    let name = wide(p);
    unsafe {
        let n = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        // (in fours: numbers are read out of it)
        let mut all = vec![0u32; (n as usize).div_ceil(4)];
        let (mut at, mut len) = (null_mut(), 0);
        if n == 0 || GetFileVersionInfoW(name.as_ptr(), 0, n, all.as_mut_ptr().cast()) == 0 || VerQueryValueW(all.as_ptr().cast(), wide("\\").as_ptr(), &mut at, &mut len) == 0 || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        if !is_meant(&all) {
            return None;
        }
        let v = &*(at as *const VS_FIXEDFILEINFO);
        Some([(v.dwFileVersionMS >> 16) as u16, v.dwFileVersionMS as u16, (v.dwFileVersionLS >> 16) as u16])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_preview_says_is_read() {
        let p = PathBuf::from(r"C:\a b\ş, one.jpg");
        assert_eq!(read("\u{1}directlook:closed"), Some(Told::Closed));
        assert_eq!(read("\u{1}directlook:used"), Some(Told::Used));
        assert_eq!((read("\u{1}directlook:next"), read("\u{1}directlook:prev")), (Some(Told::Step(true)), Some(Told::Step(false))));
        // (for good or not: here it is the bin, after a question)
        for verb in ["delete", "delete-permanently"] {
            assert_eq!(read(&format!("\u{1}directlook:{verb}|{}", p.display())), Some(Told::Delete(p.clone())));
        }
        assert_eq!([r"C:\a.zip", "\u{1}select:C:\\a.zip"].map(read), [Some(Told::Open(r"C:\a.zip".into())), Some(Told::Open(r"C:\a.zip".into()))]);
        for nothing in ["", "\u{1}directlook:delete|", "\u{1}directlook:delete", "\u{1}directlook:closed|x", "\u{1}directlook:settings", "\u{1}directlook:later", "a.zip"] {
            assert_eq!(read(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn messages_and_names_are_those_of_rustyfiles() {
        let p = Path::new(r"C:\a b\x.mp4");
        assert_eq!([message("show||", p), message("follow|", p), message("quit", Path::new(""))], ["\u{1}dl:show||C:\\a b\\x.mp4", "\u{1}dl:follow|C:\\a b\\x.mp4", "\u{1}dl:quit"]);
        assert_eq!(behind("ann", None), "ann");
        // (letters do not matter, as on the disk)
        assert_eq!(behind("ann", Some(r"E:\Rusty\data")), behind("ann", Some(r"e:\rusty\DATA")));
        assert_eq!(behind("ann", Some("x")).len(), "ann-".len() + 8);
    }

    #[test]
    fn the_settings_of_the_rustyfiles_that_shows_it_count() {
        let there = |p: &Path| p == Path::new(r"E:\rusty\.portable");
        assert_eq!(portable_data(Path::new(r"E:\rusty\current\rustyfiles.exe"), there), Some(r"E:\rusty\data".into()));
        assert_eq!([r"E:\rusty\rustyfiles.exe", r"D:\x\current\rustyfiles.exe", "rustyfiles.exe"].map(|p| portable_data(Path::new(p), there)), [None, None, None]);
        assert_eq!(["", "look_volume = 1.0\nlook_hold_to_close = true\n", "look_hold_to_close=false # no", "a = 1\r\nlook_hold_to_close = false\r\n", "not_look_hold_to_close = false"].map(closes_after_hold), [true, true, false, false, true]);
    }

    #[test]
    fn the_version_of_a_program_is_read() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(version(&windows.join("explorer.exe")).is_some_and(|v| v[0] >= 6));
        assert_eq!((version(&windows.join("win.ini")), version(Path::new(r"C:\no such.exe"))), (None, None));
        assert!([1, 3, 2] < FIRST && [1, 3, 5] > FIRST && [1, 10, 0] > FIRST);
    }

    /// A message goes only to the process it is meant for.
    #[test]
    fn a_stranger_gets_nothing() {
        let name = format!(r"\\.\pipe\rustytree-test-{}", std::process::id());
        let p = unsafe { CreateNamedPipeW(wide(&name).as_ptr(), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 0, 1 << 16, 0, null()) };
        assert_ne!(p, INVALID_HANDLE_VALUE);
        let mut f = unsafe { std::fs::File::from_raw_handle(p as _) };
        assert_eq!(hand_over(&name, std::process::id() + 1, "x").unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
        unsafe { DisconnectNamedPipe(p) };
        let sender = std::thread::spawn({
            let name = name.clone();
            move || while hand_over(&name, std::process::id(), "hello").is_err() { std::thread::sleep(Duration::from_millis(5)) }
        });
        unsafe { ConnectNamedPipe(p, null_mut()) };
        let mut got = [0; 6];
        f.read_exact(&mut got).unwrap();
        sender.join().unwrap();
        assert_eq!(&got, b"hello\n");
    }

    /// Without a preview nothing is waited for before a move.
    #[test]
    fn a_closed_preview_holds_nothing_up() {
        let (mut p, _told) = Preview::new(0);
        let from = Instant::now();
        p.let_go().wait();
        assert!(from.elapsed() < Duration::from_secs(1) && p.shown().is_none());
    }
}
