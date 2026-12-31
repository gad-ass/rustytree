//! PROTOTYPES (nr 67 and 68), to choose from: the map coloured by age, and in "Clean up" by what could go. `RUSTYTREE_AGE` names the way
//! for the colour "Age" (A to D), `RUSTYTREE_SPARE` the one in "Clean up" (E to G). The words are here in English and Polish only.
//!
//! All ways end in one thing: a colour and perhaps some words for a tile, worked out once for a map and looked up while it is drawn.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Hsla, hsla};
use rustytree_scan::map::{Key, What};
use rustytree_scan::{NodeId, Tree, stats};

use crate::copies::Copies;
use crate::look::Look;
use crate::model::Model;
use crate::older::Older;
use crate::paint::{change_color, mix};

/// New to old. Blue at the one end and red at the other are told apart also by those who do not see red or green (checked), which is not
/// so of the colours for the size.
pub const AGE: [u32; 5] = [0x2A5F8F, 0x63A7B5, 0xE3CF7A, 0xE38A2F, 0xC92B2B];
const NO_DATE: u32 = 0x73737C;
/// What stays, and what somebody should look at first.
const STAYS: u32 = 0x33749C;
const CHECK: u32 = 0xB9A3D6;
/// For the groups of copies that free the most; each has its number too.
pub const GROUPS: [u32; 8] = [0x3D72E8, 0xE6B422, 0xE4513D, 0x14AE9B, 0xA05CE0, 0x9CB82B, 0xEE8A26, 0xDD4A94];
const OTHERS: u32 = 0x9A8F7A;
/// Asleep: nothing changed for so many days.
pub const ASLEEP: u32 = 182;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// A colour for each age.
    Scale,
    /// Old and large at once.
    Both,
    /// Whole folders by their newest file.
    Asleep,
    /// All that is older than something, and the rest grey.
    From,
    /// What stays, and the others the redder the older.
    Distance,
    /// Each group its own colour.
    Groups,
    /// Only what could go.
    Spare,
}

fn way(name: &str) -> Option<Way> {
    Some(match std::env::var(name).ok()?.as_str() {
        "A" => Way::Scale,
        "B" => Way::Both,
        "C" => Way::Asleep,
        "D" => Way::From,
        "E" => Way::Distance,
        "F" => Way::Groups,
        "G" => Way::Spare,
        _ => return None,
    })
}

pub fn age_way() -> Way {
    way("RUSTYTREE_AGE").unwrap_or(Way::Scale)
}

pub fn spare_way() -> Option<Way> {
    way("RUSTYTREE_SPARE")
}

/// (a prototype has no texts in the 49 files)
pub fn two(en: &'static str, pl: &'static str) -> &'static str {
    if crate::lang::now().code == "pl-PL" { pl } else { en }
}

pub fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

/// How old, in the shortest words.
pub fn age_words(mtime: u32, now: u32) -> String {
    if !stats::is_likely(mtime, now) {
        return two("no date", "bez daty").into();
    }
    let days = now.saturating_sub(mtime) / 86_400;
    match days {
        0 => two("today", "dziś").into(),
        1 => two("1 day", "1 dzień").into(),
        2..=30 => format!("{days} {}", two("days", "dni")),
        31..=729 => format!("{} {}", (days as f32 / 30.44).round(), two("mo", "mies.")),
        _ => {
            let y = days / 365;
            format!("{y} {}", two("yrs", if y < 5 { "lata" } else { "lat" }))
        }
    }
}

/// What a model says of ages, worked out off the interface thread.
#[derive(Default)]
pub struct Ages {
    pub now: u32,
    /// By age, see [`stats::age`].
    pub sums: [u64; 6],
    /// The newest file of each folder.
    pub newest: HashMap<NodeId, u32>,
    pub asleep: HashMap<NodeId, u32>,
}

/// The colours of one map.
#[derive(Default)]
pub struct Shade {
    pub tiles: HashMap<Key, Hsla>,
    /// Of folders with something to say: the line around them and the ground of their name.
    pub folders: HashMap<NodeId, Hsla>,
    pub calm: Hsla,
    /// Beside the size.
    pub words: HashMap<Key, String>,
    /// The number of a group of copies on its tiles: in front of the size, and in the middle of a tile without words.
    pub marks: HashMap<Key, usize>,
    /// The same colours in the list, by what a line is about.
    pub lines: HashMap<NodeId, Hsla>,
    /// Groups of copies that have a number.
    pub numbers: Vec<usize>,
    pub spare: u64,
    pub check: u64,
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

pub fn check(look: &Look) -> Hsla {
    on(look, CHECK)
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

/// By age. `from`: only what is of this age or older has its colour.
pub fn of_ages(tree: &Tree, m: &Model, look: &Look, way: Way, from: usize) -> Shade {
    let mut s = Shade { calm: change_color(look, None), ..Default::default() };
    let Some(a) = &m.ages else { return s };
    for t in &m.tiles {
        let roomy = t.rect.w > 90. && t.rect.h > 18.;
        if way == Way::Asleep {
            if !matches!(t.what, What::Rest { .. }) && let Some(&at) = a.asleep.get(&t.node) {
                s.folders.insert(t.node, age_color(look, stats::age(at, a.now)));
                if roomy {
                    s.words.insert(t.key(), format!("{} {}", two("asleep for", "śpi od"), age_words(at, a.now)));
                }
            }
            if !matches!(t.what, What::Folder { .. }) {
                let at = std::iter::successors(Some(t.node), |&n| tree.parent(n)).find_map(|n| a.asleep.get(&n));
                s.tiles.insert(t.key(), at.map_or(s.calm, |&at| age_color(look, stats::age(at, a.now))));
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
        let mtime = if tree.is_dir(node) { a.newest.get(&node).copied().unwrap_or(0) } else { total.mtime };
        let age = stats::age(mtime, a.now);
        let c = match way {
            // (the size as on the colours for the size: by the others on this map)
            Way::Both => both_color(look, (how_old(mtime, a.now) * m.scale.at(if tree.is_dir(node) { total.largest } else { total.size })).sqrt()),
            _ if age < from || from > 0 && age == 5 => s.calm,
            _ => age_color(look, age),
        };
        s.tiles.insert(t.key(), if matches!(t.what, What::Rest { .. }) { mix(s.calm, c, 0.75) } else { c });
        if roomy && t.what == What::Leaf {
            s.words.insert(t.key(), age_words(mtime, a.now));
        }
    }
    s
}

/// What an entry is in "Clean up": its colour, and whether it could go.
#[derive(Clone, Copy)]
struct Is {
    color: Hsla,
    spare: bool,
}

/// Puts the colours of entries on the tiles they are seen in, and says in every folder what could go in it.
fn lay(tree: &Tree, m: &Model, look: &Look, way: Way, of: &HashMap<NodeId, Is>, sizes: &[(NodeId, u64)], view: NodeId, s: &mut Shade) {
    let piles = m.totals.piles();
    let up = |n: NodeId| std::iter::successors(Some(n), |&n| piles.around(tree, n).or_else(|| tree.parent(n)));
    let own: HashMap<Key, bool> = m.tiles.iter().map(|t| (t.key(), matches!(t.what, What::Folder { .. }))).collect();
    for t in m.tiles.iter().filter(|t| !matches!(t.what, What::Folder { .. })) {
        if let Some(i) = up(t.node).find_map(|n| of.get(&n)) {
            s.tiles.insert(t.key(), i.color);
        }
    }
    // (in the tile of something larger, a folder too small to open or the small files: as strong as its part of that)
    let (mut held, mut around) = (HashMap::<Key, (u64, Is)>::new(), HashMap::<NodeId, u64>::new());
    for &(n, size) in sizes {
        let Some(is) = of.get(&n) else { continue };
        let at = up(n).take_while(|&f| f != view).find_map(|f| [Some((f, false)), tree.parent(f).map(|p| (p, true))].into_iter().flatten().find(|k| own.contains_key(k)));
        if let Some(k) = at.filter(|k| own.get(k) == Some(&false) && !s.tiles.contains_key(k)) {
            // (what could go in it, if anything, and not what stays beside that)
            let at = held.entry(k).or_insert((0, *is));
            if is.spare && !at.1.spare {
                *at = (0, *is);
            }
            if is.spare == at.1.spare {
                at.0 += size;
            }
        }
        if is.spare {
            let mut f = tree.parent(n);
            while let Some(p) = f {
                *around.entry(p).or_default() += size;
                f = if p == view { None } else { tree.parent(p) };
            }
        }
    }
    for (k, (size, Is { color: c, .. })) in held {
        let whole = m.totals.seen(tree, k.0).size;
        s.tiles.insert(k, mix(s.calm, c, (0.35 + 0.65 * size as f32 / whole.max(1) as f32).min(1.)));
    }
    if way != Way::Spare {
        return;
    }
    for t in m.tiles.iter().filter(|t| matches!(t.what, What::Folder { .. })) {
        // (inside a version that goes as a whole the folder around it says it already)
        if let Some(&size) = around.get(&t.node).filter(|_| !up(t.node).any(|n| of.contains_key(&n))) {
            s.folders.insert(t.node, on(look, AGE[3]));
            if t.rect.w > 90. {
                s.words.insert(t.key(), format!("↓ {}", crate::text::size(size)));
            }
        }
    }
}

pub fn of_older(tree: &Tree, m: &Model, look: &Look, way: Way, older: &Older, keep: usize, view: NodeId) -> Shade {
    let mut s = Shade { calm: change_color(look, None), ..Default::default() };
    let (mut of, mut sizes) = (HashMap::new(), Vec::new());
    for g in older.listed().filter_map(|g| older.group(g)) {
        let from = g.versions.len() - g.older(keep).len();
        for (i, v) in g.versions.iter().enumerate() {
            let (spare, only) = (i >= from && !g.is_doubtful(), way == Way::Spare);
            let color = match i {
                // (nothing that somebody has to look at first is red)
                _ if g.is_doubtful() => if only { mix(s.calm, check(look), 0.55) } else { check(look) },
                i if i < from => if only { s.calm } else { stays(look) },
                _ if only => on(look, AGE[3]),
                i => on(look, AGE[(2 + i - from).min(4)]),
            };
            if spare { s.spare += v.size } else if i >= from { s.check += v.size }
            v.ids.iter().for_each(|&n| _ = of.insert(n, Is { color, spare }));
            if let Some(&n) = v.ids.first() {
                sizes.push((n, v.size));
                s.lines.insert(n, color);
            }
        }
    }
    lay(tree, m, look, way, &of, &sizes, view, &mut s);
    s
}

pub fn of_copies(tree: &Tree, m: &Model, look: &Look, way: Way, copies: &Copies, view: NodeId) -> Shade {
    let mut s = Shade { calm: change_color(look, None), ..Default::default() };
    let (mut of, mut sizes) = (HashMap::new(), Vec::new());
    for (k, (i, g)) in copies.groups().enumerate() {
        let going = copies.spare_in(i);
        if way == Way::Groups && k < GROUPS.len() {
            s.numbers.push(i);
        }
        for c in &g.files {
            let spare = going.contains(&c.node);
            let color = match way {
                Way::Groups => group_color(look, k),
                _ if spare => on(look, AGE[3]),
                Way::Spare => s.calm,
                _ => stays(look),
            };
            s.spare += if spare { g.size } else { 0 };
            c.nodes().for_each(|n| _ = of.insert(n, Is { color, spare }));
            sizes.push((c.node, g.size));
            s.lines.insert(c.node, color);
            if way == Way::Groups && k < GROUPS.len() {
                c.nodes().for_each(|n| _ = s.marks.insert((n, false), k));
            }
        }
    }
    lay(tree, m, look, way, &of, &sizes, view, &mut s);
    s
}

/// 1 to 8 in a circle.
pub fn number(k: usize) -> String {
    char::from_u32(0x2460 + k as u32).unwrap_or(' ').to_string()
}

/// With `RUSTYTREE_TIMES` set: how long it took.
pub fn note(what: &str, begun: std::time::Instant, tiles: usize) {
    if std::env::var_os("RUSTYTREE_TIMES").is_some() {
        eprintln!("shade {what} {:.3} ms, {tiles} tiles ok", begun.elapsed().as_secs_f64() * 1000.);
    }
}

/// What the colours were worked out from: another one of these and they are again.
pub struct Kept {
    pub model: Rc<Model>,
    pub from: (Way, usize, bool, usize, usize),
    pub shade: Rc<Shade>,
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
            for c in all.chain((0..=20).map(|i| both_color(&look, i as f32 / 20.))) {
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
