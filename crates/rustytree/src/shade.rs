//! The colours that say what could go: on the map by how old things are, and in "Clean up" by which versions and copies are spare.
//!
//! All of them end in one thing: a colour and perhaps some words for a tile, worked out once for a map and looked up while it is drawn.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

use gpui::{Hsla, hsla};
use rustytree_scan::map::{Key, What};
use rustytree_scan::{Filter, Metric, NodeId, Total, Totals, Tree, stats};

use crate::copies::Copies;
use crate::lang::say;
use crate::look::Look;
use crate::model::Model;
use crate::older::Older;
use crate::paint::{change_color, mix};
use crate::settings::{AgeColors, CopyColors, OlderColors};
use crate::text;

/// New to old. Blue at the one end and red at the other are told apart also by those who do not see red or green (checked), which is not
/// so of the colours for the size.
const AGE: [u32; 5] = [0x2A5F8F, 0x63A7B5, 0xE3CF7A, 0xE38A2F, 0xC92B2B];
const NO_DATE: u32 = 0x73737C;
/// What stays, and what somebody should look at first.
const STAYS: u32 = 0x33749C;
const CHECK: u32 = 0xB9A3D6;
/// Older versions that could go, and spare copies. The red is far from the blue for everybody, and from the accent of this program.
const OLDER: u32 = AGE[3];
const SPARE: u32 = AGE[4];
/// For the groups of copies that free the most; each has its number too.
const GROUPS: [u32; 8] = [0x3D72E8, 0xE6B422, 0xE4513D, 0x14AE9B, 0xA05CE0, 0x9CB82B, 0xEE8A26, 0xDD4A94];
const OTHERS: u32 = 0x9A8F7A;
/// A folder sleeps when no file in it changed for so many days.
const ASLEEP: u32 = 182;

/// What there is to say of ages in a folder.
pub struct Ages {
    now: u32,
    /// By age, see [`stats::age`].
    pub sums: [u64; 6],
    pub folders: HashMap<NodeId, stats::FolderAge>,
    /// The outermost folders that sleep, since when, and what is in them by age.
    asleep: HashMap<NodeId, u32>,
    pub sleeping: [u64; 6],
}

/// What it was read of: until one of these is another one it need not be read again.
struct ReadOf {
    tree: Weak<Tree>,
    view: NodeId,
    metric: Metric,
    filter: Option<Arc<Filter>>,
    /// (while it scans there is more in it each time, and less once something is deleted)
    shown: Total,
    day: u32,
}

/// The ages read last.
#[derive(Default)]
pub struct Memory(Mutex<Option<(ReadOf, Arc<Ages>)>>);

impl Memory {
    /// Not on the interface thread: with millions of files it takes a while the first time.
    pub fn ages(&self, tree: &Arc<Tree>, totals: &Totals, view: NodeId, metric: Metric, filter: &Option<Arc<Filter>>, shown: Total) -> Arc<Ages> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
        let of = ReadOf { tree: Arc::downgrade(tree), view, metric, filter: filter.clone(), shown, day: now / 86_400 };
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.take_if(|(k, _)| !(k.tree.ptr_eq(&of.tree) && (k.view, k.metric, k.day) == (view, metric, of.day) && k.shown == shown && k.filter == of.filter));
        kept.get_or_insert_with(|| {
            let (sums, folders) = stats::ages(tree, totals, view, metric, now);
            let asleep = stats::asleep(tree, &folders, view, ASLEEP, now);
            let mut sleeping = [0; 6];
            asleep.iter().for_each(|(&n, &at)| sleeping[stats::age(at, now)] += metric.of(&tree.total(n, totals)));
            (of, Arc::new(Ages { now, sums, folders, asleep, sleeping }))
        }).1.clone()
    }
}

/// Which colours a map has.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// `from`: only what is of this age or older has its colour.
    Ages(AgeColors, usize),
    /// So many versions stay; and which list it is.
    Older(OlderColors, usize, u64),
    Copies(CopyColors),
}

/// Entries are numbered one after another: this spreads them well enough, and in a fraction of the time the usual way takes.
#[derive(Default)]
struct Spread(u64);

impl Hasher for Spread {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.write_u32(b as u32));
    }

    fn write_u8(&mut self, n: u8) {
        self.write_u32(n as u32);
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0.rotate_left(5) ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

type Quick<K, V> = HashMap<K, V, BuildHasherDefault<Spread>>;

/// What an entry is in "Clean up": its colour, and whether it could go.
#[derive(Clone, Copy)]
struct Is {
    color: Hsla,
    spare: bool,
}

/// Several entries together: their size, and the place in the list of the first of them.
#[derive(Clone, Copy)]
struct Part {
    size: u64,
    first: u32,
}

/// What of the list is in a folder, all levels down.
#[derive(Clone, Copy)]
struct Held {
    spare: Part,
    stays: Part,
}

impl Default for Held {
    fn default() -> Held {
        let none = Part { size: 0, first: u32::MAX };
        Held { spare: none, stays: none }
    }
}

impl Held {
    fn add(&mut self, o: Held) {
        for (a, b) in [(&mut self.spare, o.spare), (&mut self.stays, o.stays)] {
            *a = Part { size: a.size.saturating_add(b.size), first: a.first.min(b.first) };
        }
    }

    /// What could go, if anything, and not what stays beside it.
    fn main(&self) -> Part {
        if self.spare.first < u32::MAX { self.spare } else { self.stays }
    }
}

/// An entry of a version or a copy: only the first one of it has the size.
type Entry = (NodeId, u64, Is);

/// What a list of "Clean up" says, whichever map is drawn: another one for every step of a window made larger need not read it again.
#[derive(Default)]
pub struct Said {
    of: Quick<NodeId, Is>,
    /// These entries and all folders around them.
    held: Quick<NodeId, Held>,
    /// By the place in the list.
    colors: Vec<Hsla>,
    /// The number of a group of copies on its tiles: in front of the size, and in the middle of a tile without words.
    pub marks: HashMap<Key, usize>,
    /// Groups of copies that have a number.
    pub numbers: Vec<usize>,
    pub spare: u64,
    pub check: u64,
    /// On its way to the bin: in the colours of what could go, and no longer counted with it.
    pub going: u64,
}

impl Said {
    fn held(&self, n: NodeId) -> Held {
        self.held.get(&n).copied().unwrap_or_default()
    }

    /// Takes the entries in the order of the list, and adds up what is in every folder.
    fn take(&mut self, tree: &Tree, entries: Vec<Entry>) {
        self.of.reserve(entries.len());
        self.held.reserve(entries.len());
        self.colors = entries.iter().map(|e| e.2.color).collect();
        let mut by_number: Vec<(u32, Entry)> = (0..).zip(entries).collect();
        // (those of one folder lie together then, also in memory: with a hundred thousand of them most of the time went there)
        by_number.sort_unstable_by_key(|e| e.1.0);
        let mut folders: Vec<(NodeId, Held)> = Vec::new();
        for (first, (n, size, is)) in by_number {
            self.of.insert(n, is);
            let mut held = Held::default();
            *if is.spare { &mut held.spare } else { &mut held.stays } = Part { size, first };
            self.held.entry(n).or_default().add(held);
            match (tree.parent(n), folders.last_mut()) {
                (Some(p), Some(last)) if last.0 == p => last.1.add(held),
                (Some(p), _) => folders.push((p, held)),
                _ => {}
            }
        }
        // level by level: every time there are fewer
        while !folders.is_empty() {
            folders.sort_unstable_by_key(|f| f.0);
            let mut around: Vec<(NodeId, Held)> = Vec::new();
            for (n, held) in folders {
                self.held.entry(n).or_default().add(held);
                match (tree.parent(n), around.last_mut()) {
                    (Some(p), Some(last)) if last.0 == p => last.1.add(held),
                    (Some(p), _) => around.push((p, held)),
                    _ => {}
                }
            }
            folders = around;
        }
    }
}

#[derive(Default)]
struct Colors {
    /// Every tile of the map is in it.
    tiles: HashMap<Key, Hsla>,
    /// Of folders with something to say: the line around them and the ground of their name.
    folders: HashMap<NodeId, Hsla>,
}

/// The colours of one map.
#[derive(Default)]
pub struct Shade {
    now: Rc<Colors>,
    /// Those of the map before: tiles that are on their way out keep them.
    before: Option<Rc<Colors>>,
    pub calm: Hsla,
    /// Beside the size.
    pub words: HashMap<Key, String>,
    pub said: Rc<Said>,
    /// The largest files have their frames as with the usual colours.
    pub framed: bool,
}

impl Shade {
    pub fn tile(&self, k: Key) -> Hsla {
        self.now.tiles.get(&k).or_else(|| self.before.as_ref()?.tiles.get(&k)).copied().unwrap_or(self.calm)
    }

    pub fn folder(&self, n: NodeId) -> Option<Hsla> {
        let of = if self.now.tiles.contains_key(&(n, false)) { &self.now } else { self.before.as_ref()? };
        of.folders.get(&n).copied()
    }

    /// The colour of a line of the list, unless it is one with nothing to say.
    pub fn line(&self, n: NodeId) -> Option<Hsla> {
        self.said.of.get(&n).map(|i| i.color).filter(|&c| c != self.calm)
    }

    fn done(mut self, m: &Model, mut c: Colors) -> Shade {
        m.tiles.iter().for_each(|t| _ = c.tiles.entry(t.key()).or_insert(self.calm));
        self.now = Rc::new(c);
        self
    }
}

/// The colours made last, and what they were made of.
pub struct Kept {
    model: Rc<Model>,
    way: Way,
    look: Look,
    /// (which copy stays depends on what is marked, on its way or in a folder where nothing is to be marked)
    copies: Option<Rc<()>>,
    shade: Rc<Shade>,
}

impl Kept {
    /// The colours for this map: those of the last picture, or once made anew.
    pub fn shade(kept: &mut Option<Kept>, tree: &Tree, m: &Rc<Model>, look: &Look, way: Way, older: &Older, copies: &Copies) -> Rc<Shade> {
        let tint = matches!(way, Way::Copies(..)).then(|| copies.tint());
        let same_copies = |k: &Kept| match (&k.copies, &tint) { (Some(a), Some(b)) => Rc::ptr_eq(a, b), (a, b) => a.is_none() && b.is_none() };
        let same = |k: &Kept| k.way == way && Rc::ptr_eq(&k.model, m) && k.look == *look && same_copies(k);
        if let Some(k) = kept.as_ref().filter(|k| same(k)) {
            return k.shade.clone();
        }
        let said = || kept.as_ref().filter(|k| k.way == way && k.look == *look && same_copies(k)).map(|k| k.shade.said.clone());
        let mut shade = match way {
            Way::Ages(colors, from) => of_ages(tree, m, look, colors, from),
            Way::Older(colors, keep, _) => lay(tree, m, look, colors == OlderColors::Spare, said().unwrap_or_else(|| Rc::new(of_older(tree, look, colors, older, keep)))),
            Way::Copies(colors) => lay(tree, m, look, false, said().unwrap_or_else(|| Rc::new(of_copies(tree, look, colors, copies)))),
        };
        shade.before = kept.take().filter(|k| std::mem::discriminant(&k.way) == std::mem::discriminant(&way) && k.look == *look).map(|k| k.shade.now.clone());
        let shade = Rc::new(shade);
        *kept = Some(Kept { model: m.clone(), way, look: look.clone(), copies: tint, shade: shade.clone() });
        shade
    }
}

fn on(look: &Look, c: u32) -> Hsla {
    let c = Hsla::from(gpui::rgb(c));
    if look.dark { c } else { mix(c, hsla(0., 0., 1., 1.), 0.08) }
}

pub fn age_color(look: &Look, age: usize) -> Hsla {
    on(look, AGE.get(age).copied().unwrap_or(NO_DATE))
}

pub fn stays(look: &Look) -> Hsla {
    on(look, STAYS)
}

pub fn spare_copy(look: &Look) -> Hsla {
    on(look, SPARE)
}

pub fn older(look: &Look) -> Hsla {
    on(look, OLDER)
}

/// `faint`: beside colours that say only what could go.
pub fn check(look: &Look, faint: bool) -> Hsla {
    if faint { mix(change_color(look, None), on(look, CHECK), 0.55) } else { on(look, CHECK) }
}

/// A version older than those that stay, by how many are between.
pub fn version(look: &Look, i: usize) -> Hsla {
    on(look, AGE[(2 + i).min(4)])
}

pub fn group_color(look: &Look, k: usize) -> Hsla {
    on(look, GROUPS.get(k).copied().unwrap_or(OTHERS))
}

/// 0 to 1, from nothing to say to old and large.
pub fn both_color(look: &Look, t: f32) -> Hsla {
    let stops = [change_color(look, None), on(look, 0x7D6A3C), on(look, 0xE38A2F), on(look, 0xDB3A26)];
    let at = t.clamp(0., 1.) * 3.;
    let i = (at as usize).min(2);
    mix(stops[i], stops[i + 1], at - i as f32)
}

/// Nothing up to half a year, half at a year and a half, all from four years on.
fn how_old(mtime: u32, now: u32) -> f32 {
    let days = if stats::is_likely(mtime, now) { now.saturating_sub(mtime) / 86_400 } else { 0 } as f32;
    if days <= 182. { 0. } else { ((days / 182.).ln() / 8f32.ln()).min(1.) }
}

/// The same for what is of each age.
const OLD: [f32; 5] = [0., 0., 0.2, 0.5, 0.9];

/// By age. `from`: only what is of this age or older has its colour.
fn of_ages(tree: &Tree, m: &Model, look: &Look, colors: AgeColors, from: usize) -> Shade {
    let (mut s, mut c) = (Shade { calm: change_color(look, None), framed: true, ..Default::default() }, Colors::default());
    let Some(a) = &m.ages else { return s.done(m, c) };
    for t in &m.tiles {
        let roomy = t.rect.w > 90. && t.rect.h > 18.;
        if colors == AgeColors::Asleep {
            if !matches!(t.what, What::Rest { .. }) && let Some(&at) = a.asleep.get(&t.node) {
                c.folders.insert(t.node, age_color(look, stats::age(at, a.now)));
                if roomy {
                    s.words.insert(t.key(), say("asleep since {date}").replace("{date}", &text::day_or_year(at, a.now)));
                }
            }
            if !matches!(t.what, What::Folder { .. }) {
                let at = std::iter::successors(Some(t.node), |&n| tree.parent(n)).find_map(|n| a.asleep.get(&n));
                c.tiles.insert(t.key(), at.map_or(s.calm, |&at| age_color(look, stats::age(at, a.now))));
            }
            continue;
        }
        // (the small files are of the age of the largest of them)
        let node = match t.what {
            What::Folder { .. } => continue,
            What::Rest { largest, .. } => largest,
            What::Leaf => t.node,
        };
        let total = m.totals.seen(tree, node);
        if tree.is_dir(node) {
            // (its files are too small to be seen: it stands for what is in it)
            let f = a.folders.get(&node).copied().unwrap_or_default();
            let part = f.part_from(from);
            c.tiles.insert(t.key(), match colors {
                AgeColors::Both => both_color(look, (f.parts().iter().zip(OLD).map(|(p, old)| p * old).sum::<f32>() * m.scale.at(total.largest)).sqrt()),
                _ if from == 0 => age_color(look, f.main()),
                // (as strong as its part of that)
                _ if part > 0. => mix(s.calm, age_color(look, f.main().clamp(from, 4)), 0.35 + 0.65 * part),
                _ => s.calm,
            });
            continue;
        }
        let age = stats::age(total.mtime, a.now);
        let color = match colors {
            // (the size as on the colours for the size: by the others on this map)
            AgeColors::Both => both_color(look, (how_old(total.mtime, a.now) * m.scale.at(total.size)).sqrt()),
            _ if age < from || from > 0 && age == 5 => s.calm,
            _ => age_color(look, age),
        };
        c.tiles.insert(t.key(), if matches!(t.what, What::Rest { .. }) { mix(s.calm, color, 0.75) } else { color });
        if roomy && t.what == What::Leaf {
            s.words.insert(t.key(), if age == 5 { say("no date").into() } else { text::day_or_year(total.mtime, a.now) });
        }
    }
    s.done(m, c)
}

/// Puts what the list says on the tiles its entries are seen in, and with `folders` says in every folder what could go in it.
fn lay(tree: &Tree, m: &Model, look: &Look, folders: bool, said: Rc<Said>) -> Shade {
    let (mut s, mut c) = (Shade { calm: change_color(look, None), ..Default::default() }, Colors::default());
    let piles = m.totals.piles();
    let own: Quick<Key, ()> = m.tiles.iter().map(|t| (t.key(), ())).collect();
    let up = |n: NodeId| std::iter::successors(Some(n), |&n| piles.around(tree, n).or_else(|| tree.parent(n)));
    // an entry with all that is in it, and the numbered files it stands for
    let all_of = |n: NodeId| {
        let mut held = said.held(n);
        m.totals.pile(n).iter().flat_map(|p| &p.files).filter(|&&f| f != n).for_each(|&f| held.add(said.held(f)));
        held
    };
    for t in &m.tiles {
        let is_in = up(t.node).find_map(|n| said.of.get(&n));
        if matches!(t.what, What::Folder { .. }) {
            // (inside a version that goes as a whole the folder around it says it already)
            let going = said.held(t.node).spare;
            if folders && going.first < u32::MAX && is_in.is_none() {
                c.folders.insert(t.node, older(look));
                if t.rect.w > 90. {
                    s.words.insert(t.key(), format!("↓ {}", text::size(going.size)));
                }
            }
            continue;
        }
        if let Some(i) = is_in {
            c.tiles.insert(t.key(), i.color);
            continue;
        }
        let held = if matches!(t.what, What::Rest { .. }) {
            let small = tree.children(t.node).filter(|&n| !own.contains_key(&(n, false)) && !piles.hides(n));
            small.fold(Held::default(), |mut held, n| { held.add(all_of(n)); held })
        } else {
            all_of(t.node)
        };
        // in the tile of something larger, a folder too small to open or the small files: as strong as its part of that
        let part = held.main();
        if let Some(&color) = said.colors.get(part.first as usize) {
            let whole = m.totals.seen(tree, t.node).size;
            c.tiles.insert(t.key(), mix(s.calm, color, (0.35 + 0.65 * part.size as f32 / whole.max(1) as f32).min(1.)));
        }
    }
    s.said = said;
    s.done(m, c)
}

fn of_older(tree: &Tree, look: &Look, colors: OlderColors, list: &Older, keep: usize) -> Said {
    let (mut s, only) = (Said::default(), colors == OlderColors::Spare);
    let mut entries = Vec::new();
    let (doubtful, newest) = (check(look, only), if only { change_color(look, None) } else { stays(look) });
    let olders: [Hsla; 3] = std::array::from_fn(|i| if only { older(look) } else { version(look, i) });
    for (at, g) in list.listed().filter_map(|g| Some((g, list.group(g)?))) {
        let (leaves, sure) = (list.leaves(at, keep), !g.is_doubtful());
        let from = leaves.iter().position(|&l| l).unwrap_or(0);
        for (i, v) in g.versions.iter().enumerate() {
            let spare = leaves[i] && sure;
            // (nothing that somebody has to look at first is red, unless it is on its way)
            let color = if !sure && !list.is_going(at, i) { doubtful } else if leaves[i] { olders[(i - from).min(2)] } else { newest };
            *(if list.is_going(at, i) { &mut s.going } else if spare { &mut s.spare } else { &mut s.check }) += if leaves[i] { v.size } else { 0 };
            entries.extend(v.ids.iter().enumerate().map(|(k, &n)| (n, if k == 0 { v.size } else { 0 }, Is { color, spare })));
        }
    }
    s.take(tree, entries);
    s
}

fn of_copies(tree: &Tree, look: &Look, colors: CopyColors, list: &Copies) -> Said {
    let (mut s, mut entries) = (Said::default(), Vec::new());
    let (spares, one_stays) = (spare_copy(look), stays(look));
    for (k, (i, g)) in list.groups().enumerate() {
        let (going, numbered) = (list.leaves(i), colors == CopyColors::Each && k < GROUPS.len());
        if numbered {
            s.numbers.push(i);
        }
        for x in &g.files {
            let spare = going.contains(&x.node);
            let color = match colors {
                CopyColors::Each => group_color(look, k),
                _ if spare => spares,
                _ => one_stays,
            };
            *(if list.is_going(x) { &mut s.going } else { &mut s.spare }) += if spare { g.size } else { 0 };
            entries.extend(x.nodes().map(|n| (n, if n == x.node { g.size } else { 0 }, Is { color, spare })));
            if numbered {
                x.nodes().for_each(|n| _ = s.marks.insert((n, false), k));
            }
        }
    }
    s.take(tree, entries);
    s
}

/// 1 to 8 in a circle.
pub fn number(k: usize) -> String {
    char::from_u32(0x2460 + k as u32).unwrap_or(' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    #[test]
    fn words_are_read_on_every_colour() {
        let light = |c: Hsla| {
            let (l, c) = (|v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }, Rgba::from(c));
            0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
        };
        let mut bad = Vec::new();
        for dark in [true, false] {
            let look = Look::plain(dark);
            let all = AGE.iter().chain(&GROUPS).chain(&[NO_DATE, STAYS, CHECK, OTHERS]).map(|&c| on(&look, c));
            for c in all.chain((0..=20).map(|i| both_color(&look, i as f32 / 20.))).chain([check(&look, true)]) {
                let ink = crate::paint::ink_from(c, 0.19);
                let (a, b) = (light(mix(c, hsla(0., 0., ink.l, 1.), ink.a)), light(c));
                let far = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                if far < 4. {
                    bad.push(format!("{dark} {} {far:.2}", crate::look::hex(c)));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }
}
