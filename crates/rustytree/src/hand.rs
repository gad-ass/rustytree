//! Which of the two somebody uses: the keyboard, or the pointer. The one used last says what is lit in the lists, in the tree and on the map.

use gpui::{Pixels, Point, px};

/// A hand on the keys, or the table under the mouse, moves the pointer a little: that is nobody pointing at something.
const REST: Pixels = px(4.);

#[derive(Default)]
pub struct Hand {
    keys: bool,
    /// Where the pointer is, and where it was at the last key.
    at: Point<Pixels>,
    from: Point<Pixels>,
}

impl Hand {
    /// A key that chooses something.
    pub fn types(&mut self) {
        (self.keys, self.from) = (true, self.at);
    }

    /// The pointer is there now. True when it takes over from the keys with that.
    pub fn moves(&mut self, to: Point<Pixels>) -> bool {
        self.at = to;
        let far = (to.x - self.from.x).abs() > REST || (to.y - self.from.y).abs() > REST;
        far && self.presses()
    }

    /// A press is always meant. True when it takes over from the keys.
    pub fn presses(&mut self) -> bool {
        std::mem::take(&mut self.keys)
    }

    pub fn by_keys(&self) -> bool {
        self.keys
    }

    pub fn at(&self) -> Point<Pixels> {
        self.at
    }

    /// What is under the pointer, as long as that one is used.
    pub fn points<T>(&self, under: Option<T>) -> Option<T> {
        under.filter(|_| !self.keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn the_one_used_last_says_what_is_lit() {
        let mut h = Hand::default();
        let at = |x: f32, y: f32| point(px(x), px(y));
        assert!(!h.moves(at(100., 200.)), "nobody used the keys");
        assert_eq!(h.points(Some(7)), Some(7));
        h.types();
        // a list goes by under a pointer that rests, or only trembles: what an arrow chose stays
        for (x, y) in [(100., 200.), (101., 199.), (104., 196.), (100., 200.)] {
            assert!(!h.moves(at(x, y)));
            assert_eq!((h.points(Some(7)), h.by_keys()), (None, true), "{x} {y}");
        }
        // (and each key counts from where the pointer is by then)
        h.moves(at(103., 200.));
        h.types();
        assert!(!h.moves(at(107., 200.)));
        // moved, it is the pointer's turn, and that is said once
        assert!(h.moves(at(108., 200.)));
        assert!(!h.moves(at(120., 200.)));
        assert_eq!(h.points(Some(7)), Some(7));
        // a press where it stands counts at once
        h.types();
        assert!(h.presses() && !h.presses());
        assert_eq!(h.points(Some(7)), Some(7));
    }
}
