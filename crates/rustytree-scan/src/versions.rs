//! Finds things that were saved again under a higher version number (`film_v1.mp4`, `film_v2.mp4`; folders `v01`, `v02`), and says
//! where the names, sizes or dates do not fit together. Only names, sizes and dates are looked at; no file is opened and nothing is
//! renamed.
//!
//! The rule: a version is `v`, `ver`, `version` or `rev` as a word of its own, then a number of up to four digits (`v2.1` too). What
//! differs only in that number and lies in the same folder is one [`Group`]. Capitals, zeros in front, spaces and underscores make no
//! difference. Numbered files that belong together ([`crate::frames`]) are one thing with one version.
//!
//! Programs and their code are left out: they are kept side by side because something needs them all.
//!
//! A group with a [`Warning`] that [`blocks`](Warning::blocks) is never marked by [`Group::to_mark`]: a person has to look at it.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use rayon::prelude::*;

use crate::frames;
use crate::kind::Kind;
use crate::tree::{NodeId, State, Totals, Tree};

/// What is searched: a scan's tree, or a list of names.
pub trait Source: Sync {
    type Id: Copy + PartialEq + Send + Sync;
    /// What lies directly in a folder, without links and without what was deleted since.
    fn children(&self, folder: Self::Id) -> Vec<Self::Id>;
    fn is_dir(&self, id: Self::Id) -> bool;
    fn name(&self, id: Self::Id) -> Cow<'_, str>;
    /// A file's size.
    fn size(&self, id: Self::Id) -> u64;
    /// A file's last change, seconds since 1970; 0 when it is not known.
    fn mtime(&self, id: Self::Id) -> u32;
    /// The folder was read whole (what lies in its subfolders is asked for them).
    fn is_read(&self, folder: Self::Id) -> bool;
}

/// A scan, whole: what a filter hides is looked at too, or an older version could pass for the newest.
struct Whole<'a> {
    tree: &'a Tree,
    totals: Totals,
}

impl Source for Whole<'_> {
    type Id = NodeId;
    fn children(&self, folder: NodeId) -> Vec<NodeId> {
        self.tree.children(folder).filter(|&c| !self.tree.is_gone(c) && !self.tree.is_link(c)).collect()
    }
    fn is_dir(&self, id: NodeId) -> bool {
        self.tree.is_dir(id)
    }
    fn name(&self, id: NodeId) -> Cow<'_, str> {
        self.tree.name(id)
    }
    fn size(&self, id: NodeId) -> u64 {
        self.tree.total(id, &self.totals).size
    }
    fn mtime(&self, id: NodeId) -> u32 {
        self.tree.total(id, &self.totals).mtime
    }
    fn is_read(&self, folder: NodeId) -> bool {
        self.tree.state(folder) == Some(State::Listed)
    }
}

/// Every group in a scan that has ended.
pub fn in_tree(tree: &Tree) -> Vec<Group<NodeId>> {
    find(&Whole { tree, totals: tree.totals() }, 0, tree.root().parent().is_none())
}

/// A file in a version's folder, or numbered files that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece<I> {
    pub ids: Vec<I>,
    pub name: String,
    /// The folder it is in, seen from the version's: empty for the version's own.
    pub place: String,
    pub size: u64,
}

/// What a version's folder holds: its largest pieces, and how many files there are beside them and their size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contents<I> {
    pub largest: Vec<Piece<I>>,
    pub more: u64,
    pub more_size: u64,
    /// What shows best what is in it: of its films, pictures and numbered pictures the largest; of numbered ones the first.
    pub picture: Option<I>,
}

/// The `n` largest things in a folder of a scan, all levels down.
pub fn contents(tree: &Tree, folder: NodeId, n: usize) -> Contents<NodeId> {
    contents_of(&Whole { tree, totals: Totals::default() }, folder, n)
}

fn contents_of<S: Source>(s: &S, folder: S::Id, n: usize) -> Contents<S::Id> {
    let mut out = Contents { largest: Vec::new(), more: 0, more_size: 0, picture: None };
    let mut best = 0;
    let mut open = vec![(folder, String::new())];
    while let Some((f, place)) = open.pop() {
        let (dirs, files): (Vec<_>, Vec<_>) = s.children(f).into_iter().partition(|&c| s.is_dir(c));
        open.extend(dirs.into_iter().map(|d| (d, if place.is_empty() { s.name(d).into_owned() } else { format!("{place}\\{}", s.name(d)) })));
        let named: Vec<(S::Id, Cow<str>)> = files.iter().map(|&c| (c, s.name(c))).collect();
        let mut taken = vec![false; named.len()];
        let numbered: Vec<usize> = (0..named.len()).filter(|&i| frames::may_be_frame(&named[i].1)).collect();
        for set in frames::sets(numbered.iter().map(|&i| named[i].1.as_ref())) {
            let of: Vec<usize> = set.frames.iter().map(|f| numbered[f.index]).collect();
            of.iter().for_each(|&i| taken[i] = true);
            let ids: Vec<S::Id> = of.iter().map(|&i| named[i].0).collect();
            let size = ids.iter().fold(0, |a, &i| s.size(i).saturating_add(a));
            out.largest.push(Piece { ids, name: set.label(), place: place.clone(), size });
        }
        for ((id, name), _) in named.iter().zip(&taken).filter(|x| !x.1) {
            out.largest.push(Piece { ids: vec![*id], name: name.to_string(), place: place.clone(), size: s.size(*id) });
        }
        for p in &out.largest {
            if p.size > best && p.place == place && crate::kind::is_seen(s.name(p.ids[0]).as_bytes()) {
                (best, out.picture) = (p.size, Some(p.ids[0]));
            }
        }
        // (a folder can hold very many files: only what can still be among the largest is kept)
        out.largest.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        for p in out.largest.drain(n.min(out.largest.len())..) {
            out.more += p.ids.len() as u64;
            out.more_size = out.more_size.saturating_add(p.size);
        }
    }
    out
}

/// A version's number: `v2.1` is `[2, 1]`.
pub type Number = Vec<u32>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version<I> {
    pub number: Number,
    /// As it stands in the name: `v03`.
    pub label: String,
    /// The name; numbered files that belong together have their range in it: `storm_v02_[0001–0240].jpg`.
    pub name: String,
    pub is_dir: bool,
    /// The folder, the file, or all the numbered files.
    pub ids: Vec<I>,
    pub files: u64,
    pub size: u64,
    /// The newest change of a file in it.
    pub mtime: u32,
}

/// What does not fit in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// `count` of the `files` in the folder of version `of` say `says` in their names.
    OtherNumber { of: String, says: String, count: u64, files: u64 },
    /// The files in this version's folder have none of the names the other versions have.
    OtherNames { of: String },
    /// Beside its own files the folder of version `of` has files of these other versions.
    Holds { of: String, others: Vec<String> },
    /// Files in the folder of version `of` have numbers of their own, and nothing says that they are another version of this
    /// (`notes_V01.txt` in `film_V30`).
    OwnNumbers { of: String, others: Vec<String> },
    /// Two spellings of one number.
    Twice { a: String, b: String },
    /// The newest version is empty, has gaps in its numbered files, or is much smaller than the one before.
    /// `of`: the numbers are about these files only, `.png` or `beauty_#.exr`; empty: about all of them.
    Unfinished { newest: String, of: String, files: u64, size: u64, missing: u64, before: String, before_files: u64, before_size: u64 },
    /// The older one was changed after the newer one.
    OlderIsNewer { older: String, newer: String },
    /// All were saved in one go: copied, unpacked or made together, so nothing says that one replaced the other.
    SameTime,
    /// A folder in this version could not be read.
    Unread { of: String },
    /// It lies in a folder that this service keeps the same as its cloud: what goes here goes there too. (Whoever knows such folders says it,
    /// nothing here finds it.)
    Synced { with: String },
    /// Numbers that are not there.
    Missing { numbers: Vec<u32> },
}

impl Warning {
    /// Whether a person has to look before anything of the group is marked. A number that is missing says nothing about the others, and
    /// neither does a file with a number of its own.
    pub fn blocks(&self) -> bool {
        !matches!(self, Warning::Missing { .. } | Warning::OwnNumbers { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<I> {
    /// The newest name with `#` for the number: `film_v#.mp4`.
    pub title: String,
    pub folder: I,
    /// The newest first.
    pub versions: Vec<Version<I>>,
    pub warnings: Vec<Warning>,
}

impl<I> Group<I> {
    pub fn is_doubtful(&self) -> bool {
        self.warnings.iter().any(Warning::blocks)
    }

    /// All but the `keep` newest numbers, whatever the warnings say. At least one always stays.
    pub fn older(&self, keep: usize) -> &[Version<I>] {
        let mut numbers = 0;
        let mut last: Option<&Number> = None;
        let at = self.versions.iter().position(|v| {
            if last != Some(&v.number) {
                numbers += 1;
                last = Some(&v.number);
            }
            numbers > keep.max(1)
        });
        &self.versions[at.unwrap_or(self.versions.len())..]
    }

    /// What a click on "keep the newest" marks: nothing where something does not fit.
    pub fn to_mark(&self, keep: usize) -> &[Version<I>] {
        if self.is_doubtful() { &[] } else { self.older(keep) }
    }
}

/// Folders in which programs keep versions side by side because they need them all.
const OF_PROGRAMS: &[&str] = &["node_modules", "site-packages", "__pycache__", "appdata", "$recycle.bin", "system volume information"];
/// The same, directly on a drive.
const ON_A_DRIVE: &[&str] = &["windows", "program files", "program files (x86)", "programdata"];
/// Files Windows and macOS put into folders by themselves: their dates and names say nothing.
const BY_THEMSELVES: &[&str] = &["thumbs.db", "desktop.ini", ".ds_store"];

/// Changes closer together than this are one save.
const SAME_TIME: u32 = 60;

/// A version in a name: where it stands, and its number.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    start: usize,
    /// Where the number starts.
    digits: usize,
    end: usize,
    number: Number,
}

/// The last version in `name`.
fn token(name: &str) -> Option<Token> {
    tokens(name).pop()
}

/// Every version in `name`: a pass of a picture can have one of its own (`shot_V07_clouds_V03_0001.exr`).
fn tokens(name: &str) -> Vec<Token> {
    let b = name.as_bytes();
    let mut found = Vec::new();
    let mut before: Option<char> = None;
    for (i, c) in name.char_indices() {
        let starts = before.is_none_or(|p| !p.is_alphanumeric());
        before = Some(c);
        if !starts {
            continue;
        }
        let word = b[i..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if !["v", "ver", "version", "rev"].iter().any(|w| b[i..i + word].eq_ignore_ascii_case(w.as_bytes())) {
            continue;
        }
        let digits = i + word + b.get(i + word).is_some_and(|c| b"_- .".contains(c)) as usize;
        let count = |at: usize| b[at.min(b.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
        // (a letter or a further digit right behind it: `v2a`, `v1080p`, `v20261228` are something else)
        let ends = |at: usize| name[at..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        let n = count(digits);
        if !(1..=4).contains(&n) || !ends(digits + n) {
            continue;
        }
        let (mut end, mut number) = (digits + n, vec![name[digits..digits + n].parse().unwrap_or(0)]);
        while b.get(end) == Some(&b'.') {
            let n = count(end + 1);
            if !(1..=2).contains(&n) || !ends(end + 1 + n) {
                break;
            }
            number.push(name[end + 1..end + 1 + n].parse().unwrap_or(0));
            end += 1 + n;
        }
        found.push(Token { start: i, digits, end, number });
    }
    found
}

/// A name for comparing: small letters, and one space for any run of spaces, underscores and hyphens.
fn plain(s: &str, out: &mut String) {
    for c in s.chars().flat_map(char::to_lowercase) {
        if !matches!(c, ' ' | '_' | '-') {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
}

/// What two versions of one thing have in common.
fn key(name: &str, t: &Token) -> String {
    let mut k = String::with_capacity(name.len() + 2);
    plain(&name[..t.start], &mut k);
    k.push('\u{1}');
    plain(&name[t.end..], &mut k);
    k
}

/// A name with every number left out: `Clip_03_v2.mp4` and `clip 4 v1.mp4` are alike.
fn without_numbers(name: &str) -> String {
    let mut k = String::new();
    plain(name, &mut k);
    let mut out = String::with_capacity(k.len());
    for c in k.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// What a file is called in every version: its name without numbers and versions.
fn part(name: &str) -> String {
    let (mut rest, mut at) = (String::with_capacity(name.len()), 0);
    for t in tokens(name) {
        rest.push_str(&name[at..t.start.max(at)]);
        at = t.end.max(at);
    }
    rest.push_str(&name[at..]);
    without_numbers(&rest)
}

/// What a file or a version's folder is about: its name without numbers, versions and ending. `film_V21.mov` and `Film_V22_0001.exr` are
/// about the same thing, `notes_V01.txt` is about another one.
fn thing(name: &str, is_dir: bool) -> String {
    let k = part(name);
    let stem = if is_dir { k.as_str() } else { k.rsplit_once('.').map_or(k.as_str(), |x| x.0) };
    stem.trim_matches([' ', '.', '#']).to_string()
}

/// The files of one kind in a version's folder, for a picture one pass of it.
#[derive(Clone, Copy, Default)]
struct Part {
    files: u64,
    size: u64,
    missing: u64,
}

/// What to call the part `k` of a version ([`part`]): by its ending alone where no other part among `all` has it.
fn part_name<'a>(k: &str, all: impl Iterator<Item = &'a String>) -> String {
    let ending = |s: &str| s.rfind('.').filter(|&i| i + 1 < s.len()).map(|i| s[i..].to_string());
    match ending(k) {
        Some(e) if all.filter(|o| *o != k).all(|o| ending(o).as_ref() != Some(&e)) => e,
        _ => k.trim_start_matches(['_', '-', '.', ' ']).replace("__", "_").replace("_.", "."),
    }
}

/// The parts of a version's folder. Files of other versions that lie in it are left out.
fn parts(files: &[Inner], number: &Number) -> BTreeMap<String, Part> {
    let mut out: BTreeMap<String, Part> = BTreeMap::new();
    let own: Vec<&Inner> = files.iter().filter(|f| !is_by_itself(&f.name) && !is_of_another(&f.name, number)).collect();
    for f in &own {
        let p = out.entry(part(&f.name)).or_default();
        (p.files, p.size) = (p.files + 1, p.size.saturating_add(f.size));
    }
    let mut by_folder: HashMap<usize, Vec<&str>> = HashMap::new();
    own.iter().filter(|f| frames::may_be_frame(&f.name)).for_each(|f| by_folder.entry(f.folder).or_default().push(&f.name));
    for names in by_folder.values() {
        for s in frames::sets(names.iter().copied()) {
            if let Some(p) = s.frames.first().and_then(|f| out.get_mut(&part(names[f.index]))) {
                p.missing = p.missing.saturating_add(s.missing());
            }
        }
    }
    out
}

/// The name has versions in it, and none of them is this one.
fn is_of_another(name: &str, number: &Number) -> bool {
    let all = tokens(name);
    !all.is_empty() && !all.iter().any(|t| agree(&t.number, number))
}

/// One file inside a version's folder.
struct Inner {
    name: String,
    /// Which of the folders it lies in.
    folder: usize,
    size: u64,
    mtime: u32,
}

/// All files below `folder`, and whether every folder was read.
fn inside<S: Source>(s: &S, folder: S::Id) -> (Vec<Inner>, bool) {
    let (mut open, mut files, mut read, mut at) = (vec![folder], Vec::new(), true, 0);
    while let Some(f) = open.pop() {
        read &= s.is_read(f);
        for c in s.children(f) {
            if s.is_dir(c) {
                open.push(c);
            } else {
                files.push(Inner { name: s.name(c).into_owned(), folder: at, size: s.size(c), mtime: s.mtime(c) });
            }
        }
        at += 1;
    }
    (files, read)
}

fn is_by_itself(name: &str) -> bool {
    BY_THEMSELVES.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// A program, or something it is made of. (`.obj` is both a piece of a program and a 3D model; as a model it has versions.)
fn is_of_a_program(name: &str) -> bool {
    let is_model = name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("obj"));
    !is_model && matches!(Kind::of(name.as_bytes()), Kind::Code | Kind::Program)
}

/// One number is the other, or goes on where the other ends. (`film_v02.10.png` may be frame 10 of version 2.)
fn agree(a: &Number, b: &Number) -> bool {
    a.iter().zip(b).all(|(a, b)| a == b)
}

/// Every group below `root`. `is_drive`: `root` is a whole drive, so Windows' and the programs' own folders are left out.
pub fn find<S: Source>(s: &S, root: S::Id, is_drive: bool) -> Vec<Group<S::Id>> {
    // what is in one folder, and the folders to look into next
    let one = |&(folder, is_root): &(S::Id, bool)| {
        let (mut out, mut open) = (Vec::new(), Vec::new());
        let (dirs, files): (Vec<_>, Vec<_>) = s.children(folder).into_iter().partition(|&c| s.is_dir(c));
        let mut by_key: BTreeMap<(bool, String), Vec<(Token, Version<S::Id>, u64)>> = BTreeMap::new();

        // Only the files with a version in their names are asked about frames: the version is the same in all of them.
        let named: Vec<(S::Id, Cow<str>)> = files.iter().map(|&f| (f, s.name(f))).filter(|(_, n)| token(n).is_some() && !is_of_a_program(n)).collect();
        let mut in_a_set = vec![false; named.len()];
        for set in frames::sets(named.iter().map(|(_, n)| n.as_ref())) {
            let Some(t) = token(&set.head) else { continue };
            set.frames.iter().for_each(|f| in_a_set[f.index] = true);
            let ids: Vec<S::Id> = set.frames.iter().map(|f| named[f.index].0).collect();
            let (first, last) = set.range();
            let version = Version {
                number: t.number.clone(),
                label: set.head[t.start..t.end].to_string(),
                name: format!("{}[{}–{}].{}", set.head, set.number_text(first), set.number_text(last), set.ext),
                is_dir: false,
                files: ids.len() as u64,
                size: ids.iter().fold(0, |a, &i| s.size(i).saturating_add(a)),
                mtime: ids.iter().map(|&i| s.mtime(i)).max().unwrap_or(0),
                ids,
            };
            let missing = set.missing();
            by_key.entry((false, key(&set.head, &t) + "\u{2}" + &set.ext)).or_default().push((t, version, missing));
        }
        for ((id, name), _) in named.iter().zip(&in_a_set).filter(|(_, taken)| !**taken) {
            let Some(t) = token(name) else { continue };
            let version = Version {
                number: t.number.clone(),
                label: name[t.start..t.end].to_string(),
                name: name.to_string(),
                is_dir: false,
                ids: vec![*id],
                files: 1,
                size: s.size(*id),
                mtime: s.mtime(*id),
            };
            by_key.entry((false, key(name, &t))).or_default().push((t, version, 0));
        }
        for &d in &dirs {
            let name = s.name(d);
            let of_programs = |list: &[&str]| list.iter().any(|n| name.eq_ignore_ascii_case(n));
            // (a name that starts with a dot: `.git`, `.cache`, what a program keeps for itself)
            if name.starts_with('.') || of_programs(OF_PROGRAMS) || (is_drive && is_root && of_programs(ON_A_DRIVE)) {
                continue;
            }
            let Some(t) = token(&name) else {
                open.push((d, false));
                continue;
            };
            let version = Version { number: t.number.clone(), label: name[t.start..t.end].to_string(), name: name.to_string(), is_dir: true, ids: vec![d], files: 0, size: 0, mtime: 0 };
            by_key.entry((true, key(&name, &t))).or_default().push((t, version, 0));
        }

        for ((is_dir, _), mut found) in by_key {
            if found.len() < 2 {
                // (a folder with a version of its own and no other beside it is a folder like any)
                if is_dir {
                    open.extend(found.iter().flat_map(|f| &f.1.ids).map(|&d| (d, false)));
                }
                continue;
            }
            let mut contents: Vec<(Vec<Inner>, bool)> = Vec::new();
            found.sort_by(|a, b| b.1.number.cmp(&a.1.number).then_with(|| a.1.name.cmp(&b.1.name)));
            if is_dir {
                for (_, v, missing) in &mut found {
                    let (files, read) = inside(s, v.ids[0]);
                    v.files = files.len() as u64;
                    v.size = files.iter().fold(0, |a, f| f.size.saturating_add(a));
                    v.mtime = files.iter().filter(|f| !is_by_itself(&f.name)).map(|f| f.mtime).max().unwrap_or(0);
                    // (gaps are looked for in each part of it)
                    *missing = 0;
                    contents.push((files, read));
                }
                let of_a_program = |files: &[Inner]| files.iter().filter(|f| is_of_a_program(&f.name)).count() * 2 > files.len();
                if contents.iter().any(|(files, _)| of_a_program(files)) {
                    continue;
                }
            }
            let missing = found[0].2;
            let (t, newest) = (&found[0].0, &found[0].1);
            // (a set's name has the same start as the head its token was found in)
            let title = format!("{}#{}", &newest.name[..t.digits], &newest.name[t.end..]);
            let versions: Vec<_> = found.into_iter().map(|f| f.1).collect();
            let warnings = check(&versions, &contents, missing);
            out.push(Group { title, folder, versions, warnings });
        }
        (out, open)
    };
    // All folders of one depth at once. Then they are put in the order of a look into one after the other, the last one first.
    let mut all: Vec<(Vec<Group<S::Id>>, std::ops::Range<usize>)> = Vec::new();
    let mut level = vec![(root, true)];
    while !level.is_empty() {
        let met: Vec<_> = level.par_iter().map(one).collect();
        level.clear();
        let below = all.len() + met.len();
        for (groups, open) in met {
            let from = below + level.len();
            level.extend(open);
            all.push((groups, from..below + level.len()));
        }
    }
    let (mut out, mut next) = (Vec::new(), vec![0]);
    while let Some(i) = next.pop() {
        out.append(&mut all[i].0);
        next.extend(all[i].1.clone());
    }
    out
}

/// What does not fit. `versions` are the newest first; `contents` belong to them when they are folders; `missing`: the gaps in the newest.
fn check<I>(versions: &[Version<I>], contents: &[(Vec<Inner>, bool)], missing: u64) -> Vec<Warning> {
    let mut out = Vec::new();
    // (the versions that lie in the folder of another one)
    let mut held: Vec<Number> = Vec::new();
    // (what the files with the number of their own version are about, in all the folders)
    let things: HashSet<String> = versions.iter().zip(contents).flat_map(|(v, (files, _))| {
        files.iter().filter(|f| tokens(&f.name).iter().any(|t| agree(&t.number, &v.number))).map(|f| thing(&f.name, false))
    }).collect();
    for (v, (files, read)) in versions.iter().zip(contents) {
        if !read {
            out.push(Warning::Unread { of: v.label.clone() });
        }
        let has_own = files.iter().any(|f| tokens(&f.name).iter().any(|t| agree(&t.number, &v.number)));
        // the numbers of the files that have another version in their names and not this one, and those of files that are about something else
        // than the versions are (with no file of its own nobody can say what the others are doing here)
        let (mut wrong, mut own): (BTreeMap<Number, (String, u64)>, BTreeMap<Number, String>) = Default::default();
        let folder = thing(&v.name, true);
        for f in files.iter().filter(|f| is_of_another(&f.name, &v.number)) {
            let Some(t) = token(&f.name) else { continue };
            let (says, about) = (f.name[t.start..t.end].to_string(), thing(&f.name, false));
            if has_own && about != folder && !things.contains(&about) {
                own.entry(t.number).or_insert(says);
            } else {
                wrong.entry(t.number).or_insert((says, 0)).1 += 1;
            }
        }
        if has_own && !wrong.is_empty() {
            held.extend(wrong.keys().cloned());
            out.push(Warning::Holds { of: v.label.clone(), others: wrong.into_values().map(|w| w.0).collect() });
        } else if let Some((says, count)) = wrong.into_values().max_by_key(|w| w.1) {
            out.push(Warning::OtherNumber { of: v.label.clone(), says, count, files: files.len() as u64 });
        }
        if !own.is_empty() {
            out.push(Warning::OwnNumbers { of: v.label.clone(), others: own.into_values().collect() });
        }
    }

    let names: Vec<HashSet<String>> =
        contents.iter().map(|(files, _)| files.iter().filter(|f| !is_by_itself(&f.name)).map(|f| without_numbers(&f.name)).collect()).collect();
    let alone = |i: usize| {
        !names[i].is_empty() && {
            let mut others = names.iter().enumerate().filter(|(k, n)| *k != i && !n.is_empty()).map(|(_, n)| n).peekable();
            others.peek().is_some() && others.all(|n| n.is_disjoint(&names[i]))
        }
    };
    // (of two that differ from each other, the newer one is named; and what was said about a folder already is reason enough)
    let is_said = |i: usize| out.iter().any(|w| matches!(w, Warning::Holds { of, .. } | Warning::OtherNumber { of, .. } if *of == versions[i].label));
    if let Some(i) = (0..names.len()).find(|&i| alone(i) && !is_said(i)) {
        out.push(Warning::OtherNames { of: versions[i].label.clone() });
    }

    if let Some(w) = versions.windows(2).find(|w| w[0].number == w[1].number) {
        out.push(Warning::Twice { a: w[0].label.clone(), b: w[1].label.clone() });
    }

    let newest = &versions[0];
    let mut others = versions.iter().enumerate().filter(|(_, v)| v.number != newest.number).peekable();
    if let Some((_, last)) = others.peek().copied() {
        let is_small = |now: Part, before: Part| now.files.saturating_mul(2) < before.files || now.size.saturating_mul(3) < before.size;
        let all = |v: &Version<I>| Part { files: v.files, size: v.size, missing: 0 };
        let now = all(newest);
        // (beside every older one: the one just before can be a failed try as well)
        let found = if now.files == 0 || now.size == 0 {
            Some((String::new(), now, last, all(last)))
        } else if contents.is_empty() {
            let small = others.find(|(_, v)| is_small(now, all(v))).map(|(_, v)| v);
            (missing > 0 || small.is_some()).then(|| (String::new(), Part { missing, ..now }, small.unwrap_or(last), all(small.unwrap_or(last))))
        } else {
            // Part by part: a version can have passes that the others do not have, and is not more finished for that. What is a small
            // piece of the older version (a note, a thumbnail) says nothing.
            let of = |i: usize| parts(&contents[i].0, &versions[i].number);
            let mine = of(0);
            let small = others.clone().find_map(|(i, v)| of(i).into_iter().filter(|(_, p)| p.size.saturating_mul(10) >= v.size).find_map(|(k, p)| {
                let now = *mine.get(&k)?;
                is_small(now, p).then(|| (part_name(&k, mine.keys().chain(of(i).keys())), now, v, p))
            }));
            small.or_else(|| {
                let (k, now) = mine.iter().find(|(_, p)| p.missing > 0)?;
                Some((part_name(k, mine.keys()), *now, last, others.next().and_then(|(i, _)| of(i).get(k).copied()).unwrap_or_else(|| all(last))))
            })
        };
        if let Some((name, now, v, before)) = found {
            out.push(Warning::Unfinished {
                newest: newest.label.clone(),
                of: name,
                files: now.files,
                size: now.size,
                missing: now.missing,
                before: v.label.clone(),
                before_files: before.files,
                before_size: before.size,
            });
        }
    }

    // (0: a date that is not known, or an empty folder)
    let dated: Vec<_> = versions.iter().filter(|v| v.mtime != 0).collect();
    if let Some(w) = dated.windows(2).find(|w| w[0].number != w[1].number && w[1].mtime > w[0].mtime.saturating_add(SAME_TIME)) {
        out.push(Warning::OlderIsNewer { older: w[1].label.clone(), newer: w[0].label.clone() });
    }

    let times = || dated.iter().map(|v| v.mtime);
    if dated.len() > 1 && let (Some(first), Some(last)) = (times().min(), times().max()) && last - first <= SAME_TIME {
        out.push(Warning::SameTime);
    }

    if versions.iter().all(|v| v.number.len() == 1) {
        let numbers: Vec<u32> = versions.windows(2).flat_map(|w| w[1].number[0] + 1..w[0].number[0]).filter(|n| !held.iter().any(|h| h[0] == *n)).take(11).collect();
        // (a year as a version, or a jump to v100, is no list of lost files)
        if (1..=10).contains(&numbers.len()) {
            let mut numbers = numbers;
            numbers.sort_unstable();
            out.push(Warning::Missing { numbers });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files by path, with size and date; a path that ends with `/` is an empty folder, one that ends with `!` a folder not read.
    struct List {
        names: Vec<(String, usize, bool, u64, u32)>,
        unread: Vec<usize>,
    }

    impl List {
        fn new(files: &[(&str, u64, u32)]) -> List {
            let mut l = List { names: vec![(String::new(), usize::MAX, true, 0, 0)], unread: Vec::new() };
            for &(path, size, mtime) in files {
                let parts: Vec<&str> = path.split('/').collect();
                let mut at = 0;
                for (i, part) in parts.iter().enumerate() {
                    match *part {
                        "" => break,
                        "!" => { l.unread.push(at); break }
                        _ => {}
                    }
                    let is_dir = i + 1 < parts.len();
                    at = l.names.iter().position(|n| n.1 == at && n.0 == *part).unwrap_or_else(|| {
                        l.names.push((part.to_string(), at, is_dir, size, mtime));
                        l.names.len() - 1
                    });
                }
            }
            l
        }

        fn groups(&self) -> Vec<Group<usize>> {
            find(self, 0, true)
        }
    }

    impl Source for List {
        type Id = usize;
        fn children(&self, folder: usize) -> Vec<usize> {
            (1..self.names.len()).filter(|&i| self.names[i].1 == folder).collect()
        }
        fn is_dir(&self, id: usize) -> bool {
            self.names[id].2
        }
        fn name(&self, id: usize) -> Cow<'_, str> {
            Cow::Borrowed(&self.names[id].0)
        }
        fn size(&self, id: usize) -> u64 {
            self.names[id].3
        }
        fn mtime(&self, id: usize) -> u32 {
            self.names[id].4
        }
        fn is_read(&self, folder: usize) -> bool {
            !self.unread.contains(&folder)
        }
    }

    fn number(name: &str) -> Option<Number> {
        token(name).map(|t| t.number)
    }

    /// The one group of these files.
    fn group(files: &[(&str, u64, u32)]) -> Group<usize> {
        let mut g = List::new(files).groups();
        assert_eq!(g.len(), 1, "{g:?}");
        g.remove(0)
    }

    fn labels(v: &[Version<usize>]) -> Vec<&str> {
        v.iter().map(|v| v.label.as_str()).collect()
    }

    /// A group that must not mark itself, for this one reason.
    fn doubt(files: &[(&str, u64, u32)]) -> Warning {
        let mut g = group(files);
        assert!(g.is_doubtful(), "{g:?}");
        assert!((0..4).all(|keep| g.to_mark(keep).is_empty()), "marked by itself: {g:?}");
        assert!(!g.older(1).is_empty(), "by hand it can be marked");
        g.warnings.retain(Warning::blocks);
        assert_eq!(g.warnings.len(), 1, "{:?}", g.warnings);
        g.warnings.remove(0)
    }

    #[test]
    fn the_largest_in_a_folder_come_first_and_the_rest_is_counted() {
        let l = List::new(&[("v1/a.mov", 50, 1), ("v1/sub/b.mov", 90, 1), ("v1/sub/in/c.txt", 1, 1), ("v1/d.txt", 2, 1),
            ("v1/p/s_0001.exr", 20, 1), ("v1/p/s_0002.exr", 20, 1), ("v1/p/s_0003.exr", 20, 1), ("v2/x.mov", 999, 1)]);
        let of = |n| {
            let c = contents_of(&l, 1, n);
            (c.largest.iter().map(|p| (p.place.clone(), p.name.clone(), p.ids.len(), p.size)).collect::<Vec<_>>(), c.more, c.more_size)
        };
        let piece = |place: &str, name: &str, files: usize, size: u64| (place.to_string(), name.to_string(), files, size);
        assert_eq!(of(3), (vec![piece("sub", "b.mov", 1, 90), piece("p", "s_[0001–0003].exr", 3, 60), piece("", "a.mov", 1, 50)], 2, 3));
        assert_eq!(of(1).1, 6, "every frame counts");
        // what is shown of it: the largest that can be seen, the first of numbered ones, however few are listed
        let shown = |files: &[(&str, u64, u32)]| {
            let l = List::new(files);
            contents_of(&l, 1, 1).picture.map(|i| l.names[i].0.clone())
        };
        assert_eq!(contents_of(&l, 1, 1).picture.map(|i| l.names[i].0.as_str()), Some("b.mov"));
        assert_eq!(shown(&[("v1/s_0002.exr", 20, 1), ("v1/s_0001.exr", 20, 1), ("v1/s_0003.exr", 20, 1), ("v1/a.mov", 50, 1), ("v1/big.wav", 900, 1), ("v1/x.aep", 800, 1)]).as_deref(), Some("s_0001.exr"));
        assert_eq!(shown(&[("v1/a.txt", 2, 1), ("v1/b.zip", 9, 1)]), None);
        assert_eq!((of(9).0.len(), of(9).0[4].0.clone(), of(9).1), (5, "sub\\in".to_string(), 0));
    }

    #[test]
    fn a_version_is_a_word_with_a_number() {
        for (name, n) in [
            ("film_v2.mp4", vec![2]), ("Film V02.mp4", vec![2]), ("v0003", vec![3]), ("film ver 4.mp4", vec![4]), ("film-version-12.doc", vec![12]),
            ("plan rev.3.pdf", vec![3]), ("game v2.1.zip", vec![2, 1]), ("game v2.1.3.zip", vec![2, 1, 3]), ("a_v1.7z", vec![1]), ("a_v1.3gp", vec![1]),
            ("cut_v1_sound_v4.wav", vec![4]), ("ślub_v2.mp4", vec![2]), ("storm_v02.0001.jpg", vec![2]), ("backup_v3.001", vec![3]),
        ] {
            assert_eq!(number(name), Some(n), "{name}");
        }
        for name in ["mov2.mp4", "v1080p.mp4", "film v2a.mp4", "v20261228", "tv 4.txt", "śv2.mp4", "movie 2.mp4", "v", "v_", "love.txt", "", "v.mp4"] {
            assert_eq!(number(name), None, "{name}");
        }
    }

    #[test]
    fn versions_are_grouped_and_the_newest_stay() {
        let g = group(&[("Videos/wedding_v1.mp4", 100, 1000), ("Videos/wedding_v3.mp4", 120, 3000), ("Videos/wedding_v2.mp4", 110, 2000), ("Videos/other.mp4", 9, 9)]);
        assert_eq!((g.title.as_str(), labels(&g.versions)), ("wedding_v#.mp4", vec!["v3", "v2", "v1"]));
        assert_eq!(g.warnings, []);
        assert_eq!(labels(g.to_mark(1)), ["v2", "v1"]);
        assert_eq!(labels(g.to_mark(2)), ["v1"]);
        assert!(g.to_mark(3).is_empty());
        assert_eq!(labels(g.to_mark(0)), ["v2", "v1"], "one always stays");
    }

    #[test]
    fn models_have_versions() {
        let g = group(&[("car_v1.obj", 100, 1000), ("car_v2.OBJ", 100, 2000)]);
        assert_eq!((labels(&g.versions), g.warnings), (vec!["v2", "v1"], vec![]));
        let mut files = numbered("v01/water_", 1..=6, 1000);
        files.extend(numbered("v02/water_", 1..=6, 2000));
        files.iter_mut().for_each(|f| f.0 = f.0.replace(".jpg", ".obj"));
        assert_eq!(labels(&group(&borrowed(&files)).versions), ["v02", "v01"]);
        assert!(List::new(&[("a_v1.dll", 1, 1), ("a_v2.dll", 1, 2)]).groups().is_empty());
    }

    #[test]
    fn ten_comes_after_nine() {
        let g = group(&[("a_v9.mp4", 100, 1000), ("a_v10.mp4", 100, 2000), ("a_v8.mp4", 100, 500)]);
        assert_eq!(labels(&g.versions), ["v10", "v9", "v8"]);
    }

    #[test]
    fn spelling_makes_no_group_of_its_own() {
        let g = group(&[("My Film_v1.mp4", 100, 1000), ("my_film v02.MP4", 100, 2000), ("MY-FILM_V003.mp4", 100, 3000)]);
        assert_eq!((labels(&g.versions), g.warnings), (vec!["V003", "v02", "v1"], vec![]));
    }

    #[test]
    fn other_names_kinds_and_folders_stay_apart() {
        let none = |files: &[(&str, u64, u32)]| assert!(List::new(files).groups().is_empty(), "{files:?}");
        none(&[("a_v1.mp4", 1, 1), ("b_v2.mp4", 1, 2)]);
        none(&[("a_v1.mp4", 1, 1), ("a_v2.mov", 1, 2)]);
        none(&[("x/a_v1.mp4", 1, 1), ("y/a_v2.mp4", 1, 2)]);
        none(&[("clip 1 1_v1.mp4", 1, 1), ("clip 11_v2.mp4", 1, 2)]);
        none(&[("a_v1/x.txt", 1, 1), ("a_v2", 1, 2)]);
        none(&[("a_v1.mp4", 1, 1)]);
    }

    #[test]
    fn folders_are_versions_with_all_that_is_in_them() {
        let g = group(&[
            ("Album/v01/page 1.jpg", 10, 1000), ("Album/v01/more/page 2.jpg", 10, 1100),
            ("Album/v02/page 1.jpg", 10, 2000), ("Album/v02/more/page 2.jpg", 12, 2100), ("Album/v02/Thumbs.db", 1, 9000),
        ]);
        assert_eq!((g.title.as_str(), labels(&g.versions)), ("v#", vec!["v02", "v01"]));
        assert_eq!((g.versions[0].files, g.versions[0].size, g.versions[0].mtime), (3, 23, 2100), "a file Windows made has no say in the date");
        assert_eq!(g.warnings, [], "files without a version in a version's folder are as they should be");
        // the versions in the folders of a group are not listed again
        let nested = [("v1/a_v1.mp4", 5, 1000), ("v1/a_v2.mp4", 5, 2000), ("v2/a_v1.mp4", 5, 3000), ("v2/a_v2.mp4", 5, 4000)];
        assert_eq!(List::new(&nested).groups().len(), 1);
        // a folder that is the only version is looked into
        assert_eq!(group(&[("v1/a_v1.mp4", 5, 1000), ("v1/a_v2.mp4", 5, 2000)]).title, "a_v#.mp4");
    }

    fn numbered(head: &str, numbers: impl Iterator<Item = u32>, mtime: u32) -> Vec<(String, u64, u32)> {
        numbers.map(|n| (format!("{head}{n:04}.jpg"), 10, mtime)).collect()
    }

    fn borrowed(files: &[(String, u64, u32)]) -> Vec<(&str, u64, u32)> {
        files.iter().map(|f| (f.0.as_str(), f.1, f.2)).collect()
    }

    #[test]
    fn numbered_files_are_one_version() {
        let mut files = numbered("storm_v01_", 1..=20, 1000);
        files.extend(numbered("storm_v02_", 1..=24, 2000));
        let g = group(&borrowed(&files));
        assert_eq!((g.title.as_str(), g.versions[0].name.as_str()), ("storm_v#_[0001–0024].jpg", "storm_v02_[0001–0024].jpg"));
        assert_eq!((g.versions[0].ids.len(), g.versions[0].files, g.versions[0].size, g.versions[1].files), (24, 24, 240, 20));
        assert_eq!(g.warnings, []);
        assert_eq!(g.to_mark(1)[0].ids.len(), 20);
    }

    #[test]
    fn another_number_in_the_folder() {
        let mut files = numbered("v02/storm_v02_", 1..=8, 1000);
        files.extend(numbered("v03/storm_v03_", 1..=6, 2000));
        files.extend(numbered("v03/storm_v02_", 7..=8, 2000));
        // (two files are no set of numbered files, so nothing else is wrong)
        assert_eq!(doubt(&borrowed(&files)), Warning::Holds { of: "v03".into(), others: vec!["v02".into()] });
        // with no file of its own
        let mut files = numbered("v02/storm_v02_", 1..=8, 1000);
        files.extend(numbered("v03/storm_v02_", 1..=8, 2000));
        assert_eq!(doubt(&borrowed(&files)), Warning::OtherNumber { of: "v03".into(), says: "v02".into(), count: 8, files: 8 });
    }

    #[test]
    fn a_file_with_a_number_of_its_own_is_only_said() {
        let own = |others: &[&str]| Warning::OwnNumbers { of: "V30".into(), others: others.iter().map(|o| o.to_string()).collect() };
        let base = [("X_V29/X_V29.mov", 100, 1000), ("X_V30/X_V30.mov", 100, 2000)];
        let with = |more: &[(&'static str, u64, u32)]| base.iter().chain(more).copied().collect::<Vec<_>>();
        let g = group(&with(&[("X_V30/notes_V01.txt", 1, 2000), ("X_V30/ref/plate_V02_0001.exr", 1, 2000)]));
        assert_eq!((g.warnings.as_slice(), labels(g.to_mark(1))), (&[own(&["V01", "V02"])][..], vec!["V29"]), "it does not stop the button");
        // the same notes under another number in the older one: neither says the number of its folder
        assert_eq!(group(&with(&[("X_V30/notes_V02.txt", 1, 2000), ("X_V29/notes_V01.txt", 1, 1000)])).warnings.iter().filter(|w| w.blocks()).count(), 0);
        // a version that is not there is still missing when only some notes have its number
        let g = group(&[("X_V28/X_V28.mov", 100, 1000), ("X_V30/X_V30.mov", 100, 2000), ("X_V30/notes_V29.txt", 1, 2000)]);
        assert_eq!(g.warnings, [own(&["V29"]), Warning::Missing { numbers: vec![29] }]);
    }

    #[test]
    fn another_version_of_the_same_thing_in_the_folder_stops_it() {
        let holds = |of: &str, other: &str| Warning::Holds { of: of.into(), others: vec![other.into()] };
        // 1: beside one with the right number, whatever it is called
        assert_eq!(doubt(&[("X_V21/a.txt", 100, 1000), ("X_V22/a.txt", 100, 2000), ("X_V22/film_V22.mov", 9, 2000), ("X_V22/in/Film_V21.mp4", 9, 2000)]), holds("V22", "V21"));
        // 2: the right one is in the folder of another version
        assert_eq!(doubt(&[("X_V21/film_V21.mov", 100, 1000), ("X_V22/film_V21.mov", 100, 2000), ("X_V22/cut_V22.mov", 9, 2000)]), holds("V22", "V21"));
        // 3: it is called like the folder
        assert_eq!(doubt(&[("X_V29/a.txt", 100, 1000), ("X_V30/a.txt", 100, 2000), ("X_V30/cut_V30.mov", 9, 2000), ("X_V30/X_V29.mov", 9, 2000)]), holds("V30", "V29"));
        // numbered pictures of it too, and in folders called by their number alone
        let mut files = numbered("X_V29/X_V29_", 1..=8, 1000);
        files.extend(numbered("X_V30/X_V30_", 1..=8, 2000));
        files.extend(numbered("X_V30/X_V29_", 11..=12, 2000));
        assert_eq!(doubt(&borrowed(&files)), holds("V30", "V29"));
        assert_eq!(doubt(&[("V29/V29.mov", 100, 1000), ("V30/V30.mov", 100, 2000), ("V30/V29.mov", 100, 2000)]), holds("V30", "V29"));
        // beside notes with a number of their own it is still said
        let g = group(&[("X_V29/X_V29.mov", 100, 1000), ("X_V30/X_V30.mov", 100, 2000), ("X_V30/X_V29.mov", 100, 2000), ("X_V30/notes_V01.txt", 1, 2000)]);
        assert_eq!(g.warnings, [holds("V30", "V29"), Warning::OwnNumbers { of: "V30".into(), others: vec!["V01".into()] }]);
        assert!(g.is_doubtful() && g.to_mark(1).is_empty());
        // with no file of its own nothing changes: another number, whatever it is about
        assert_eq!(doubt(&[("X_V29/a.mov", 100, 1000), ("X_V30/a.mov", 100, 2000), ("X_V30/notes_V01.txt", 1, 2000)]), Warning::OtherNumber { of: "V30".into(), says: "V01".into(), count: 1, files: 2 });
    }

    /// Passes with versions of their own, that only one version has.
    fn with_passes() -> Vec<(String, u64, u32)> {
        let mut files = Vec::new();
        for v in [1, 2, 3, 7, 8, 9] {
            files.extend(numbered(&format!("shot_V0{v}/shot_V0{v}_"), 1..=40, 1000 * v));
        }
        files.extend(numbered("shot_V07/shot_V07_ENV_clouds_V03_", 1..=40, 7000));
        files.extend(numbered("shot_V07/shot_V07_ENV_V02_", 1..=40, 7000));
        files
    }

    #[test]
    fn a_pass_with_a_version_of_its_own_is_no_other_version() {
        assert_eq!(part("shot_V07_ENV_clouds_V03_0001.exr"), part("Shot_V09_ENV_clouds_V11_0200.exr"));
        // (V09 has every frame of what it shows: the passes of V07 are not missing in it)
        assert_eq!(group(&borrowed(&with_passes())).warnings, [Warning::Missing { numbers: vec![4, 5, 6] }]);
    }

    #[test]
    fn a_folder_with_other_versions_in_it_is_said_once() {
        let mut files = with_passes();
        for v in [4, 5, 6] {
            files.extend(numbered(&format!("shot_V04/shot_V0{v}_cd_"), 1..=15, 4000));
        }
        assert_eq!(group(&borrowed(&files)).warnings, [Warning::Holds { of: "V04".into(), others: vec!["V05".into(), "V06".into()] }]);
    }

    #[test]
    fn fewer_frames_of_the_same_pass_are_unfinished() {
        let mut files = with_passes();
        files.extend(numbered("shot_V10/shot_V10_", 1..=12, 10000));
        files.extend(numbered("shot_V10/shot_V10_ENV_V02_", 1..=40, 10000));
        let Warning::Unfinished { newest, files, missing, before, before_files, .. } = doubt(&borrowed(&files)) else { panic!() };
        assert_eq!((newest.as_str(), files, missing, before.as_str(), before_files), ("V10", 12, 0, "V09", 40));
    }

    #[test]
    fn it_is_said_which_files_are_too_few() {
        // the newer one is larger as a whole; only its pictures are fewer
        let files = [("v5/plate.png", 4150, 1000), ("v5/note.txt", 10, 1000), ("v7/plate.png", 1320, 2000), ("v7/film.mov", 9700, 2000)];
        let Warning::Unfinished { of, size, before_size, .. } = doubt(&files) else { panic!() };
        assert_eq!((of.as_str(), size, before_size), (".png", 1320, 4150));
        // two kinds of pictures: the ending alone would name both
        let files = [("v5/plate.png", 4150, 1000), ("v5/mask.png", 4000, 1000), ("v7/plate.png", 1320, 2000), ("v7/mask.png", 4000, 2000)];
        let Warning::Unfinished { of, .. } = doubt(&files) else { panic!() };
        assert_eq!(of, "plate.png");
        // all of it
        let Warning::Unfinished { of, .. } = doubt(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 33, 2000)]) else { panic!() };
        assert_eq!(of, "");
    }

    #[test]
    fn a_short_frame_number_is_no_other_version() {
        let g = group(&[("v1/a_v1.01.txt", 5, 1000), ("v1/a_v1.02.txt", 5, 1000), ("v2/a_v2.01.txt", 5, 2000), ("v2/a_v2.02.txt", 5, 2000)]);
        assert_eq!(g.warnings, []);
    }

    #[test]
    fn other_names_in_the_folder() {
        let files = [("v01/tree.jpg", 10, 1000), ("v02/tree.jpg", 10, 2000), ("v03/invoice.jpg", 10, 3000)];
        assert_eq!(doubt(&files), Warning::OtherNames { of: "v03".into() });
        // of two, the newer is named
        assert_eq!(doubt(&files[1..]), Warning::OtherNames { of: "v03".into() });
        // names that differ in numbers only are the same names
        assert_eq!(group(&[("v1/clip 1.mp4", 9, 1000), ("v2/Clip_7.mp4", 9, 2000)]).warnings, []);
    }

    #[test]
    fn one_number_written_twice() {
        let files = [("a_v3.mp4", 100, 2000), ("a_v03.mp4", 100, 2000), ("a_v2.mp4", 100, 1000)];
        assert_eq!(doubt(&files), Warning::Twice { a: "v03".into(), b: "v3".into() });
        let g = group(&files);
        assert_eq!(labels(g.older(1)), ["v2"], "both spellings of the newest stay");
        // with nothing older beside them
        let g = group(&files[..2]);
        assert!(g.is_doubtful() && g.older(1).is_empty());
    }

    #[test]
    fn the_newest_looks_unfinished() {
        let unfinished = |files: &[(&str, u64, u32)]| match doubt(files) {
            Warning::Unfinished { newest, files, missing, before, before_files, .. } => (newest, files, missing, before, before_files),
            w => panic!("{w:?}"),
        };
        // empty
        assert_eq!(unfinished(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 0, 2000)]), ("v2".into(), 1, 0, "v1".into(), 1));
        assert_eq!(unfinished(&[("v1/a.mp4", 100, 1000), ("v2/", 0, 0)]), ("v2".into(), 0, 0, "v1".into(), 1));
        // much smaller
        assert_eq!(unfinished(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 33, 2000)]).0, "v2");
        assert_eq!(group(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 34, 2000)]).warnings, []);
        // smaller than one further back: the one before was a failed try too
        let Warning::Unfinished { newest, before, .. } = doubt(&[("a_v1.abc", 900, 1000), ("a_v2.abc", 12, 2000), ("a_v3.abc", 100, 3000)]) else { panic!() };
        assert_eq!((newest.as_str(), before.as_str()), ("v3", "v1"));
        // far fewer files
        let mut files = numbered("v03/page_", 1..=70, 1000);
        files.extend(numbered("v04/page_", 1..=18, 2000));
        assert_eq!(unfinished(&borrowed(&files)), ("v04".into(), 18, 0, "v03".into(), 70));
        // gaps, in files and in folders
        for (old, new) in [("storm_v01_", "storm_v02_"), ("v01/storm_", "v02/storm_")] {
            let mut files = numbered(old, 1..=20, 1000);
            files.extend(numbered(new, (1..=20).filter(|n| *n != 7), 2000));
            assert_eq!(unfinished(&borrowed(&files)), ("v02".into(), 19, 1, "v01".into(), 20));
        }
    }

    #[test]
    fn the_older_one_was_changed_later() {
        assert_eq!(doubt(&[("a_v1.mp4", 100, 5000), ("a_v2.mp4", 100, 2000)]), Warning::OlderIsNewer { older: "v1".into(), newer: "v2".into() });
        // without a date
        assert_eq!(group(&[("a_v1.mp4", 100, 5000), ("a_v2.mp4", 100, 0)]).warnings, []);
    }

    #[test]
    fn all_saved_in_one_go() {
        assert_eq!(doubt(&[("a_v1.mp4", 100, 2060), ("a_v2.mp4", 100, 2000)]), Warning::SameTime);
        assert_eq!(doubt(&[("a_v1.mp4", 100, 2000), ("a_v2.mp4", 100, 2000), ("a_v3.mp4", 100, 2050)]), Warning::SameTime);
        assert_eq!(group(&[("a_v1.mp4", 100, 2000), ("a_v2.mp4", 100, 2050), ("a_v3.mp4", 100, 2061)]).warnings, []);
        assert_eq!(group(&[("a_v1.mp4", 100, 0), ("a_v2.mp4", 100, 2000)]).warnings, []);
    }

    #[test]
    fn a_folder_that_was_not_read() {
        let files = [("v1/a.mp4", 100, 1000), ("v2/a.mp4", 100, 2000), ("v1/locked/!", 0, 0)];
        assert_eq!(doubt(&files), Warning::Unread { of: "v1".into() });
    }

    #[test]
    fn a_missing_number_is_only_said() {
        let g = group(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 100, 2000), ("a_v4.mp4", 100, 4000)]);
        assert_eq!(g.warnings, [Warning::Missing { numbers: vec![3] }]);
        assert!(!g.is_doubtful());
        assert_eq!(labels(g.to_mark(2)), ["v1"]);
        assert_eq!(group(&[("a_v1.mp4", 100, 1000), ("a_v2026.mp4", 100, 2000)]).warnings, [], "no list of two thousand numbers");
    }

    #[test]
    fn what_programs_keep_is_left_alone() {
        let l = List::new(&[
            ("Windows/v3.0/a.dll", 9, 1000), ("Windows/v3.5/a.dll", 9, 2000), ("Users/me/AppData/x_v1.dat", 9, 1000), ("Users/me/AppData/x_v2.dat", 9, 2000),
            ("web/node_modules/api/v1/a.js", 9, 1000), ("web/node_modules/api/v2/a.js", 9, 2000),
            (".tool/history/8f2@v1", 9, 1000), (".tool/history/8f2@v2", 9, 2000), ("plugin/version_30_x.py", 9, 1000), ("plugin/version_31_x.py", 9, 2000),
            ("api/V2/a.cpp", 9, 1000), ("api/V2/notes.txt", 9, 1000), ("api/V2/a.h", 9, 1000), ("api/V3/a.cpp", 9, 2000),
            ("Photos/Windows/house_v1.jpg", 9, 1000), ("Photos/Windows/house_v2.jpg", 9, 2000),
        ]);
        assert_eq!(l.groups().iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["house_v#.jpg"]);
    }
}
