//! A finished scan in a file, to be looked at or compared with a later one: `.rustytree`.
//!
//! What the file is made of, all numbers little-endian:
//! - 8 bytes that say what it is, the format's number (u32), and how long the head is (u32);
//! - the head ([`Head`]): of which folder, when, how much. It can be read alone, so a list of saved scans opens no whole file;
//! - the folders, outside in. Each has its state, the number of its entries, and the entries by name: of a name only what differs from
//!   the one before it, of a date the distance to the one before it, of the size on disk nothing where it is the size in whole clusters;
//! - the SHA-256 of everything before it.
//!
//! A file may be damaged, or made by somebody else to do harm. So the checksum is looked at first, every number is held against what is
//! left of the file before anything is made of it, and a name that would lead out of its folder makes the file a wrong one.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::kind::Kind;
use crate::seg::{to_utf16, to_wtf8};
use crate::sys::Sha;
use crate::tree::{AWAY, CLOUD, DIR, Entry, LINK, POINTS, State, Tree, Worker};

const MAGIC: [u8; 8] = *b"RSTYTREE";
pub const FORMAT: u32 = 1;
/// The most entries that are read: 2 GB in memory.
const MOST: u32 = 50_000_000;
/// The longest file that is read.
const LONGEST: u64 = 2 << 30;
/// A name on a Windows drive has 255 units at most, of three bytes each.
const NAME: usize = 255 * 3;
/// A path has 32767 units at most.
const HEAD: usize = 32_767 * 3 + 256;
/// The names may take so many times the file's own length: they are kept by their differences.
const NAMES: u64 = 40;
/// An entry takes so many bytes at least: its flags, two lengths, a letter, its date.
const LEAST: usize = 5;
const CLUSTER: u64 = 4096;

const KEPT: u8 = DIR | LINK | POINTS | CLOUD | AWAY;
/// Its size on disk is its size in whole clusters.
const WHOLE: u8 = 64;

/// What a saved scan says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub root: PathBuf,
    /// Seconds since 1970.
    pub when: u64,
    /// The volume's serial number (0: not known).
    pub volume: u32,
    pub entries: u32,
    pub dirs: u32,
    pub size: u64,
    pub alloc: u64,
    pub files: u32,
    /// Folders that could not be read.
    pub unread: u32,
}

/// Why a file is no saved scan to be read.
#[derive(Debug)]
pub enum Wrong {
    Io(io::Error),
    /// Another kind of file.
    Foreign,
    /// Made by a later version.
    Newer,
    Damaged,
    /// More than is read.
    TooLarge,
}

impl From<io::Error> for Wrong {
    fn from(e: io::Error) -> Wrong {
        // (a file that ends too early is a damaged one)
        if e.kind() == io::ErrorKind::UnexpectedEof { Wrong::Damaged } else { Wrong::Io(e) }
    }
}

struct Out<W: Write> {
    to: W,
    sha: Sha,
    buf: Vec<u8>,
}

impl<W: Write> Out<W> {
    fn number(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.buf.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
    }

    fn pass(&mut self, at_least: usize) -> io::Result<()> {
        if self.buf.len() >= at_least {
            self.sha.add(&self.buf).ok_or_else(|| io::Error::other("no checksum"))?;
            self.to.write_all(&self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }
}

/// Lets a small number stay small whichever way it goes.
fn zigzag(v: i64) -> u64 {
    (v << 1 ^ v >> 63) as u64
}

fn unzigzag(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

/// What a path on Windows cannot have within a name; the file table of a damaged drive, or of one written by another system, may.
fn leads_out(b: u8) -> bool {
    matches!(b, 0 | b'/' | b'\\' | b':')
}

/// Whether these are the bytes that [`to_wtf8`] writes for some name. Others can stand for a `.` or a `\\` that nobody sees in the bytes, or for
/// nothing at all, and such a name would lead out of its folder.
fn is_written_so(name: &[u8], units: &mut Vec<u16>, again: &mut Vec<u8>) -> bool {
    name.is_ascii() || {
        units.clear();
        to_utf16(name, units);
        to_wtf8(units.iter().copied(), again);
        again == name
    }
}

impl Head {
    pub fn of(tree: &Tree, when: u64) -> Head {
        let t = tree.totals().root();
        Head { root: tree.root().to_path_buf(), when, volume: tree.volume.load(Relaxed), entries: tree.len(), dirs: tree.places(), size: t.size, alloc: t.alloc, files: t.files, unread: t.unread }
    }

    fn bytes(&self) -> Vec<u8> {
        use std::os::windows::ffi::OsStrExt;
        let mut b = Vec::new();
        [self.when, self.size, self.alloc].iter().for_each(|v| b.extend(v.to_le_bytes()));
        [self.volume, self.entries, self.dirs, self.files, self.unread].iter().for_each(|v| b.extend(v.to_le_bytes()));
        let mut root = Vec::new();
        to_wtf8(self.root.as_os_str().encode_wide(), &mut root);
        b.extend(root);
        b
    }

    fn parse(b: &[u8]) -> Option<Head> {
        let long = |i: usize| Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?));
        let short = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        let mut units = Vec::new();
        to_utf16(b.get(44..).filter(|r| !r.is_empty() && !r.contains(&0))?, &mut units);
        Some(Head { when: long(0)?, size: long(8)?, alloc: long(16)?, volume: short(24)?, entries: short(28)?, dirs: short(32)?, files: short(36)?, unread: short(40)?, root: OsString::from_wide(&units).into() })
    }

    /// The head alone, without the checksum of the file: for a list.
    pub fn read(file: &Path) -> Result<Head, Wrong> {
        Head::from(&mut File::open(file)?).map(|(h, _)| h)
    }

    /// With the number of bytes up to its end.
    fn from(from: &mut impl Read) -> Result<(Head, usize), Wrong> {
        let mut b = [0; 16];
        from.read_exact(&mut b).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { Wrong::Foreign } else { Wrong::Io(e) })?;
        if b[..8] != MAGIC {
            return Err(Wrong::Foreign);
        }
        let number = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        match number(8) {
            FORMAT => {}
            0 => return Err(Wrong::Damaged),
            _ => return Err(Wrong::Newer),
        }
        let len = number(12) as usize;
        if len > HEAD {
            return Err(Wrong::Damaged);
        }
        let mut head = vec![0; len];
        from.read_exact(&mut head)?;
        Ok((Head::parse(&head).ok_or(Wrong::Damaged)?, 16 + len))
    }
}

/// Writes a finished scan. First beside its place, and only when it is whole and on the disk under its name: a file there before stays
/// as it was until then. `stop` ends it (an error of the kind `Interrupted`); what was begun is taken away.
pub fn write(tree: &Tree, when: u64, file: &Path, stop: &AtomicBool) -> io::Result<Head> {
    // (a name of its own: two windows may save the same folder)
    let mut name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let new = file.with_file_name(name);
    let done = write_to(tree, when, &new, stop).and_then(|h| std::fs::rename(&new, file).map(|_| h));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

fn write_to(tree: &Tree, when: u64, file: &Path, stop: &AtomicBool) -> io::Result<Head> {
    let f = File::create(file)?;
    let mut out = Out { to: BufWriter::with_capacity(1 << 18, f), sha: Sha::new().ok_or_else(|| io::Error::other("no checksum"))?, buf: Vec::with_capacity(1 << 17) };
    // (what was deleted since the scan is not in it any more, so it is counted here; a folder's place is behind its parent's)
    let mut order = vec![0u32];
    let (mut entries, mut at) = (1u64, 0);
    while let Some(&place) = order.get(at) {
        at += 1;
        for id in tree.listed(place).unwrap_or(0..0).filter(|&id| !tree.is_gone(id)) {
            entries += 1;
            order.extend(tree.place(id));
        }
    }
    let head = Head { entries: entries as u32, dirs: order.len() as u32, ..Head::of(tree, when) };
    let b = head.bytes();
    out.buf.extend(MAGIC);
    out.buf.extend(FORMAT.to_le_bytes());
    out.buf.extend((b.len() as u32).to_le_bytes());
    out.buf.extend(b);
    let (mut list, mut name, mut last) = (Vec::new(), Vec::new(), Vec::new());
    // The folders inside are written in the order of their names, so the order of the folders has to follow from it.
    let (mut order, mut at) = (vec![0u32], 0);
    while let Some(&place) = order.get(at) {
        at += 1;
        if stop.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let state = tree.state_of_place(place).unwrap_or(State::Failed);
        list.clear();
        list.extend(tree.listed(place).unwrap_or(0..0).filter(|&id| !tree.is_gone(id)));
        list.sort_unstable_by(|&a, &b| tree.name_bytes(a).cmp(tree.name_bytes(b)));
        out.buf.push(state as u8);
        out.number(list.len() as u64);
        last.clear();
        let mut date = 0i64;
        for &id in &list {
            let e = tree.entry(id);
            name.clear();
            name.extend(tree.name_bytes(id).iter().map(|&b| if leads_out(b) { b'?' } else { b }));
            let same = name.iter().zip(&last).take_while(|(a, b)| a == b).count();
            let folder = e.flags & (DIR | POINTS) == DIR;
            let sized = !folder && e.flags & (LINK | POINTS) == 0;
            let whole = sized && Some(e.alloc) == e.size.checked_next_multiple_of(CLUSTER);
            out.buf.push(e.flags & KEPT | if whole { WHOLE } else { 0 });
            out.number(same as u64);
            out.number((name.len() - same) as u64);
            out.buf.extend_from_slice(&name[same..]);
            out.number(zigzag(e.mtime as i64 - date));
            date = e.mtime as i64;
            if sized {
                out.number(e.size);
                if !whole {
                    out.number(e.alloc);
                }
            }
            std::mem::swap(&mut last, &mut name);
            order.extend(tree.place(id));
            out.pass(1 << 16)?;
        }
    }
    out.pass(0)?;
    let Out { mut to, sha, .. } = out;
    to.write_all(&sha.end().ok_or_else(|| io::Error::other("no checksum"))?)?;
    let f = to.into_inner().map_err(|e| e.into_error())?;
    f.sync_all()?;
    Ok(head)
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn number(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let b = self.byte()?;
            // (the tenth byte has room for one bit)
            if shift == 63 && b > 1 {
                return None;
            }
            v |= ((b & 0x7F) as u64) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(a)
    }
}

/// Reads a saved scan. The tree has no numbers of the files on the disk ([`Tree::file_id`] is `None`), so nothing in it can be taken
/// for a file of today.
pub fn read(file: &Path) -> Result<(Tree, Head), Wrong> {
    let mut f = File::open(file)?;
    let len = f.metadata()?.len();
    // (first what it is: a film that somebody names so is not read to its end)
    let (head, start) = Head::from(&mut f)?;
    if len > LONGEST || head.entries > MOST {
        return Err(Wrong::TooLarge);
    }
    if len < (start + 32) as u64 {
        return Err(Wrong::Damaged);
    }
    let left = len - start as u64 - 32;
    if head.dirs == 0 || head.dirs > head.entries || (head.entries as u64 - 1) * LEAST as u64 > left {
        return Err(Wrong::Damaged);
    }
    let mut b = Vec::with_capacity(len as usize);
    // (no more than it said it has: it may be growing)
    io::Seek::rewind(&mut f)?;
    f.take(len).read_to_end(&mut b)?;
    let Some((body, sum)) = b.split_last_chunk::<32>().filter(|(b, _)| b.len() >= start) else { return Err(Wrong::Damaged) };
    let hash = || {
        let mut s = Sha::new()?;
        body.chunks(1 << 20).try_for_each(|c| s.add(c))?;
        s.end()
    };
    if hash().as_ref() != Some(sum) {
        return Err(Wrong::Damaged);
    }
    let tree = build(&head, &body[start..], len.saturating_mul(NAMES)).ok_or(Wrong::Damaged)?;
    Ok((tree, head))
}

fn build(head: &Head, body: &[u8], most_names: u64) -> Option<Tree> {
    let tree = Tree::new(&head.root);
    tree.volume.store(head.volume, Relaxed);
    let (mut from, mut w, mut entries, mut name) = (In(body), Worker::default(), Vec::new(), Vec::new());
    let (mut place, mut names, mut units, mut again) = (0, 0u64, Vec::new(), Vec::new());
    while place < tree.places() {
        let state = State::from_u8(from.byte()?).filter(|&s| s != State::Waiting)?;
        let count = from.number()?;
        if count > (head.entries - tree.len()) as u64 {
            return None;
        }
        entries.clear();
        name.clear();
        let (mut date, mut first) = (0i64, true);
        for _ in 0..count {
            let f = from.byte()?;
            let same = usize::try_from(from.number()?).ok().filter(|&n| n <= name.len())?;
            let long = usize::try_from(from.number()?).ok().filter(|&n| n <= NAME)?;
            let more = from.take(long)?;
            // in order, and none twice
            if !first && name.get(same).is_some_and(|b| more.first() <= Some(b)) || more.is_empty() {
                return None;
            }
            first = false;
            name.truncate(same);
            name.extend_from_slice(more);
            names += name.len() as u64;
            if name.len() > NAME || names > most_names || name == b"." || name == b".." || more.iter().any(|&b| leads_out(b)) || f & !(KEPT | WHOLE) != 0 || !is_written_so(&name, &mut units, &mut again) {
                return None;
            }
            date = date.checked_add(unzigzag(from.number()?))?;
            let flags = f & KEPT;
            let folder = flags & (DIR | POINTS) == DIR;
            let (mut size, mut alloc) = (0, 0);
            if !folder && flags & (LINK | POINTS) == 0 {
                size = from.number()?;
                alloc = if f & WHOLE != 0 { size.checked_next_multiple_of(CLUSTER)? } else { from.number()? };
            }
            entries.push(Entry { size, alloc, mtime: u32::try_from(date).ok()?, name: tree.names.push(&mut w.names, &name)?, len: name.len() as u16, flags, kind: Kind::of(&name) as u8, ..Default::default() });
        }
        tree.add_listing(&mut w, place, &entries, state)?;
        if tree.places() > head.dirs {
            return None;
        }
        place += 1;
    }
    (from.0.is_empty() && tree.len() == head.entries && tree.places() == head.dirs).then_some(tree)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Scan};
    use std::fs;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustytree-saved-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A small folder, its scan, and the scan in a file.
    fn sample(name: &str) -> (PathBuf, std::sync::Arc<Tree>, PathBuf) {
        let d = folder(name);
        for (p, n) in [("in/a/deep/x.bin", 5000), ("in/a/sky_0001.jpg", 10), ("in/a/sky_0002.jpg", 4096), ("in/b/zażółć 🦀.txt", 7), ("in/empty.txt", 0), ("in/Upper", 1)] {
            let p = d.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![1; n]).unwrap();
        }
        fs::create_dir_all(d.join("in/nothing")).unwrap();
        fs::hard_link(d.join("in/a/deep/x.bin"), d.join("in/b/again.bin")).unwrap();
        let tree = Scan::start(d.join("in"), Options::default()).wait().unwrap().0;
        let f = d.join("s.rustytree");
        write(&tree, 1_700_000_000, &f, &AtomicBool::new(false)).unwrap();
        (d, tree, f)
    }

    fn all(t: &Tree) -> Vec<(PathBuf, crate::Total, bool, bool, Kind)> {
        let totals = t.totals();
        let mut v: Vec<_> = (0..t.len()).filter(|&i| !t.is_gone(i)).map(|i| (t.path(i), t.total(i, &totals), t.is_dir(i), t.is_extra_name(i), t.kind(i))).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    #[test]
    fn a_saved_scan_comes_back_as_it_was() {
        let (d, tree, f) = sample("back");
        let (back, head) = read(&f).unwrap();
        assert_eq!(all(&back), all(&tree));
        assert_eq!((head.when, &head.root, head.files, head.size), (1_700_000_000, &d.join("in"), 6, tree.totals().root().size));
        assert_eq!(Head::read(&f).unwrap(), head);
        assert!((0..back.len()).all(|i| back.file_id(i).is_none()));
        // what was deleted since is not in it; over a file that is there
        tree.forget(tree.find(&d.join("in/a")).unwrap());
        write(&tree, 1_700_000_001, &f, &AtomicBool::new(false)).unwrap();
        let (back, head) = read(&f).unwrap();
        assert!(back.find(&d.join("in/a")).is_none() && back.find(&d.join("in/b")).is_some() && head.when == 1_700_000_001);
        assert_eq!((head.entries, back.totals().root()), (back.len(), tree.totals().root()));
        // stopped: the file there stays, and no half one beside it
        assert_eq!(write(&tree, 5, &f, &AtomicBool::new(true)).unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(Head::read(&f).unwrap().when, 1_700_000_001);
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        fs::remove_dir_all(&d).unwrap();
    }

    fn sealed(mut b: Vec<u8>) -> Vec<u8> {
        let mut s = Sha::new().unwrap();
        s.add(&b).unwrap();
        b.extend(s.end().unwrap());
        b
    }

    #[test]
    fn a_damaged_file_is_said_to_be_one() {
        let (d, _, f) = sample("damaged");
        let good = fs::read(&f).unwrap();
        let try_it = |b: &[u8]| { fs::write(&f, b).unwrap(); read(&f).map(|_| ()) };
        for cut in 0..good.len() {
            assert!(try_it(&good[..cut]).is_err(), "cut at {cut}");
        }
        for i in 0..good.len() {
            let mut b = good.clone();
            b[i] ^= 0x55;
            assert!(try_it(&b).is_err(), "changed at {i}");
        }
        assert!(matches!(try_it(b""), Err(Wrong::Foreign)));
        assert!(matches!(try_it(&[b'x'; 5000]), Err(Wrong::Foreign)));
        let mut newer = good.clone();
        newer[8] = 2;
        assert!(matches!(try_it(&newer), Err(Wrong::Newer)));
        assert!(try_it(&good).is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_name_in_a_disguise_is_none() {
        let good = |b: &[u8]| is_written_so(b, &mut Vec::new(), &mut Vec::new());
        let mut lone = Vec::new();
        to_wtf8([0x61, 0xD800, 0x62].into_iter(), &mut lone);
        assert!(["a.txt", "Zażółć", "日本", "🎬 film"].iter().all(|n| good(n.as_bytes())) && good(&lone));
        // `..`, a backslash and a zero written with more bytes than they need, a letter cut off, and halves of a pair apart
        for b in [&b"\xC0\xAE\xC0\xAE"[..], b"a\xC1\x9Cb", b"\xE0\x81\x9C", b"\xF0\x80\x81\x9C", b"\xC0\x80", b"\x80", b"\xAE", b"\xFF", b"a\xC5", b"\xED\xA0\xBC\xED\xBE\xAC"] {
            assert!(!good(b), "{b:?}");
        }
    }

    /// The checksum is right and the content is not: what somebody could make who wants to do harm. It may be read as some other scan,
    /// but never fall, and never take memory that the file does not stand for.
    #[test]
    fn a_file_made_to_do_harm_does_none() {
        let (d, _, f) = sample("harm");
        let good = fs::read(&f).unwrap();
        let body = &good[..good.len() - 32];
        let try_it = |b: Vec<u8>| { fs::write(&f, sealed(b)).unwrap(); read(&f) };
        for i in 0..body.len() {
            for v in [0, 1, 0x7F, 0x80, 0xFF, body[i] ^ 1, body[i].wrapping_add(1)] {
                let mut b = body.to_vec();
                b[i] = v;
                if let Ok((t, _)) = try_it(b) {
                    assert!(t.len() < 100);
                    // (every path stays below the folder it says it is of)
                    if let Some(n) = (1..t.len()).find(|&n| !t.path(n).starts_with(t.root()) || t.path(n) == t.root()) {
                        panic!("byte {i} as {v}: {:?} of {:?}", t.path(n), t.root());
                    }
                    t.totals();
                }
            }
        }
        let head = |entries, dirs| Head { root: "X:\\a".into(), when: 1, volume: 0, entries, dirs, size: 0, alloc: 0, files: 0, unread: 0 };
        let make = |h: Head, rest: &[u8]| {
            let h = h.bytes();
            [&MAGIC[..], &FORMAT.to_le_bytes(), &(h.len() as u32).to_le_bytes(), &h, rest].concat()
        };
        // one file "ab", then what is wrong with it
        let one = |name: &[u8]| [&[2, 1, WHOLE, 0, name.len() as u8], name, &[0, 9]].concat();
        assert!(try_it(make(head(2, 1), &one(b"ab"))).is_ok());
        for name in [&b".."[..], b".", b"", b"a\\b", b"a/b", b"C:", b"a\0"] {
            assert!(matches!(try_it(make(head(2, 1), &one(name))), Err(Wrong::Damaged)), "{name:?}");
        }
        assert!(matches!(try_it(make(head(u32::MAX, 1), &one(b"ab"))), Err(Wrong::TooLarge)));
        assert!(matches!(try_it(make(head(MOST, 1), &one(b"ab"))), Err(Wrong::Damaged)));
        for (e, n) in [(0, 0), (1, 1), (2, 0), (2, 2), (3, 1)] {
            assert!(matches!(try_it(make(head(e, n), &one(b"ab"))), Err(Wrong::Damaged)), "{e} {n}");
        }
        // a count of entries, a length and a size beyond everything
        let huge = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 1];
        for rest in [[&[2][..], &huge].concat(), [&[2, 1, 0][..], &huge].concat(), [&[2, 1, 0, 0][..], &huge].concat(), [&[2, 1, WHOLE, 0, 1, b'a', 0], &huge[..]].concat()] {
            assert!(matches!(try_it(make(head(2, 1), &[&rest[..], &[0; 20]].concat())), Err(Wrong::Damaged)));
        }
        // long names out of next to nothing
        let mut long = vec![2];
        long.extend([0x90, 0x4E]); // 10,000 entries
        long.extend([WHOLE, 0, 0xBC, 5]);
        long.extend([b'a'; 700]);
        long.extend([0, 0]);
        for i in 1..10_000u32 {
            long.extend([WHOLE, 0xBC, 5, 2, (i >> 7) as u8 + 0x21, (i & 0x7F) as u8, 0, 0]);
        }
        assert!(matches!(try_it(make(head(10_001, 1), &long)), Err(Wrong::Damaged)));
        fs::remove_dir_all(&d).unwrap();
    }
}
