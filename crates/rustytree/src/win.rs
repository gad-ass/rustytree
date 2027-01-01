//! What is asked of Windows: the drives, the menu entry, opening things. (The Recycle Bin: recycle.rs.)

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, GetUserDefaultUILanguage, LCIDToLocaleName, TIME_NOSECONDS};
use windows_sys::Win32::Storage::FileSystem::{FileTimeToLocalFileTime, LocalFileTimeToFileTime, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW, RRF_RT_REG_SZ};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, GetWindowRect, SW_SHOWNORMAL, SendMessageW, SystemParametersInfoW, WM_DPICHANGED};

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn text(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())])
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub root: PathBuf,
    pub label: String,
    pub fs: String,
    /// On this computer and not taken out: what the file table reader works on.
    pub fixed: bool,
    pub network: bool,
    pub all: u64,
    pub free: u64,
}

/// The drives there are, and whether each is one of the network. None of them is asked anything, so this is answered at once.
pub fn roots() -> Vec<(PathBuf, bool)> {
    if let Some(all) = trial_drives() {
        return all.into_iter().map(|(d, _)| (d.root, d.network)).collect();
    }
    let bits = unsafe { GetLogicalDrives() };
    (0..26).filter(|i| bits >> i & 1 == 1).map(|i| {
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let network = unsafe { GetDriveTypeW(wide(&root).as_ptr()) } == 4;
        (root.into(), network)
    }).collect()
}

/// What a drive says of itself; `None` for one that cannot be read now. One that sleeps, or is away in the network, can take seconds.
pub fn drive(root: &Path) -> Option<Drive> {
    if let Some(all) = trial_drives() {
        let (d, wait) = all.into_iter().find(|d| d.0.root == root)?;
        std::thread::sleep(wait);
        return Some(d);
    }
    let w = wide(root);
    let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
    let (mut free, mut all, mut label, mut fs) = (0, 0, [0u16; 64], [0u16; 32]);
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), null_mut(), &mut all, &mut free) } != 0;
    if !ok || all == 0 {
        return None;
    }
    unsafe { GetVolumeInformationW(w.as_ptr(), label.as_mut_ptr(), 64, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 32) };
    Some(Drive { root: root.into(), label: text(&label), fs: text(&fs), fixed: kind == 3, network: kind == 4, all, free })
}

/// The drives that can be read now, without those of the network.
pub fn own_drives() -> Vec<Drive> {
    roots().into_iter().filter(|r| !r.1).filter_map(|r| drive(&r.0)).collect()
}

/// For trials and pictures: `RUSTYTREE_DRIVES=C|System|NTFS|fixed|931|203|0;...` in the place of this computer's own. The numbers: the size
/// and what is free, in GB, and the seconds until it answers.
fn trial_drives() -> Option<Vec<(Drive, std::time::Duration)>> {
    let gb = |s: &str| s.parse::<f64>().ok().map(|v| (v * (1u64 << 30) as f64) as u64);
    Some(std::env::var("RUSTYTREE_DRIVES").ok()?.split(';').filter_map(|d| {
        let [letter, label, fs, kind, all, free, wait]: [&str; 7] = d.split('|').collect::<Vec<_>>().try_into().ok()?;
        Some((Drive { root: format!("{letter}:\\").into(), label: label.into(), fs: fs.into(), fixed: kind == "fixed", network: kind == "network", all: gb(all)?, free: gb(free)? }, std::time::Duration::try_from_secs_f32(wait.parse().ok()?).ok()?))
    }).collect())
}

/// Whether `path` is on a stick or card. A folder held open there keeps Windows from letting it go.
pub fn is_on_a_stick(path: &std::path::Path) -> bool {
    let Some(std::path::Component::Prefix(p)) = path.components().next() else { return false };
    let mut root = p.as_os_str().to_os_string();
    root.push("\\");
    unsafe { GetDriveTypeW(wide(&root).as_ptr()) == 2 }
}

/// Year, month, day of a time in seconds since 1970, here.
fn local_day(t: u32) -> SYSTEMTIME {
    let ft = (t as u64 + 11_644_473_600) * 10_000_000;
    let utc = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    let (mut local, mut s) = (FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }, unsafe { std::mem::zeroed::<SYSTEMTIME>() });
    let _ = unsafe { FileTimeToLocalFileTime(&utc, &mut local) != 0 && FileTimeToSystemTime(&local, &mut s) != 0 };
    s
}

/// The start of a day here, in seconds since 1970: the other way round of what the window writes as a date. `None` for a day there is not.
pub fn day_start(year: i32, month: u32, day: u32) -> Option<i64> {
    let s = SYSTEMTIME { wYear: year.try_into().ok()?, wMonth: month.try_into().ok()?, wDay: day.try_into().ok()?, ..unsafe { std::mem::zeroed() } };
    let (mut local, mut utc) = (FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }, FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 });
    let ok = unsafe { SystemTimeToFileTime(&s, &mut local) != 0 && LocalFileTimeToFileTime(&local, &mut utc) != 0 };
    ok.then(|| ((utc.dwHighDateTime as i64) << 32 | utc.dwLowDateTime as i64) / 10_000_000 - 11_644_473_600)
}

pub fn today() -> (i32, u32, u32) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    let s = local_day(now);
    (s.wYear as i32, s.wMonth as u32, s.wDay as u32)
}

/// The local day of seconds since 1970, as the user's settings of Windows write a short date.
pub fn short_date(t: u32) -> String {
    let (day, mut buf) = (local_day(t), [0u16; 80]);
    let n = unsafe { GetDateFormatEx(null(), DATE_SHORTDATE, &day, null(), buf.as_mut_ptr(), buf.len() as i32, null()) };
    if n > 1 { text(&buf) } else { format!("{}-{:02}-{:02}", day.wYear, day.wMonth, day.wDay) }
}

/// The year of that day, in the calendar that Windows is set to.
pub fn year(t: u32) -> String {
    let (day, mut buf, form) = (local_day(t), [0u16; 80], [b'y' as u16, b'y' as u16, b'y' as u16, b'y' as u16, 0]);
    let n = unsafe { GetDateFormatEx(null(), 0, &day, form.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, null()) };
    if n > 1 { text(&buf) } else { day.wYear.to_string() }
}

/// The local time of day, hours and minutes, written as Windows' settings say.
pub fn short_time(t: u32) -> String {
    let (day, mut buf) = (local_day(t), [0u16; 80]);
    let n = unsafe { GetTimeFormatEx(null(), TIME_NOSECONDS, &day, null(), buf.as_mut_ptr(), buf.len() as i32) };
    if n > 1 { text(&buf) } else { format!("{}:{:02}", day.wHour, day.wMinute) }
}

/// Whether the user left Windows' animations on.
pub fn animates() -> bool {
    let mut on = 1i32;
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    asked == 0 || on != 0
}

/// For trials: `RUSTYTREE_DPI=144` tells the window what Windows would tell it on a screen at 150%. The user's screen stays as it is.
pub fn trial_scale(window: isize) {
    let Some(dpi) = std::env::var("RUSTYTREE_DPI").ok().and_then(|v| v.parse::<usize>().ok()).filter(|d| (96..=480).contains(d)) else { return };
    let mut r = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        GetWindowRect(window as _, &mut r);
        SendMessageW(window as _, WM_DPICHANGED, dpi << 16 | dpi, (&raw const r) as isize);
    }
}

/// The turn to read or write the settings, over all windows of the program. Given back when it is dropped, or when its program ends.
pub struct Turn(windows_sys::Win32::Foundation::HANDLE);

impl Turn {
    /// `None` when another one still has it after `wait` milliseconds.
    pub fn take(wait: u32) -> Option<Turn> {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let name: Vec<u16> = "Local\\RustyTree settings\0".encode_utf16().collect();
        unsafe {
            let h = CreateMutexW(null(), 0, name.as_ptr());
            if h.is_null() {
                return None;
            }
            if matches!(WaitForSingleObject(h, wait), WAIT_OBJECT_0 | WAIT_ABANDONED) {
                return Some(Turn(h));
            }
            CloseHandle(h);
        }
        None
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// The language Windows is shown in, like `pl-PL`.
pub fn ui_language() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, buf.as_mut_ptr(), buf.len() as i32, 0) };
    if n > 1 { text(&buf) } else { String::new() }
}

pub fn shell(verb: &str, file: &OsStr, args: &str) -> bool {
    let (v, f, a) = (wide(verb), wide(file), wide(args));
    unsafe { ShellExecuteW(null_mut(), v.as_ptr(), f.as_ptr(), a.as_ptr(), null(), SW_SHOWNORMAL) as isize > 32 }
}

/// A path as one argument: a trailing backslash would escape the quote.
pub fn quoted(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!("\"{s}{}\"", if s.ends_with('\\') { "\\" } else { "" })
}

/// The folder of the portable rustyfiles that this program is an add-on of: `<root>\data\addons\rustytree\<version>\rustytree.exe`.
pub fn portable_root() -> Option<PathBuf> {
    portable_root_of(&std::env::current_exe().ok()?, |p| p.is_file())
}

fn portable_root_of(me: &Path, there: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let addons = me.parent()?.parent()?.parent()?;
    let data = addons.parent()?;
    let root = data.parent()?;
    (addons.ends_with("addons") && data.ends_with("data") && there(&root.join(".portable"))).then(|| root.into())
}

/// The rustyfiles that started this program, as it was at the start: it may be closed by the time it is asked for.
static STARTED_BY: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// Call it first thing, while the program that started this one is most likely still there.
pub fn remember_who_started_it() {
    STARTED_BY.get_or_init(|| parent(std::process::id()).filter(|p| is_rustyfiles(p)));
}

pub fn started_by(id: u32) -> bool {
    processes().into_iter().any(|p| p.id == std::process::id() && p.from == id)
}

fn is_rustyfiles(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("rustyfiles.exe"))
}

/// The program that started the process `id`. Windows gives the number of one that has ended to another: whoever is younger is not it.
fn parent(id: u32) -> Option<PathBuf> {
    let from = processes().into_iter().find(|p| p.id == id)?.from;
    let (it, me) = (Process::open(from)?, Process::open(id)?);
    (it.born()? <= me.born()?).then(|| it.path())?
}

/// A process in Windows' list: its number, that of the one that started it, and its file's name.
struct Listed {
    id: u32,
    from: u32,
    name: String,
}

fn processes() -> Vec<Listed> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut out = Vec::new();
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut more = Process32FirstW(all, &mut e) != 0;
        while more {
            out.push(Listed { id: e.th32ProcessID, from: e.th32ParentProcessID, name: text(&e.szExeFile) });
            more = Process32NextW(all, &mut e) != 0;
        }
        CloseHandle(all);
    }
    out
}

/// One of them, open to be asked about itself only.
struct Process(windows_sys::Win32::Foundation::HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Whose a process is: the account, how high its rights are, and the sign-in it belongs to.
type Rights = (Vec<u8>, u32, u32);

impl Process {
    fn open(id: u32) -> Option<Process> {
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        (!h.is_null()).then_some(Process(h))
    }

    fn born(&self) -> Option<u64> {
        unsafe {
            let (mut born, mut end, mut kernel, mut user) = std::mem::zeroed::<(FILETIME, FILETIME, FILETIME, FILETIME)>();
            let ok = windows_sys::Win32::System::Threading::GetProcessTimes(self.0, &mut born, &mut end, &mut kernel, &mut user) != 0;
            ok.then_some((born.dwHighDateTime as u64) << 32 | born.dwLowDateTime as u64)
        }
    }

    fn path(&self) -> Option<PathBuf> {
        let (mut name, mut n) = (vec![0u16; 32_768], 32_768);
        let ok = unsafe { windows_sys::Win32::System::Threading::QueryFullProcessImageNameW(self.0, 0, name.as_mut_ptr(), &mut n) } != 0;
        ok.then(|| PathBuf::from(std::ffi::OsString::from_wide(&name[..n as usize])))
    }

    fn rights(&self) -> Option<Rights> {
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::Security::{GetLengthSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel, TokenSessionId, TokenUser};
        unsafe {
            let mut t: HANDLE = null_mut();
            if windows_sys::Win32::System::Threading::OpenProcessToken(self.0, TOKEN_QUERY, &mut t) == 0 {
                return None;
            }
            let t = Process(t);
            // (in eights: there are pointers in it, and to places in it: so it must not move)
            let ask = |what| {
                let (mut all, mut n) = (Box::new([0u64; 64]), 0);
                (GetTokenInformation(t.0, what, all.as_mut_ptr().cast(), size_of_val(&*all) as u32, &mut n) != 0).then_some(all)
            };
            let user = ask(TokenUser)?;
            let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let account = std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec();
            let label = ask(TokenIntegrityLevel)?;
            let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
            let height = *GetSidSubAuthority(sid, (*GetSidSubAuthorityCount(sid) as u32).checked_sub(1)?);
            Some((account, height, ask(TokenSessionId)?[0] as u32))
        }
    }
}

/// The file a process was started from, also when it was started through a link to it.
pub fn file_of(id: u32) -> Option<PathBuf> {
    Process::open(id)?.path()
}

/// That of this program, as it was called at the first question: an update gives it another name. (`current_exe` would name the link.)
pub fn own_file() -> io::Result<PathBuf> {
    static IT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    IT.get_or_init(|| file_of(std::process::id())).clone().ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Whether another process runs that very program.
pub fn others_of(exe: &Path) -> bool {
    let me = std::process::id();
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    processes().into_iter().filter(|p| p.id != me && p.name.eq_ignore_ascii_case(&name)).any(|p| Process::open(p.id).and_then(|p| p.path()).is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(exe)))
}

/// The programs called `name` that run for this user in this sign-in, with the same rights as this one. Another user's, or one with more
/// or less rights, is none to start anything with.
fn running(name: &str) -> Vec<PathBuf> {
    let Some(mine) = Process::open(std::process::id()).and_then(|p| p.rights()) else { return Vec::new() };
    let mut all: Vec<PathBuf> = processes().into_iter().filter(|p| p.name.eq_ignore_ascii_case(name)).filter_map(|p| {
        let p = Process::open(p.id)?;
        (p.rights()? == mine).then(|| p.path())?
    }).collect();
    all.sort();
    all.dedup();
    all
}

/// The rustyfiles to work with, the first that `fits`: the one that started this program, the portable one this program is an add-on of,
/// the installed one, and last one that is running now, the newest first (RustyTree can be started by itself, beside a rustyfiles that lies
/// in a folder of its own). Only these, all of them this user's own: nothing is searched for on the disk.
pub fn rustyfiles(fits: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let in_folder = |root: PathBuf| root.join(r"current\rustyfiles.exe");
    let installed = std::env::var_os("LOCALAPPDATA").map(|l| in_folder(PathBuf::from(l).join("rustyfiles")));
    first_that(STARTED_BY.get().cloned().flatten(), portable_root().map(in_folder), installed, || newest_first(running("rustyfiles.exe"), crate::preview::version), |p| p.is_file() && !crate::fetch::is_ours(p) && fits(p))
}

fn newest_first(mut all: Vec<PathBuf>, version: impl Fn(&Path) -> Option<[u16; 3]>) -> Vec<PathBuf> {
    all.sort_by_cached_key(|p| std::cmp::Reverse(version(p)));
    all
}

fn first_that(started_by: Option<PathBuf>, portable: Option<PathBuf>, installed: Option<PathBuf>, running: impl FnOnce() -> Vec<PathBuf>, fits: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    [started_by, portable, installed].into_iter().flatten().find(|p| fits(p)).or_else(|| running().into_iter().find(|p| fits(p)))
}

/// What another program is given to show an entry: itself, or the nearest folder around it whose path names nothing else. Windows cuts a
/// dot or a space at the end of a name, so `Studio Inc.` handed over would open its neighbour `Studio Inc`. The flag: is it to be selected in
/// the folder around it, or is this a folder to open? (A drive lies in none.)
fn to_show(p: &Path) -> (&Path, bool) {
    let odd = crate::recycle::odd_name;
    if !odd(p) { (p, p.parent().is_some()) } else { (p.ancestors().find(|a| !odd(a)).unwrap_or(p), false) }
}

/// The same as the one argument rustyfiles takes. (It reads Explorer's `/select,` itself, and hands it to its window that is open.)
fn for_rustyfiles(p: &Path, select: bool) -> OsString {
    let mut a = OsString::from(if select { "/select," } else { "" });
    a.push(p);
    a
}

/// And as Explorer's whole command line, where only the path stands in quotes.
fn for_explorer(p: &Path, select: bool) -> String {
    format!("{}{}", if select { "/select," } else { "" }, quoted(p))
}

/// Shows the entry where it lies, selected in the folder around it: in rustyfiles when there is one, else in Explorer.
pub fn show(p: &Path) {
    // (a program started from here would have this one's rights)
    if is_admin() {
        return;
    }
    let (p, select) = to_show(p);
    match rustyfiles(|_| true) {
        Some(r) => _ = std::process::Command::new(r).arg(for_rustyfiles(p, select)).spawn(),
        None => {
            let Some(windows) = std::env::var_os("SystemRoot") else { return };
            let explorer = Path::new(&windows).join("explorer.exe");
            _ = shell("open", explorer.as_os_str(), &for_explorer(p, select));
        }
    }
}

/// A page in the user's browser, only after a click on its name.
pub fn open_page(url: &str) {
    // (a browser started from there would have this window's rights)
    if !is_admin() {
        shell("open", OsStr::new(url), "");
    }
}

/// Windows' own Recycle Bin, for looking into it and putting things back.
pub fn open_bin() {
    shell("open", OsStr::new("shell:RecycleBinFolder"), "");
}

/// Starts this program again as administrator, for the fast scan. Windows asks the user, and this waits for the
/// answer: not on the interface thread. False when they say no.
pub fn restart_as_admin(p: &Path) -> bool {
    std::env::current_exe().is_ok_and(|me| shell("runas", me.as_os_str(), &format!("--fast {}", quoted(p))))
}

/// Starts this program for the signed-in user, without the administrator rights this window has: with the rights of the desktop's own
/// process, which is also the right account where somebody else's password was typed for the rights. Not on the interface thread.
pub fn start_without_admin(p: &Path) -> io::Result<()> {
    use windows_sys::Win32::Security::{DuplicateTokenEx, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary};
    use windows_sys::Win32::System::Threading::{CreateProcessWithTokenW, OpenProcessToken, PROCESS_INFORMATION, STARTUPINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    /// From here on a process has administrator rights.
    const HIGH: u32 = 0x3000;
    let me = std::env::current_exe()?;
    let done = |ok: i32| if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(GetShellWindow(), &mut id);
        let desktop = Process::open(id).filter(|d| d.rights().is_some_and(|r| r.1 < HIGH)).ok_or(io::ErrorKind::NotFound)?;
        let mut t = null_mut();
        done(OpenProcessToken(desktop.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut t))?;
        let (t, mut own) = (Process(t), null_mut());
        done(DuplicateTokenEx(t.0, TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID, null(), SecurityImpersonation, TokenPrimary, &mut own))?;
        let own = Process(own);
        let (exe, mut line) = (wide(&me), wide(format!("{} {}", quoted(&me), quoted(p))));
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..std::mem::zeroed() };
        let mut new: PROCESS_INFORMATION = std::mem::zeroed();
        done(CreateProcessWithTokenW(own.0, 0, exe.as_ptr(), line.as_mut_ptr(), 0, null(), null(), &start, &mut new))?;
        drop((Process(new.hProcess), Process(new.hThread)));
    }
    Ok(())
}

pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

// The entry in the menu of folders and drives, only for this user and only when they turn it on.
const PLACES: [&str; 2] = [r"Directory\shell\RustyTree", r"Drive\shell\RustyTree"];

/// Whether the Space key is up while another window than `me` has the keyboard. (With `me` in front the window is told.)
pub fn is_space_up_elsewhere(me: isize) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SPACE};
    let front = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    !front.is_null() && front as isize != me && unsafe { GetAsyncKeyState(VK_SPACE as i32) } >= 0
}

/// Where the pointer is on the screens, over whatever window.
pub fn pointer() -> (i32, i32) {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Where Windows looks for the entries of this user. `RUSTYTREE_MENU_KEY` names another key, for tests: the user's own menu stays as it is.
fn menu_key() -> String {
    std::env::var("RUSTYTREE_MENU_KEY").unwrap_or_else(|_| r"Software\Classes".into())
}

fn command(exe: &Path) -> String {
    // (`%V` ends with a backslash for a drive: the dot keeps it from escaping the quote)
    format!("\"{}\" \"%V\\.\"", exe.display())
}

/// The program an entry starts.
fn program(command: &str) -> Option<PathBuf> {
    Some(command.strip_prefix('"')?.split_once('"')?.0.into())
}

/// The path an entry names for the program `me`: through the add-on's `current`, where rustyfiles keeps one. It leads to the
/// installed version, so the entry works after an update also before RustyTree was started again. Else `me` itself.
fn steady(me: &Path, there: impl Fn(&Path) -> bool) -> PathBuf {
    let steady = || {
        let addon = me.parent()?.parent()?;
        let p = addon.join("current").join(me.file_name()?);
        (there(&addon.join("installed.json")) && there(&p)).then_some(p)
    };
    steady().unwrap_or_else(|| me.into())
}

/// The path of this program for the entry ([`steady`]).
fn own_path() -> io::Result<PathBuf> {
    Ok(steady(&std::env::current_exe()?, |p| p.exists()))
}

/// Whether this program is an add-on of a rustyfiles, which looks after its versions: installed there, or started from its add-ons' folder.
pub fn is_addon() -> bool {
    std::env::current_exe().map_or(true, |me| lies_in_addons(&me, Path::exists)) || own_file().is_ok_and(|me| lies_in_addons(&me, Path::exists))
}

fn lies_in_addons(me: &Path, there: impl Fn(&Path) -> bool) -> bool {
    me.parent().and_then(Path::parent).is_some_and(|a| there(&a.join("installed.json"))) || me.to_string_lossy().to_lowercase().contains(r"\rustyfiles-addons\")
}

/// Whether the entry is to name this program from now on: what it names is gone, or this one is an add-on and it names another RustyTree
/// (the add-on's version from before, or one of another rustyfiles that is still on the disk). A program started by itself leaves the
/// entry of an installed one alone, and takes over only that of an older one that was also started by itself. `version`: that of a
/// RustyTree, `None` for a file that is not surely one.
fn is_stale(named: Option<&Path>, me: &Path, there: impl Fn(&Path) -> bool, version: impl Fn(&Path) -> Option<[u16; 3]>) -> bool {
    let Some(named) = named else { return true };
    // (rustyfiles gives each version a folder of its own, beside its `installed.json`; known by that file and not by the folder's name: a
    // portable rustyfiles has its add-ons in a folder called `addons`)
    let is_addon = |p: &Path| p.parent().and_then(Path::parent).is_some_and(|a| there(&a.join("installed.json")));
    let is_older = || version(named).zip(version(me)).is_some_and(|(its, mine)| its < mine);
    !named.as_os_str().eq_ignore_ascii_case(me) && (!there(named) || is_addon(me) || (!is_addon(named) && is_older()))
}

/// Whether the entry is there; one left behind by an update is set right on the way. Not on the interface thread.
pub fn menu_is_on(label: &str) -> bool {
    menu_is_on_in(&menu_key(), label)
}

/// What the entries start.
fn entries_in(base: &str) -> [Option<String>; 2] {
    PLACES.map(|p| {
        let (k, mut v, mut n) = (wide(format!("{base}\\{p}\\command")), [0u16; 2048], 4096u32);
        (unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), null(), RRF_RT_REG_SZ, null_mut(), v.as_mut_ptr().cast(), &mut n) } == ERROR_SUCCESS).then(|| text(&v))
    })
}

/// Whether the entry starts another RustyTree than `me`, one that is there: that of another rustyfiles, or one started by itself.
fn is_anothers(named: Option<&Path>, me: &Path, there: impl Fn(&Path) -> bool) -> bool {
    // (all versions of an add-on have one folder)
    let addon = |p: &Path| p.parent().and_then(Path::parent).filter(|a| there(&a.join("installed.json"))).map(|a| a.as_os_str().to_ascii_lowercase());
    named.is_some_and(|n| there(n) && !n.as_os_str().eq_ignore_ascii_case(me) && (addon(me).is_none() || addon(n) != addon(me)))
}

/// Before this program is taken away (`--uninstall`): the entry goes with it, but not one that starts another RustyTree. WHY: removing the
/// add-on in one rustyfiles took the entry that another one had put there.
pub fn leave_menu() -> io::Result<()> {
    leave_menu_in(&menu_key(), &std::env::current_exe()?)
}

/// Whether the entry there is another RustyTree's.
fn has_anothers(base: &str, me: &Path) -> bool {
    entries_in(base).iter().flatten().any(|c| is_anothers(program(c).as_deref(), me, |p| p.exists()))
}

fn leave_menu_in(base: &str, me: &Path) -> io::Result<()> {
    if has_anothers(base, me) { Ok(()) } else { set_menu_in(base, false, "") }
}

/// Puts the entry in from the command line (`--menu on`). One that starts another RustyTree stays as it is: the menu has its entry then.
pub fn enter_menu(label: &str) -> io::Result<()> {
    enter_menu_in(&menu_key(), &std::env::current_exe()?, label)
}

fn enter_menu_in(base: &str, me: &Path, label: &str) -> io::Result<()> {
    if has_anothers(base, me) { Ok(()) } else { set_menu_in(base, true, label) }
}

fn menu_is_on_in(base: &str, label: &str) -> bool {
    let found = entries_in(base);
    if found.iter().all(|f| f.is_none()) {
        return false;
    }
    let stale = own_path().is_ok_and(|me| found.iter().flatten().any(|c| is_stale(program(c).as_deref(), &me, |p| p.exists(), crate::preview::version_of_rustytree)));
    if stale && !is_admin() {
        let _ = set_menu_in(base, true, label);
    }
    true
}

fn set(key: &str, name: Option<&str>, value: &str) -> io::Result<()> {
    let (k, n, v) = (wide(key), name.map(wide), wide(value));
    let mut h: HKEY = null_mut();
    let mut e = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, null(), &mut h, null_mut()) };
    if e == ERROR_SUCCESS {
        e = unsafe { RegSetValueExW(h, n.as_ref().map_or(null(), |n| n.as_ptr()), 0, REG_SZ, v.as_ptr().cast(), v.len() as u32 * 2) };
        unsafe { RegCloseKey(h) };
    }
    if e == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(e as i32)) }
}

/// Whether a key is away after it was to be deleted (2, 3: it was not there).
fn is_away(code: u32) -> bool {
    matches!(code, 0 | 2 | 3)
}

/// Takes away a key that has nothing in it: `Directory\shell` is often not there before the entry is.
fn drop_empty(key: &str) {
    let (k, mut h, mut keys, mut values) = (wide(key), null_mut(), 1, 1);
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_READ, &mut h) } != ERROR_SUCCESS {
        return;
    }
    let e = unsafe { RegQueryInfoKeyW(h, null_mut(), null_mut(), null(), &mut keys, null_mut(), null_mut(), &mut values, null_mut(), null_mut(), null_mut(), null_mut()) };
    unsafe { RegCloseKey(h) };
    if e == ERROR_SUCCESS && keys == 0 && values == 0 {
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, k.as_ptr()) };
    }
}

/// The answer to the question of the first start. "Not now" does not go near the registry.
pub fn answer_menu(yes: bool, label: &str) -> io::Result<()> {
    answer_menu_in(&menu_key(), yes, label)
}

fn answer_menu_in(base: &str, yes: bool, label: &str) -> io::Result<()> {
    if yes { set_menu_in(base, true, label) } else { Ok(()) }
}

/// Puts the entry in, or takes it out. An error when any part of it did not work.
pub fn set_menu(on: bool, label: &str) -> io::Result<()> {
    set_menu_in(&menu_key(), on, label)
}

fn set_menu_in(base: &str, on: bool, label: &str) -> io::Result<()> {
    let mut failed = None;
    if on {
        let exe = own_path()?;
        for p in PLACES {
            let p = &format!("{base}\\{p}");
            set(p, None, label)?;
            set(p, Some("Icon"), &format!("\"{}\"", exe.display()))?;
            set(&format!("{p}\\command"), None, &command(&exe))?;
        }
    } else {
        // (the second one goes also when the first does not)
        for p in PLACES {
            let k = wide(format!("{base}\\{p}"));
            let e = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
            if !is_away(e) {
                failed = Some(io::Error::from_raw_os_error(e as i32));
            }
            Path::new(p).ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).for_each(|a| drop_empty(&format!("{base}\\{}", a.display())));
        }
    }
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_stays_one_argument() {
        assert_eq!((quoted(Path::new("C:\\")), quoted(Path::new(r"D:\a b"))), (r#""C:\\""#.into(), r#""D:\a b""#.into()));
        assert_eq!(command(Path::new(r"C:\x y\rustytree.exe")), r#""C:\x y\rustytree.exe" "%V\.""#);
    }

    #[test]
    fn a_name_with_a_dot_at_its_end_never_opens_its_neighbour() {
        let at = |p: &'static str| to_show(Path::new(p));
        assert_eq!(at(r"D:\Work\Studio Inc"), (Path::new(r"D:\Work\Studio Inc"), true));
        // (the folder is opened and nothing in it is selected: that would be something else)
        for p in [r"D:\Work\Studio Inc.", r"D:\Work\Studio Inc ", r"D:\Work\Studio Inc.\sub\a.txt", r"D:\Work\note."] {
            assert_eq!(at(p), (Path::new(r"D:\Work"), false), "{p}");
        }
        assert_eq!(at(r"D:\Studio Inc."), (Path::new(r"D:\"), false));
    }

    #[test]
    fn an_entry_is_shown_selected_in_its_folder_and_a_drive_opened() {
        // the command line as Windows gets it, and what a program reads out of it
        let line = |p: &str| {
            let (p, select) = to_show(Path::new(p));
            (for_rustyfiles(p, select).into_string().unwrap(), for_explorer(p, select))
        };
        let both = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(line(r"D:\Work\a b, c.txt"), both(r"/select,D:\Work\a b, c.txt", r#"/select,"D:\Work\a b, c.txt""#));
        assert_eq!(line(r"D:\Zażółć gęślą\jaźń.mov"), both(r"/select,D:\Zażółć gęślą\jaźń.mov", r#"/select,"D:\Zażółć gęślą\jaźń.mov""#));
        assert_eq!(line(r"D:\Work\a folder"), both(r"/select,D:\Work\a folder", r#"/select,"D:\Work\a folder""#));
        assert_eq!(line(r"D:\Work"), both(r"/select,D:\Work", r#"/select,"D:\Work""#));
        assert_eq!(line("D:\\"), both("D:\\", r#""D:\\""#));
        assert_eq!(line(r"\\nas\films\a b.mov"), both(r"/select,\\nas\films\a b.mov", r#"/select,"\\nas\films\a b.mov""#));
    }

    #[test]
    fn this_computer_has_its_drive() {
        let d = own_drives();
        assert!(d.iter().any(|d| d.root == Path::new("C:\\") && d.all > d.free && !d.fs.is_empty()), "{d:?}");
        let s = local_day(1_798_329_600);
        assert_eq!((s.wYear, s.wMonth), (2026, 12));
        assert!((26..=28).contains(&s.wDay));
        assert!(short_date(1_798_329_600).contains("26") && !ui_language().is_empty());
    }

    #[test]
    fn a_day_starts_where_its_date_changes() {
        for (y, m, d) in [(2026, 12, 28), (2024, 2, 29), (2025, 7, 1), (1999, 1, 1)] {
            let t = day_start(y, m, d).unwrap();
            let (at, before) = (local_day(t as u32), local_day(t as u32 - 1));
            assert_eq!((at.wYear as i32, at.wMonth as u32, at.wDay as u32, at.wHour, at.wSecond), (y, m, d, 0, 0));
            assert_eq!((before.wHour, before.wMinute, before.wSecond), (23, 59, 59));
        }
        assert!([(2025, 2, 29), (2025, 13, 1), (2025, 0, 1), (0, 1, 1), (-5, 1, 1), (99_999, 1, 1)].iter().all(|&(y, m, d)| day_start(y, m, d).is_none()));
        assert!(today().0 > 2025);
    }

    /// A key of the test's own, away again when the test ends, also when it fails.
    struct Key(String);
    impl Key {
        fn new(name: &str) -> Key {
            Key(format!(r"Software\RustyTree-test-{name}-{}", std::process::id()))
        }
        fn there(&self, below: &str) -> bool {
            let (k, mut h) = (wide(format!("{}{below}", self.0)), null_mut());
            let e = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_READ, &mut h) };
            if e == ERROR_SUCCESS {
                unsafe { RegCloseKey(h) };
            }
            e == ERROR_SUCCESS
        }
    }
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn not_now_leaves_no_trace_in_the_registry() {
        let k = Key::new("not-now");
        assert!(!menu_is_on_in(&k.0, "Scan"));
        answer_menu_in(&k.0, false, "Scan").unwrap();
        assert!(!menu_is_on_in(&k.0, "Scan") && !k.there(""));
    }

    #[test]
    fn yes_adds_the_entry_and_taking_it_out_takes_all_of_it() {
        let k = Key::new("yes");
        answer_menu_in(&k.0, true, "Scan").unwrap();
        assert!(menu_is_on_in(&k.0, "Scan") && PLACES.iter().all(|p| k.there(&format!("\\{p}\\command"))));
        // (what another program has there stays)
        set(&format!(r"{}\Drive\shell\other", k.0), None, "x").unwrap();
        set_menu_in(&k.0, false, "").unwrap();
        assert!(!menu_is_on_in(&k.0, "Scan"));
        assert_eq!([r"\Directory", r"\Drive\shell\RustyTree", r"\Drive\shell\other"].map(|p| k.there(p)), [false, false, true]);
        // (taken out once more: nothing there is no error)
        set_menu_in(&k.0, false, "").unwrap();
    }

    #[test]
    fn a_program_that_goes_leaves_the_entry_of_another_one() {
        let k = Key::new("leaves");
        let here = std::env::current_exe().unwrap();
        // (the entry names this program: another one that goes leaves it, this one takes it along)
        answer_menu_in(&k.0, true, "Scan").unwrap();
        leave_menu_in(&k.0, Path::new(r"C:\elsewhere\rustytree.exe")).unwrap();
        assert!(menu_is_on_in(&k.0, "Scan"));
        // (nor does one that comes take it over)
        let label = || {
            let (key, mut v, mut n) = (wide(format!("{}\\{}", k.0, PLACES[0])), [0u16; 64], 128u32);
            unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), null(), RRF_RT_REG_SZ, null_mut(), v.as_mut_ptr().cast(), &mut n) };
            text(&v)
        };
        enter_menu_in(&k.0, Path::new(r"C:\elsewhere\rustytree.exe"), "Other").unwrap();
        assert_eq!(label(), "Scan");
        enter_menu_in(&k.0, &here, "Skanuj").unwrap();
        assert_eq!(label(), "Skanuj");
        leave_menu_in(&k.0, &here).unwrap();
        assert!(!menu_is_on_in(&k.0, "Scan"));
        let addon = |p: &str, file: bool| lies_in_addons(Path::new(p), |f| file && f == Path::new(r"C:\a\addons\rustytree\installed.json"));
        assert!(addon(r"C:\a\addons\rustytree\2701.1.2\rustytree.exe", true) && addon(r"C:\a\addons\rustytree\current\rustytree.exe", true) && addon(r"C:\x\RustyFiles-Addons\y\rustytree.exe", false));
        assert!(!addon(r"C:\a\addons\rustytree\2701.1.2\rustytree.exe", false) && !addon(r"D:\Programs\rustytree.exe", true) && !addon("rustytree.exe", true));
        // an update names the add-on's folder of before, or the one that is always the newest
        let at = |home: &str, v: &str| PathBuf::from(format!(r"{home}\addons\rustytree\{v}\rustytree.exe"));
        let is = |named: &Path, me: &Path| is_anothers(Some(named), me, |_| true);
        assert!(!is(&at(r"C:\a", "0.1"), &at(r"c:\A", "0.2")) && !is(&at(r"C:\a", "current"), &at(r"C:\a", "0.2")) && is(&at(r"D:\b", "0.1"), &at(r"C:\a", "0.1")));
        assert!(!is_anothers(Some(&at(r"D:\b", "0.1")), &at(r"C:\a", "0.1"), |p| !p.starts_with(r"D:\")), "it is gone");
        assert!(!is_anothers(None, &here, |_| true));
    }

    #[test]
    fn the_portable_rustyfiles_around_it_is_found() {
        let root = |me: &str| portable_root_of(Path::new(me), |p| p == Path::new(r"E:\rusty\.portable"));
        assert_eq!(root(r"E:\rusty\data\addons\rustytree\1.0\rustytree.exe"), Some(r"E:\rusty".into()));
        assert_eq!([r"E:\other\data\addons\rustytree\1.0\rustytree.exe", r"E:\rusty\data\x\rustytree\1.0\rustytree.exe", r"E:\rusty\rustytree.exe"].map(root), [None, None, None]);
    }

    #[test]
    fn the_rustyfiles_that_started_it_comes_first() {
        let [by, portable, installed] = [r"D:\trial\rustyfiles.exe", r"E:\rusty\current\rustyfiles.exe", r"C:\Users\x\AppData\Local\rustyfiles\current\rustyfiles.exe"].map(PathBuf::from);
        // (which of the three fit: one that is gone or too old does not)
        let first = |fit: [bool; 3]| {
            let all = [&by, &portable, &installed];
            first_that(Some(by.clone()), Some(portable.clone()), Some(installed.clone()), Vec::new, |p| all.iter().position(|x| *x == p).is_some_and(|i| fit[i]))
        };
        assert_eq!([[true; 3], [false, true, true], [false, false, true], [false; 3]].map(first), [Some(by.clone()), Some(portable.clone()), Some(installed.clone()), None]);
        assert_eq!(first_that(None, None, Some(installed.clone()), || panic!("not asked"), |_| true), Some(installed.clone()));
        // with none of them that fits, the newest that runs
        let [old, new, odd] = [r"D:\a\rustyfiles.exe", r"D:\b\rustyfiles.exe", r"D:\c\rustyfiles.exe"].map(PathBuf::from);
        let version = |p: &Path| if p == new { Some([1, 3, 5]) } else if p == old { Some([1, 3, 2]) } else { None };
        let run = || newest_first(vec![odd.clone(), old.clone(), new.clone()], version);
        assert_eq!(run(), [new.clone(), old.clone(), odd.clone()]);
        assert_eq!(first_that(None, None, Some(installed.clone()), run, |p| version(p).is_some_and(|v| v >= [1, 3, 3])), Some(new.clone()));
        assert_eq!(first_that(None, None, None, run, |p| version(p).is_some_and(|v| v >= [1, 4, 0])), None);
        assert!(is_rustyfiles(&by) && is_rustyfiles(Path::new(r"D:\a\RustyFiles.EXE")) && !is_rustyfiles(Path::new(r"C:\Windows\explorer.exe")) && !is_rustyfiles(Path::new(r"D:\rustyfiles.exe\cmd.exe")));
    }

    #[test]
    fn the_program_that_started_another_is_found() {
        let mut child = std::process::Command::new("cmd").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        let (found, me) = (parent(child.id()), std::env::current_exe().unwrap());
        drop(child.stdin.take());
        let _ = child.wait();
        assert_eq!(found.and_then(|p| p.canonicalize().ok()), me.canonicalize().ok());
        assert_eq!(parent(u32::MAX), None);
    }

    #[test]
    fn a_program_that_runs_for_this_user_is_found() {
        let d = std::env::temp_dir().join(format!("rustytree-running-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // (another name than rustyfiles', which may run here)
        let (name, exe) = ("rustytree-test-running.exe", d.join("rustytree-test-running.exe"));
        std::fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe"), &exe).unwrap();
        assert!(running(name).is_empty());
        let mut child = std::process::Command::new(&exe).args(["/c", "set /p x="]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        let found = running("RustyTree-Test-Running.exe");
        drop(child.stdin.take());
        let _ = child.wait();
        assert_eq!(found.iter().filter_map(|p| p.canonicalize().ok()).collect::<Vec<_>>(), [exe.canonicalize().unwrap()]);
        // (Windows' own are another account's)
        assert!(running("services.exe").is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_menu_entry_outlives_an_update() {
        let at = |v: &str| PathBuf::from(format!(r"C:\Users\x\AppData\Local\rustyfiles-addons\rustytree\{v}\rustytree.exe"));
        let (old, new, own) = (at("0.1.0"), at("0.2.0"), PathBuf::from(r"D:\tools\rustytree.exe"));
        assert_eq!(program(&command(&old)).as_ref(), Some(&old));
        assert_eq!(program("nonsense"), None);
        for (named, me, there, stale) in [(&old, &new, true, true), (&old, &new, false, true), (&new, &new, true, false), (&own, &new, true, true), (&own, &new, false, true), (&new, &own, true, false)] {
            let there = |p: &Path| there && (!p.ends_with("installed.json") || p.starts_with(r"C:\Users"));
            assert_eq!(is_stale(Some(named), me, there, |_| None), stale, "{named:?} {me:?}");
        }
        assert!(is_stale(None, &new, |_| true, |_| None));
        // the add-ons of a portable rustyfiles, and two programs beside each other that are no add-on
        let at = |v: &str| PathBuf::from(format!(r"E:\rustyfiles\data\addons\rustytree\{v}\rustytree.exe"));
        assert!(is_stale(Some(&at("0.1.0")), &at("0.1.1"), |_| true, |_| None));
        assert!(!is_stale(Some(&at("0.1.0")), &at("0.1.1"), |p| !p.ends_with("installed.json"), |_| None));
        // through `current` where there is one, and only for an add-on; an entry of an older RustyTree is brought over once
        let (me, lasting) = (at("0.1.1"), at("current"));
        assert_eq!(steady(&me, |_| true), lasting);
        assert_eq!(steady(&lasting, |_| true), lasting);
        assert_eq!(steady(&me, |p| p != lasting), me);
        assert_eq!(steady(&me, |p| !p.ends_with("installed.json")), me);
        assert!(is_stale(Some(&me), &lasting, |_| true, |_| None) && !is_stale(Some(&lasting), &lasting, |_| true, |_| None));
        // what `--uninstall` says: refused is not gone
        assert_eq!([0, 2, 3, 5].map(is_away), [true, true, true, false]);
    }

    #[test]
    fn a_newer_program_started_by_itself_takes_the_entry_of_an_older_one() {
        let own = |v: &str| PathBuf::from(format!(r"D:\tools\RustyTree {v}\rustytree.exe"));
        let addon = |v: &str| PathBuf::from(format!(r"C:\rf\addons\rustytree\{v}\rustytree.exe"));
        // (the version stands in the folder's name; "x": a file that is not surely a RustyTree)
        let version = |p: &Path| {
            let v = p.parent()?.file_name()?.to_str()?.trim_start_matches("RustyTree ").to_string();
            let n: Vec<u16> = v.split('.').map_while(|x| x.parse().ok()).collect();
            <[u16; 3]>::try_from(n).ok()
        };
        let stale = |named: &Path, me: &Path| is_stale(Some(named), me, |p| !p.ends_with("installed.json") || p.starts_with(r"C:\rf"), version);
        assert!(stale(&own("2612.28.5"), &own("2612.30.1")) && stale(&own("2612.30.9"), &own("2612.30.10")) && stale(&own("2612.30.1"), &own("2701.1.1")));
        // an older one, and the same one in another folder, leave it alone; so does any when one of the two is not known
        assert!(!stale(&own("2612.30.1"), &own("2612.28.5")) && !stale(&own("2612.30.1"), Path::new(r"E:\RustyTree 2612.30.1\rustytree.exe")));
        assert!(!stale(&own("x"), &own("2612.30.1")) && !stale(&own("2612.28.5"), &own("x")));
        // an add-on's entry stays with it, and an add-on takes it from any, as before
        assert!(!stale(&addon("2612.28.5"), &own("2612.30.1")) && !stale(&addon("current"), &own("2612.30.1")));
        assert!(stale(&own("2612.30.1"), &addon("2612.28.5")) && stale(&own("x"), &addon("2612.28.5")));
        // read from real files: a program of Windows is none of ours
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert_eq!(crate::preview::version_of_rustytree(&windows.join("explorer.exe")), None);
    }

    #[test]
    fn an_entry_of_something_else_is_not_touched_and_none_is_made() {
        let k = Key::new("elses");
        assert!(!menu_is_on_in(&k.0, "Scan") && !k.there(""));
        let other = command(&PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe"));
        set(&format!("{}\\{}\\command", k.0, PLACES[0]), None, &other).unwrap();
        assert!(menu_is_on_in(&k.0, "Scan"));
        assert_eq!(entries_in(&k.0), [Some(other), None]);
    }
}
