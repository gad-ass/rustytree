//! Whether there is a newer RustyTree: one question to GitHub, once a day at most, and only after the user said yes to it. What comes
//! back is taken for a number and nothing else: the address of a page or a file never comes from there.
//!
//! An add-on does not ask: rustyfiles looks after its versions.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fetch::{self, Bad, Part};
use crate::settings::write_whole;
use crate::win::Turn;

/// Names the newest release; those for trying out are not among them.
const NEWEST: &str = "https://api.github.com/repos/gad-ass/rustytree/releases/latest";
/// Where the versions are, for the browser.
pub const PAGE: &str = "https://github.com/gad-ass/rustytree/releases";
/// The answer has all the words about a release in it. None was ever near this.
const LONGEST: usize = 1 << 20;
const DAY: u64 = 24 * 3600 * 1000;
/// So often the question about it comes when nobody answers it.
const TIMES: u8 = 2;

/// The number of a version: year and month, day, and which one of that day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Number(u32, u32, u32);

impl Number {
    /// `2701.1.2`, and nothing that only looks like it.
    pub fn read(s: &str) -> Option<Number> {
        let parts: Vec<&str> = s.split('.').collect();
        let [month, day, n] = parts[..] else { return None };
        let of = |s: &str, longest: usize| ((1..=longest).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
        let v = Number(of(month, 4)?, of(day, 2)?, of(n, 3)?);
        (month.len() == 4 && (1..=12).contains(&(v.0 % 100)) && (1..=31).contains(&v.1) && v.2 > 0).then_some(v)
    }

    /// From what a file says about itself.
    pub fn of([month, day, n]: [u16; 3]) -> Option<Number> {
        Number::read(&format!("{month}.{day}.{n}"))
    }

    /// Of this program.
    pub fn own() -> Number {
        Number::read(env!("CARGO_PKG_VERSION")).unwrap_or(Number(0, 0, 0))
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// What is remembered of it, beside the settings. (It is no choice, and two windows at once must not ask twice.)
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// When GitHub was asked, in milliseconds since 1970.
    last: u64,
    newest: String,
    /// So often the question was on the screen.
    shown: u8,
    /// The programs an update has put files beside (`swap`): only what is written down here is ever taken away again.
    swapped: Vec<String>,
}

#[cfg(test)]
thread_local!(static IN: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) });

/// Another file, for the tests of this thread.
#[cfg(test)]
pub fn tests_note_in(f: Option<PathBuf>) {
    IN.set(f);
}

fn file() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(f) = IN.with_borrow(|f| f.clone()) {
        return Some(f);
    }
    Some(crate::settings::file()?.with_file_name("updates.json"))
}

fn read(f: &Path) -> Told {
    std::fs::read_to_string(f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write(f: &Path, t: &Told) -> Option<()> {
    write_whole(f, &serde_json::to_string_pretty(t).ok()?).ok()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Whether nobody answered the question yet, and it was not there too often. Not on the interface thread, like all below.
pub fn may_be_asked() -> bool {
    file().is_some_and(|f| read(&f).shown < TIMES)
}

/// The question is on the screen.
pub fn was_shown() {
    let (Some(f), Some(_turn)) = (file(), Turn::take(5_000)) else { return };
    let mut t = read(&f);
    t.shown = t.shown.saturating_add(1);
    write(&f, &t);
}

/// Writes down that there are files of ours beside the program `exe`, or that there are none any more.
pub fn note(exe: &Path, on: bool) -> Option<()> {
    let (f, _turn) = (file()?, Turn::take(5_000)?);
    let (mut t, name) = (read(&f), exe.to_string_lossy());
    t.swapped.retain(|s| !s.eq_ignore_ascii_case(&name));
    if on {
        t.swapped.push(name.into_owned());
    }
    write(&f, &t)
}

pub fn is_noted(exe: &Path) -> bool {
    file().is_some_and(|f| read(&f).swapped.iter().any(|s| exe.as_os_str().eq_ignore_ascii_case(s)))
}

/// The newer version, if there is one: asks when that was not done for a day, else what came of it then. Silent when it did not work.
pub fn look() -> Option<Number> {
    look_in(&file()?, now(), Number::own(), ask)
}

fn look_in(f: &Path, now: u64, own: Number, ask: impl Fn() -> Option<Number>) -> Option<Number> {
    let newer = |t: &Told| Number::read(&t.newest).filter(|&n| n > own);
    {
        let _turn = Turn::take(5_000)?;
        let mut t = read(f);
        // (a time still to come is a clock that was set back)
        if t.last <= now && now - t.last < DAY {
            return newer(&t);
        }
        // (written down before: what fails is not asked again all day either, and what cannot be written down is not asked at all)
        t.last = now;
        write(f, &t)?;
    }
    let found = ask();
    let _turn = Turn::take(5_000)?;
    let mut t = read(f);
    if let Some(n) = found {
        t.newest = n.to_string();
        write(f, &t);
    }
    newer(&t)
}

#[cfg(not(feature = "trial_bin"))]
fn ask() -> Option<Number> {
    ask_by(fetch::ask)
}

/// In a trial nobody is asked: the answer is given.
#[cfg(feature = "trial_bin")]
fn ask() -> Option<Number> {
    let _ = fetch::ask;
    let page = format!(r#"{{"tag_name":"v{}"}}"#, std::env::var("RUSTYTREE_TRIAL_NEWEST").ok()?);
    ask_by(|_, part| part(page.as_bytes()))
}

fn ask_by(get: impl Fn(&str, Part) -> Result<(), Bad>) -> Option<Number> {
    let mut page = Vec::new();
    get(NEWEST, &mut |part| {
        page.extend_from_slice(part);
        if page.len() > LONGEST { Err(Bad::Damaged(NEWEST.into())) } else { Ok(()) }
    }).ok()?;
    number_in(&page)
}

fn number_in(page: &[u8]) -> Option<Number> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let r: Release = serde_json::from_slice(page).ok()?;
    Number::read(r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn n(s: &str) -> Number {
        Number::read(s).unwrap()
    }

    #[test]
    fn versions_are_numbers_and_compared_as_such() {
        assert!(n("2701.1.10") > n("2701.1.9") && n("2701.10.1") > n("2701.9.30") && n("2701.1.1") > n("2612.31.7"));
        assert_eq!((n("2701.01.02"), n("2701.1.2").to_string()), (n("2701.1.2"), "2701.1.2".into()));
        for bad in ["", "2701", "2701.1", "2701.1.2.3", "v2701.1.2", "2701.1.2-beta", "2701.13.x", "2713.1.1", "2700.1.1", "2701.0.1", "2701.32.1", "2701.1.0", "701.1.1", "27011.1.1", "2701.001.1", "2701.1.1000", "2701.+1.1", " 2701.1.1", "2701.1.1 ", "2701..1", "²701.1.1"] {
            assert_eq!(Number::read(bad), None, "{bad:?}");
        }
        assert!(Number::own() > n("2612.1.1"), "the version of this program is one");
    }

    #[test]
    fn what_an_update_left_is_written_down() {
        let d = std::env::temp_dir().join(format!("rustytree-noted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        tests_note_in(Some(d.join("updates.json")));
        let (a, b) = (Path::new(r"C:\a\rustytree.exe"), Path::new(r"C:\b\rustytree.exe"));
        note(a, true).unwrap();
        note(b, true).unwrap();
        was_shown();
        note(Path::new(r"c:\A\RustyTree.exe"), false).unwrap();
        assert_eq!((is_noted(a), is_noted(Path::new(r"c:\B\RUSTYTREE.exe")), is_noted(Path::new(r"C:\b\other.exe")), read(&file().unwrap()).shown), (false, true, false, 1));
        tests_note_in(None);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!((Number::of([2701, 5, 1]), Number::of([0, 0, 0])), (Some(n("2701.5.1")), None));
    }

    #[test]
    fn only_a_number_is_taken_from_the_answer() {
        assert_eq!(number_in(br#"{"tag_name":"v2701.5.1","html_url":"https://example.com/","body":"x"}"#), Some(n("2701.5.1")));
        for bad in [&b""[..], b"{}", b"[]", b"no", br#"{"tag_name":7}"#, br#"{"tag_name":"https://example.com/"}"#, br#"{"tag_name":"v2701.5.1/../x"}"#, b"\xff\xfe"] {
            assert_eq!(number_in(bad), None);
        }
        // (one that never ends is not read to the end)
        let sent = Cell::new(0);
        let r = ask_by(|url, part| {
            assert_eq!(url, NEWEST);
            loop {
                sent.set(sent.get() + 1);
                part(&[b' '; 1 << 16])?;
            }
        });
        assert!(r.is_none() && sent.get() < 20);
    }

    #[test]
    fn it_is_asked_once_a_day_and_what_fails_is_quiet() {
        let d = std::env::temp_dir().join(format!("rustytree-updates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("updates.json");
        let (asked, own) = (Cell::new(0), n("2701.1.2"));
        let look = |at: u64, answer: Option<&str>| {
            look_in(&f, at, own, || {
                asked.set(asked.get() + 1);
                answer.map(n)
            })
        };
        let t = 1_800_000_000_000;
        // no network: nothing is said, and it waits for the next day
        assert_eq!((look(t, None), look(t + 1000, Some("2701.5.1")), asked.get()), (None, None, 1));
        // there is one: remembered for the starts of the same day
        assert_eq!((look(t + DAY, Some("2701.5.1")), look(t + DAY + 1, None), asked.get()), (Some(n("2701.5.1")), Some(n("2701.5.1")), 2));
        // no network again: what was known stays known
        assert_eq!((look(t + 2 * DAY, None), asked.get()), (Some(n("2701.5.1")), 3));
        // the clock was set back: asked, and then not again
        assert_eq!((look(t, Some("2701.5.1")).is_some(), look(t + 5, None).is_some(), asked.get()), (true, true, 4));
        // this one is the newest, or newer than what is out
        for same in ["2701.1.2", "2612.31.9"] {
            assert_eq!(look(t + 9 * DAY + n(same).2 as u64 * DAY, Some(same)), None);
        }
        // a file that is none, and one somebody wrote odd things into
        std::fs::write(&f, "{").unwrap();
        assert_eq!(look(t + 50 * DAY, Some("2701.5.1")), Some(n("2701.5.1")));
        std::fs::write(&f, format!(r#"{{"last":{},"newest":"9999.99.99"}}"#, t + 60 * DAY)).unwrap();
        assert_eq!(look(t + 60 * DAY, None), None);
        // where nothing can be written down nobody is asked
        let before = asked.get();
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::write(&d, "a file in the place of the folder").unwrap();
        assert_eq!((look(t + 90 * DAY, Some("2701.5.1")), asked.get()), (None, before));
        std::fs::remove_file(&d).unwrap();
    }

    /// Asks GitHub for real.
    #[test]
    #[ignore = "asks GitHub once"]
    fn really_the_newest_release_has_a_number() {
        let n = ask_by(fetch::ask);
        eprintln!("the newest release: {n:?}");
        assert!(n.is_some());
    }
}
