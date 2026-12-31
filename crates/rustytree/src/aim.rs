//! With Space held the preview goes along with the pointer. But the pointer may also be on its way INTO the preview, to its timeline or its
//! page, and then what it passes over must not take the place of the file shown.
//!
//! HOW: as menus do it that keep a submenu open while the pointer goes there across other lines. While it moves towards the preview nothing
//! changes. It does once the pointer stands still on something else, or goes elsewhere.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::beside::Box;

/// So long it has to be on a thing. (Not all that a quick move passes over is shown.)
const REST: Duration = Duration::from_millis(150);
/// Where it goes is told from the way it went in this time. No way, and it stands still.
const LOOK_BACK: Duration = Duration::from_millis(80);
/// Less than this is no way: a hand is never quite still.
const STILL: f32 = 4.;

/// How far a place is from it; 0 inside.
fn off((x, y): (i32, i32), b: &Box) -> f32 {
    let out = |v: i32, low: i32, long: i32| (low - v).max(v - low - long).max(0) as f32;
    out(x, b.x, b.w).hypot(out(y, b.y, b.h))
}

/// Whether the way from `from` to `to` leads to `goal`: straight on it comes there, or it brings the pointer nearer by a good part of its
/// length. (A hand goes in an arc, and mostly to the lower edge, where the timeline is.)
fn heads_for(from: (i32, i32), to: (i32, i32), goal: &Box) -> bool {
    let (dx, dy) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
    // (the part of the way ahead that lies between the two edges, for each direction: straight on is inside where both do)
    let between = |v: i32, d: f32, low: i32, long: i32| {
        let (a, b) = ((low - v) as f32 / d, (low + long - v) as f32 / d);
        if d == 0. { if v >= low && v <= low + long { (0., f32::INFINITY) } else { (1., 0.) } } else { (a.min(b), a.max(b)) }
    };
    let (a, b) = (between(to.0, dx, goal.x, goal.w), between(to.1, dy, goal.y, goal.h));
    (dx, dy) != (0., 0.) && (a.0.max(b.0).max(0.) <= a.1.min(b.1) || off(from, goal) - off(to, goal) >= 0.4 * dx.hypot(dy))
}

/// What the pointer is doing while Space is held.
pub struct Aim<T> {
    pointed: Option<T>,
    /// It has been on something else than at the start.
    moved_on: bool,
    /// Since when it is on this, and not in the preview.
    since: Instant,
    /// When it last went towards the preview.
    aimed: Option<Instant>,
    way: VecDeque<((i32, i32), Instant)>,
}

/// What follows from it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Means<T> {
    /// The preview stays as it is.
    Nothing,
    /// It is to show this.
    Show(T),
}

impl<T: PartialEq + Copy> Aim<T> {
    pub fn new(pointed: Option<T>, now: Instant) -> Aim<T> {
        Aim { pointed, moved_on: false, since: now, aimed: None, way: VecDeque::new() }
    }

    /// Asked again and again.
    pub fn means(&mut self, now: Instant, at: (i32, i32), pointed: Option<T>, previews: &[Box], scale: f32) -> Means<T> {
        self.way.push_back((at, now));
        while self.way.get(1).is_some_and(|w| now - w.1 >= LOOK_BACK) {
            self.way.pop_front();
        }
        if pointed != self.pointed {
            (self.pointed, self.moved_on, self.since) = (pointed, true, now);
        }
        if previews.iter().any(|p| p.has(at)) {
            self.since = now;
            return Means::Nothing;
        }
        let from = self.way[0].0;
        let still = ((at.0 - from.0) as f32).hypot((at.1 - from.1) as f32) < STILL * scale;
        if !still && previews.iter().any(|p| heads_for(from, at, p)) {
            self.aimed = Some(now);
            return Means::Nothing;
        }
        // (one that goes there in an arc is not taken for one that has turned away; one that stands still has arrived)
        let since = if still { self.since } else { self.aimed.map_or(self.since, |a| a.max(self.since)) };
        match pointed {
            Some(p) if self.moved_on && now - since >= REST => Means::Show(p),
            _ => Means::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREVIEW: Box = Box { x: 0, y: 200, w: 600, h: 400 };

    /// Goes along the points at so many pixels a second and stands at the end for a while. The things are 200 wide, with their number.
    /// What was shown, and after how many milliseconds.
    fn go(points: &[(i32, i32)], speed: f32, stands: u64, step: u64) -> Vec<(i32, u64)> {
        let start = Instant::now();
        let thing = |x: i32, y: i32| (!PREVIEW.has((x, y))).then_some(x.div_euclid(200) + 100 * y.div_euclid(200));
        let mut aim = Aim::new(thing(points[0].0, points[0].1), start);
        let (mut ms, mut shown) = (0, Vec::new());
        let mut ask = |ms: u64, x: i32, y: i32| {
            if let Means::Show(n) = aim.means(start + Duration::from_millis(ms), (x, y), thing(x, y), &[PREVIEW], 1.) {
                if shown.last().is_none_or(|l: &(i32, u64)| l.0 != n) {
                    shown.push((n, ms));
                }
            }
        };
        for p in points.windows(2) {
            let (dx, dy) = ((p[1].0 - p[0].0) as f32, (p[1].1 - p[0].1) as f32);
            let takes = (dx.hypot(dy) / speed * 1000.) as u64;
            for t in (0..takes).step_by(step as usize) {
                let part = t as f32 / takes as f32;
                ask(ms + t, p[0].0 + (dx * part) as i32, p[0].1 + (dy * part) as i32);
            }
            ms += takes;
        }
        let last = points[points.len() - 1];
        (0..stands).step_by(step as usize).for_each(|t| ask(ms + t, last.0, last.1));
        shown
    }

    #[test]
    fn on_the_way_to_the_preview_nothing_changes() {
        for step in [20, 40] {
            for speed in [150., 600., 3000.] {
                assert_eq!(go(&[(1500, 300), (300, 580)], speed, 500, step), [], "straight, {speed}");
                assert_eq!(go(&[(1500, 500), (1350, 700), (1100, 850), (700, 700), (400, 590)], speed, 500, step), [], "in an arc, {speed}");
            }
        }
    }

    #[test]
    fn elsewhere_it_changes_as_before() {
        let away = go(&[(700, 300), (1700, 300)], 500., 500, 20);
        assert!(away.len() >= 4, "also on the way: {away:?}");
        // (it stops 2000 ms after it began)
        let last = away[away.len() - 1];
        assert!(last.0 == 108 && last.1 <= 2160, "{away:?}");
    }

    #[test]
    fn who_stops_on_the_way_means_what_is_there() {
        let shown = go(&[(1700, 300), (1300, 300)], 1000., 400, 20);
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert!(shown[0].0 == 106 && (480..=560).contains(&shown[0].1), "{shown:?}");
    }

    #[test]
    fn who_turns_away_means_what_comes_then() {
        let shown = go(&[(1700, 300), (1300, 300), (1300, 1500)], 800., 300, 20);
        assert!(!shown.is_empty() && shown.iter().all(|s| s.1 > 600), "{shown:?}");
    }

    #[test]
    fn in_the_preview_nothing_changes() {
        let start = Instant::now();
        let mut aim = Aim::new(Some(1), start);
        for ms in (20..1000).step_by(20) {
            assert_eq!(aim.means(start + Duration::from_millis(ms), (300, 300), Some(2), &[PREVIEW], 1.), Means::Nothing, "whatever lies under it");
        }
    }

    #[test]
    fn the_way_is_told_from_its_direction() {
        let to = |from, to| heads_for(from, to, &PREVIEW);
        assert!(to((1000, 300), (990, 300)) && to((1000, 900), (990, 895)));
        assert!(!to((1000, 300), (1010, 300)) && !to((1000, 300), (1000, 320)) && !to((1000, 300), (1000, 300)));
        assert!(!to((1000, 700), (995, 730)), "past it");
        assert!(to((590, 100), (560, 180)), "to its far end");
        assert!(!to((900, 300), (897, 330)), "along beside it");
        assert!(to((300, 100), (300, 110)) && !to((300, 100), (300, 90)), "from above");
    }
}
