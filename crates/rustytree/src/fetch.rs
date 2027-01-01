//! The preview for a computer without rustyfiles: the official portable rustyfiles, fetched once the user said yes, into a folder of our
//! own. Nothing here runs before that. It is also what all in this program that uses the network goes through: besides this only `updates`
//! and `swap`.
//!
//! WHAT IS TRUSTED: only a file of a release of `gelenmedya/rustyfiles`, asked for over HTTPS, whose size and SHA-256 are those GitHub
//! names for it. Without that sum nothing is fetched, and what does not fit it is never unpacked or started. A portable copy keeps its
//! settings beside itself (filled at its first start with a copy of those in AppData, if there are any), so an installed rustyfiles is not touched by it, nor by its removal.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCryptOpenAlgorithmProvider};

/// About so much is fetched, and so much it takes on the disk: said in the question, before anything is asked of the network.
pub const ABOUT: u64 = 45 << 20;
pub const UNPACKED: u64 = 109 << 20;
/// No release was ever near it: whatever is larger is not what was meant.
const MOST: u64 = 300 << 20;
const NEWEST: &str = "https://api.github.com/repos/gelenmedya/rustyfiles/releases/latest";
const FROM: &str = "https://github.com/gelenmedya/rustyfiles/releases/download/";
/// Where the user finds it, when this program could not fetch it.
pub const PAGE: &str = "https://github.com/gelenmedya/rustyfiles/releases";
const FILE: &str = if cfg!(target_arch = "aarch64") { "rustyfiles-win-arm64-Portable.zip" } else { "rustyfiles-win-Portable.zip" };

/// How far it is, for the window; and its Stop.
#[derive(Default)]
pub struct Fetch {
    stop: AtomicBool,
    done: AtomicU64,
    all: AtomicU64,
    version: Mutex<String>,
    checking: AtomicBool,
}

impl Fetch {
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// The bytes that are here, and all of them; 0 while that is not known.
    pub fn bytes(&self) -> (u64, u64) {
        (self.done.load(Relaxed), self.all.load(Relaxed))
    }

    pub fn version(&self) -> String {
        self.version.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// All of it is here: it is unpacked and looked at.
    pub fn is_checking(&self) -> bool {
        self.checking.load(Relaxed)
    }

    /// So much will come, of that version.
    pub fn expects(&self, version: String, all: u64) {
        *self.version.lock().unwrap_or_else(|e| e.into_inner()) = version;
        self.all.store(all, Relaxed);
    }

    pub fn came(&self, n: u64) {
        self.done.store(n, Relaxed);
    }

    pub fn checks(&self) {
        self.checking.store(true, Relaxed);
    }

    pub fn go_on(&self) -> Result<(), Bad> {
        if self.is_stopped() { Err(Bad::Stopped) } else { Ok(()) }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    Stopped,
    NoServer,
    /// GitHub answers, but does not give it out for now.
    Refused,
    /// Not the file that was promised.
    Damaged(String),
    Other(String),
}

impl From<io::Error> for Bad {
    fn from(e: io::Error) -> Bad {
        match e.raw_os_error() {
            // (the numbers of WinHTTP, for which Windows has no words)
            Some(12_000..=12_999) => Bad::NoServer,
            _ => Bad::Other(e.to_string()),
        }
    }
}

/// What a server's answer other than "here it is" means.
fn no(host: &str, code: u32) -> Bad {
    match code {
        // (too many were asked for from this address, which GitHub also says with 403; or something is broken there)
        403 | 429 | 500..=599 => Bad::Refused,
        _ => Bad::Other(format!("{host}: HTTP {code}")),
    }
}

/// Where our copy lies, whether it is there or not.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|l| !l.is_empty())?).join("RustyTree").join("preview"))
}

/// Is this a program of our copy? It is for the preview only: nothing else is opened with it.
pub fn is_ours(p: &Path) -> bool {
    folder().is_some_and(|f| lies_in(p, &f))
}

fn lies_in(p: &Path, folder: &Path) -> bool {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    low(p).starts_with(&format!("{}\\", low(folder)))
}

/// Our copy, when there is one that `fits`.
pub fn program(fits: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    program_in(&folder()?, fits)
}

fn program_in(folder: &Path, fits: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(folder).ok()?.flatten().filter(|e| e.file_name() != UNPACKING).map(|e| e.path().join(r"current\rustyfiles.exe")).filter(|p| p.is_file() && fits(p)).collect();
    all.sort();
    all.pop()
}

const UNPACKING: &str = "unpacking";

/// What the newest release has for this computer.
#[derive(Debug, PartialEq, Eq)]
struct Offer {
    version: String,
    url: String,
    size: u64,
    sum: String,
}

/// `None` when anything is missing or not as it should be, the sum above all.
fn offer(json: &[u8]) -> Option<Offer> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    // (it becomes the name of a folder)
    if version.is_empty() || version.starts_with('.') || !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) {
        return None;
    }
    let a = v["assets"].as_array()?.iter().find(|a| a["name"] == FILE)?;
    let sum = a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let (url, size) = (a["browser_download_url"].as_str()?.to_string(), a["size"].as_u64()?);
    let is_sum = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
    (is_sum && url.starts_with(FROM) && url.ends_with(FILE) && (1..=MOST).contains(&size)).then_some(Offer { version, url, size, sum })
}

/// Fetches it, checks it and puts it into place. Not on the interface thread.
pub fn fetch(f: &Fetch, fits: impl Fn(&Path) -> bool) -> Result<(), Bad> {
    let folder = folder().ok_or_else(|| Bad::Other("LOCALAPPDATA".into()))?;
    fetch_into(&folder, f, fits, get)
}

/// Hands a page or a file over in parts.
pub type Part<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), Bad>;

fn fetch_into(folder: &Path, f: &Fetch, fits: impl Fn(&Path) -> bool, get: impl Fn(&str, Part) -> Result<(), Bad>) -> Result<(), Bad> {
    let mut page = Vec::new();
    get(NEWEST, &mut |part| {
        page.extend_from_slice(part);
        if page.len() > 8 << 20 { Err(Bad::Damaged(NEWEST.into())) } else { f.go_on() }
    })?;
    let o = offer(&page).ok_or_else(|| Bad::Damaged(format!("{FILE}, SHA-256")))?;
    f.expects(o.version.clone(), o.size);
    fs::create_dir_all(folder)?;
    // (one window at a time: what an earlier one left behind here is then nobody's)
    let _turn = OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(folder.join("lock"))?;
    let (zip, unpacking) = (folder.join("download.zip"), folder.join(UNPACKING));
    let r = bring(&o, &zip, f, &get).and_then(|_| {
        f.checks();
        put(&zip, &unpacking, &folder.join(&o.version), f, fits)
    });
    let _ = fs::remove_file(&zip);
    if unpacking.exists() {
        let _ = fs::remove_dir_all(&unpacking);
    }
    r
}

/// The file itself, counted and summed up while it comes.
fn bring(o: &Offer, zip: &Path, f: &Fetch, get: impl Fn(&str, Part) -> Result<(), Bad>) -> Result<(), Bad> {
    let (mut file, mut sum, mut n) = (File::create(zip)?, Sum::new()?, 0);
    get(&o.url, &mut |part| {
        n += part.len() as u64;
        if n > o.size {
            return Err(Bad::Damaged(format!("{FILE}, > {}", o.size)));
        }
        sum.add(part)?;
        file.write_all(part)?;
        f.came(n);
        f.go_on()
    })?;
    file.sync_all()?;
    if n != o.size || sum.end()? != o.sum {
        return Err(Bad::Damaged(format!("{FILE}, SHA-256")));
    }
    Ok(())
}

/// What Windows unpacks with. (Its full path: another `tar` may come first in the user's.)
pub fn tar() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\tar.exe")
}

/// Unpacks what was checked, with the program Windows has for it, and takes it only when the preview is in it.
fn put(zip: &Path, unpacking: &Path, to: &Path, f: &Fetch, fits: impl Fn(&Path) -> bool) -> Result<(), Bad> {
    if unpacking.exists() {
        fs::remove_dir_all(unpacking)?;
    }
    fs::create_dir(unpacking)?;
    let mut c = Command::new(tar()).arg("-xf").arg(zip).arg("-C").arg(unpacking).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()?;
    let end = loop {
        if let Some(end) = c.try_wait()? {
            break end;
        }
        if f.is_stopped() {
            let _ = c.kill();
            let _ = c.wait();
            return Err(Bad::Stopped);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // (without the sign of a portable copy it would use the settings of an installed one)
    if !end.success() || !unpacking.join(".portable").is_file() || !fits(&unpacking.join(r"current\rustyfiles.exe")) {
        return Err(Bad::Damaged(FILE.into()));
    }
    if to.exists() {
        // (one that did not fit, or it would not have been fetched again)
        fs::remove_dir_all(to)?;
    }
    // (whatever looks at new programs may hold it for a moment)
    for i in 0.. {
        match fs::rename(unpacking, to) {
            Err(_) if i < 20 => std::thread::sleep(Duration::from_millis(250)),
            r => return Ok(r?),
        }
    }
    Ok(())
}

/// A SHA-256, by Windows.
pub struct Sum(BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE);

impl Sum {
    pub fn new() -> io::Result<Sum> {
        let mut s = Sum(null_mut(), null_mut());
        unsafe {
            done(BCryptOpenAlgorithmProvider(&mut s.0, BCRYPT_SHA256_ALGORITHM, null(), 0))?;
            done(BCryptCreateHash(s.0, &mut s.1, null_mut(), 0, null(), 0, 0))?;
        }
        Ok(s)
    }

    pub fn add(&mut self, part: &[u8]) -> io::Result<()> {
        done(unsafe { BCryptHashData(self.1, part.as_ptr(), part.len() as u32, 0) })
    }

    pub fn end(self) -> io::Result<String> {
        let mut out = [0u8; 32];
        done(unsafe { BCryptFinishHash(self.1, out.as_mut_ptr(), 32, 0) })?;
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sum {
    fn drop(&mut self) {
        unsafe {
            if !self.1.is_null() {
                BCryptDestroyHash(self.1);
            }
            if !self.0.is_null() {
                BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}

fn done(status: i32) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::other(format!("SHA-256 0x{status:08X}"))) }
}

struct Net(*mut core::ffi::c_void);

impl Net {
    fn of(h: *mut core::ffi::c_void) -> io::Result<Net> {
        if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Net(h)) }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// One GET over HTTPS. Windows checks the certificate, and never follows a way that leads out of HTTPS.
fn get(url: &str, part: Part) -> Result<(), Bad> {
    get_by(url, 1, true, part).map(|_| ())
}

/// The same for a short answer nobody waits for: sooner given up, and from that very address or not at all.
pub fn ask(url: &str, part: Part) -> Result<(), Bad> {
    let from = std::time::Instant::now();
    match get_by(url, 3, false, &mut |p| if from.elapsed() > Duration::from_secs(20) { Err(Bad::NoServer) } else { part(p) })? {
        None => Ok(()),
        Some(_) => Err(Bad::Refused),
    }
}

/// A file of a release on GitHub. It sends on to the servers where its files lie, and only to those it is followed.
pub fn from_github(url: &str, part: Part) -> Result<(), Bad> {
    follow(url, is_githubs, part)
}

fn follow(url: &str, may: impl Fn(&str) -> bool, part: Part) -> Result<(), Bad> {
    let mut url = url.to_string();
    for _ in 0..4 {
        if !may(&url) {
            break;
        }
        match get_by(&url, 1, false, &mut *part)? {
            None => return Ok(()),
            Some(on) => url = on,
        }
    }
    Err(Bad::Refused)
}

/// An address at GitHub, or at the servers of its files. Anything odd before the path (a name, a port) is no such address.
fn is_githubs(url: &str) -> bool {
    url.strip_prefix("https://").and_then(|u| u.split_once('/')).is_some_and(|(host, _)| {
        let plain = host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
        plain && (host == "github.com" || host.strip_suffix(".githubusercontent.com").is_some_and(|h| !h.is_empty()))
    })
}

/// Whose it is, where it listens, what is asked for there, and whether over HTTPS: always.
fn parts_of(url: &str) -> Option<(&str, u16, &str, bool)> {
    // (a test has a server of its own, which nothing else can ask for)
    #[cfg(test)]
    if let Some(u) = url.strip_prefix("http://127.0.0.1:") {
        let (port, path) = u.split_at_checked(u.find('/')?)?;
        return Some(("127.0.0.1", port.parse().ok()?, path, false));
    }
    let u = url.strip_prefix("https://")?;
    let (host, path) = u.split_at_checked(u.find('/')?)?;
    Some((host, 443, path, true))
}

/// `hurry`: so many times sooner it is given up when nothing comes. `follow`: where GitHub sends us on to; else that address is handed back.
fn get_by(url: &str, hurry: i32, follow: bool, part: Part) -> Result<Option<String>, Bad> {
    let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain([0]).collect::<Vec<u16>>();
    let ok = |r: i32| if r != 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    let (host, port, path, secure) = parts_of(url).ok_or_else(|| Bad::Other(url.into()))?;
    unsafe {
        // (GitHub wants a name of whoever asks: only the program's, nothing of the user or the computer)
        let session = Net::of(WinHttpOpen(wide("RustyTree").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        ok(WinHttpSetTimeouts(session.0, 15_000 / hurry, 15_000 / hurry, 30_000 / hurry, 30_000 / hurry))?;
        let server = Net::of(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let r = Net::of(WinHttpOpenRequest(server.0, wide("GET").as_ptr(), wide(path).as_ptr(), null(), null(), null(), if secure { WINHTTP_FLAG_SECURE } else { 0 }))?;
        if !follow {
            let off = WINHTTP_DISABLE_REDIRECTS;
            ok(WinHttpSetOption(r.0, WINHTTP_OPTION_DISABLE_FEATURE, (&raw const off).cast(), 4))?;
        }
        ok(WinHttpSendRequest(r.0, null(), 0, null(), 0, 0, 0))?;
        ok(WinHttpReceiveResponse(r.0, null_mut()))?;
        let (mut code, mut n) = (0u32, 4u32);
        ok(WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&raw mut code).cast(), &mut n, null_mut()))?;
        if !follow && matches!(code, 301 | 302 | 303 | 307 | 308) {
            // (in bytes, with the zero at its end; an address is never longer than that)
            let (mut to, mut n) = (vec![0u16; 8192], 16_384u32);
            ok(WinHttpQueryHeaders(r.0, WINHTTP_QUERY_LOCATION, null(), to.as_mut_ptr().cast(), &mut n, null_mut()))?;
            return Ok(Some(String::from_utf16_lossy(&to[..n as usize / 2])));
        }
        if code != 200 {
            return Err(no(host, code));
        }
        let mut some = vec![0u8; 1 << 16];
        loop {
            let mut n = 0;
            ok(WinHttpReadData(r.0, some.as_mut_ptr().cast(), some.len() as u32, &mut n))?;
            if n == 0 {
                return Ok(None);
            }
            part(&some[..n as usize])?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sum_of(b: &[u8]) -> String {
        let mut s = Sum::new().unwrap();
        b.chunks(7).for_each(|c| s.add(c).unwrap());
        s.end().unwrap()
    }

    fn page(url: &str, size: usize, digest: &str) -> String {
        format!(r#"{{"tag_name":"v1.3.5","assets":[{{"name":"other.zip"}},{{"name":"{FILE}","size":{size},"digest":{digest},"browser_download_url":"{url}"}}]}}"#)
    }

    #[test]
    fn a_sum_is_the_known_one() {
        assert_eq!(sum_of(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_server_that_is_away_or_refuses_is_told_from_other_errors() {
        // (no name found, no connection, too slow)
        for e in [12_007, 12_029, 12_002] {
            assert_eq!(Bad::from(io::Error::from_raw_os_error(e)), Bad::NoServer);
        }
        assert!([403, 429, 500, 503].iter().all(|&c| no("api.github.com", c) == Bad::Refused));
        assert_eq!(no("api.github.com", 404), Bad::Other("api.github.com: HTTP 404".into()));
        assert!(matches!(Bad::from(io::Error::from_raw_os_error(112)), Bad::Other(_)), "a full disk is no matter of the server");
    }

    #[test]
    fn only_github_is_followed_to_where_its_files_lie() {
        for good in ["https://github.com/a/b", "https://release-assets.githubusercontent.com/x?y=https://z/", "https://objects.githubusercontent.com/"] {
            assert!(is_githubs(good), "{good}");
        }
        for bad in ["http://github.com/a", "https://github.com", "https://github.com.example.com/", "https://example.com/github.com/", "https://github.com@example.com/", "https://github.com:444/", "https://githubusercontent.com/", "https://.githubusercontent.com/", "https://xgithubusercontent.com/", "https://GITHUB.com/", "//github.com/x", "/x", ""] {
            assert!(!is_githubs(bad), "{bad}");
        }
    }

    /// Answers so many questions on a port of this computer, and says what was asked for.
    fn server(answers: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::Read;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        (at, std::thread::spawn(move || answers.into_iter().map(|a| {
            let (mut c, _) = l.accept().unwrap();
            let mut asked = Vec::new();
            let mut some = [0; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = c.read(&mut some).unwrap();
                asked.extend_from_slice(&some[..n]);
            }
            let _ = c.write_all(&a);
            String::from_utf8_lossy(&asked).lines().next().unwrap_or_default().to_string()
        }).collect()))
    }

    #[test]
    fn a_way_on_is_gone_only_where_it_may_go() {
        let on = |to: &str| format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes();
        let file = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".to_vec();
        let go = |url: &str, may: &dyn Fn(&str) -> bool| {
            let mut all = Vec::new();
            follow(url, may, &mut |p| { all.extend_from_slice(p); Ok(()) }).map(|_| all)
        };
        // to the next server and its file
        let (b, second) = server(vec![file.clone()]);
        let (a, first) = server(vec![on(&format!("{b}/file?x=1"))]);
        assert_eq!(go(&format!("{a}/start"), &|_| true), Ok(b"hello".to_vec()));
        assert_eq!((first.join().unwrap(), second.join().unwrap()), (vec!["GET /start HTTP/1.1".to_string()], vec!["GET /file?x=1 HTTP/1.1".to_string()]));
        // somewhere else: nobody is asked there
        let (a, first) = server(vec![on("https://example.com/file")]);
        assert_eq!(go(&format!("{a}/"), &|u| u.starts_with(&a) || is_githubs(u)), Err(Bad::Refused));
        first.join().unwrap();
        // round and round
        let (a, first) = server(vec![on("/"), vec![], vec![]]);
        assert_eq!(go(&format!("{a}/"), &|u| u.starts_with("http")), Err(Bad::Refused), "only whole addresses");
        drop(first);
        // (a file that ends in the middle is no error of WinHTTP's: whoever asks for one counts it and sums it up)
        let (a, first) = server(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\nhello".to_vec()]);
        assert_eq!(go(&format!("{a}/"), &|_| true).unwrap_or(b"hello".to_vec()), b"hello".to_vec());
        first.join().unwrap();
        // and the short question never goes on
        let (a, first) = server(vec![on(&format!("{b}/"))]);
        assert_eq!(ask(&format!("{a}/"), &mut |_| Ok(())), Err(Bad::Refused));
        first.join().unwrap();
    }

    #[test]
    fn only_an_official_file_with_its_sum_is_taken() {
        let (sum, url) = (format!("\"sha256:{}\"", "a".repeat(64)), format!("{FROM}v1.3.5/{FILE}"));
        let o = offer(page(&url, 5, &sum).as_bytes()).unwrap();
        assert_eq!((o.version.as_str(), o.size, o.url.as_str()), ("1.3.5", 5, url.as_str()));
        for bad in [
            page(&url, 5, "null"), page(&url, 5, "\"sha256:abc\""), page(&url, 5, &sum.replace("sha256", "md5")), page(&url, 0, &sum), page(&url, MOST as usize + 1, &sum),
            page(&url.replace("gelenmedya", "somebody"), 5, &sum), page(&url.replace("https", "http"), 5, &sum), page(&url, 5, &sum).replace("v1.3.5\",", "..\\\\x\","), "{}".into(), "no".into(),
        ] {
            assert_eq!(offer(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn what_was_fetched_is_checked_before_it_is_unpacked() {
        let t = Temp(std::env::temp_dir().join(format!("rustytree-fetch-{}", std::process::id())));
        let (from, to) = (t.0.join("from"), t.0.join("to"));
        fs::create_dir_all(from.join("current")).unwrap();
        fs::write(from.join(".portable"), "").unwrap();
        fs::write(from.join(r"current\rustyfiles.exe"), "a program").unwrap();
        let zip = t.0.join("x.zip");
        let made = Command::new(r"C:\Windows\System32\tar.exe").args(["-a", "-cf"]).arg(&zip).arg("-C").arg(&from).args([".portable", "current"]).status().unwrap();
        assert!(made.success());
        let zip = fs::read(zip).unwrap();
        let url = format!("{FROM}v1.3.5/{FILE}");
        let asked = RefCell::new(Vec::new());
        let go = |sum: &str, sent: &[u8], f: &Fetch, fits: bool| {
            asked.borrow_mut().clear();
            fetch_into(&to, f, |p| fits && p.is_file(), |u, part| {
                asked.borrow_mut().push(u.to_string());
                if u == NEWEST { part(page(&url, zip.len(), sum).as_bytes()) } else { sent.chunks(50).try_for_each(part) }
            })
        };
        let there = || program_in(&to, |_| true);
        let right = format!("\"sha256:{}\"", sum_of(&zip));
        // without a sum the file is not even asked for
        assert!(matches!(go("null", &zip, &Fetch::default(), true), Err(Bad::Damaged(_))));
        assert_eq!(asked.borrow().len(), 1);
        // one byte differs, one is missing, one too many
        let mut other = zip.clone();
        other[20] ^= 1;
        let more = [zip.clone(), vec![0]].concat();
        for bad in [&other[..], &zip[1..], &more[..]] {
            assert!(matches!(go(&right, bad, &Fetch::default(), true), Err(Bad::Damaged(_))));
            assert_eq!(there(), None);
        }
        // stopped, and one that is not what the preview needs
        let f = Fetch::default();
        f.stop();
        assert_eq!(go(&right, &zip, &f, true), Err(Bad::Stopped));
        assert!(matches!(go(&right, &zip, &Fetch::default(), false), Err(Bad::Damaged(_))));
        assert_eq!(there(), None);
        assert!(!to.join("download.zip").exists() && !to.join(UNPACKING).exists());
        let f = Fetch::default();
        assert_eq!(go(&right, &zip, &f, true), Ok(()));
        assert_eq!((there(), f.bytes(), f.version().as_str()), (Some(to.join(r"1.3.5\current\rustyfiles.exe")), (zip.len() as u64, zip.len() as u64), "1.3.5"));
        assert!(!to.join("download.zip").exists() && !to.join(UNPACKING).exists());
        // it is for the preview only, whatever way it is found
        assert!(lies_in(&there().unwrap(), &to) && !lies_in(&t.0.join(r"to2\rustyfiles.exe"), &to));
    }
}
