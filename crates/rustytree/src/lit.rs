//! What is lit on the map: what the pointer means, what is chosen, and what belongs to that. Each tile has one frame and no more, exactly on
//! its own edges. One that is too small for a frame is lit itself, in its own colour.

use gpui::{Bounds, BorderStyle, Hsla, PaintQuad, Pixels, Point, Window, hsla, px, quad};
use rustytree_scan::map::Rect;

use crate::paint::mix;

/// A tile as short as this, or shorter, has no frame: it is lit.
const LIT: f32 = 8.;
/// From here on it has the frame alone. In between there is some of both, so that two neighbours never look like two different things.
const FRAMED: f32 = 12.;
/// Room for a dark line inside the frame. With it the frame is seen on a tile of its own colour too.
const DOUBLE: f32 = 16.;
/// How far a lit tile is from its own colour towards white on the dark ground, and towards black on the light one.
const LIGHTER: f32 = 0.45;
const DARKER: f32 = 0.38;
/// White or black laid over a large tile with a frame, when it is to be seen as a whole.
const WASH: f32 = 0.14;

/// The colour of a tile when it is lit: the same one, lighter on the dark ground and darker on the light one. (A veil of white or black alone
/// would make a grey of it.)
fn strong(own: Hsla, dark: bool) -> Hsla {
    Hsla { s: (own.s * 1.35).min(1.), l: if dark { own.l + (1. - own.l) * LIGHTER } else { own.l * (1. - DARKER) }, ..own }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Of the frame.
    pub color: Hsla,
    /// How wide that is where there is room. One pixel for what only belongs to something else.
    pub wide: f32,
    /// The tile itself is a little lighter too.
    pub wash: bool,
}

impl Light {
    /// How much of the frame there is on a tile with this short side, and how wide it is.
    fn frame(&self, short: f32) -> (f32, f32) {
        (((short - LIT) / (FRAMED - LIT)).clamp(0., 1.), if short < FRAMED { 1. } else { self.wide })
    }

    /// What is laid over a tile of the colour `own`. (With the whole frame it lets through what is written on the tile, or lies in it.)
    fn ground(&self, own: Hsla, short: f32, dark: bool) -> Hsla {
        let veil = hsla(0., 0., if dark { 1. } else { 0. }, if self.wash { WASH } else { 0. });
        let left = 1. - self.frame(short).0;
        if left <= 0. {
            return veil;
        }
        mix(mix(own, hsla(0., 0., veil.l, 1.), veil.a), strong(own, dark), left * if self.wide < 2. && !self.wash { 0.6 } else { 1. })
    }

    /// What is drawn over the tile that lies at `at`, all of it inside. (The edges of `at` are on whole pixels of the screen.)
    fn quads(&self, at: Bounds<Pixels>, own: Hsla, short: f32, round: f32, scale: f32, dark: bool) -> [Option<PaintQuad>; 2] {
        let (frame, wide) = self.frame(short);
        let wide = (wide * scale).round().max(1.) / scale;
        let inner = (frame >= 1. && self.wide >= 2. && short >= DOUBLE).then(|| {
            quad(at.inset(px(wide)), px((round - wide).max(0.)), hsla(0., 0., 0., 0.), px(1. / scale), hsla(0., 0., 0., 0.75), BorderStyle::Solid)
        });
        [Some(quad(at, px(round), self.ground(own, short, dark), px(if frame > 0. { wide } else { 0. }), self.color.opacity(frame), BorderStyle::Solid)), inner]
    }

    /// Lights the tile of the colour `own` that lies at `r` in the map, which begins at `origin`.
    pub fn paint(&self, origin: Point<Pixels>, r: &Rect, own: Hsla, round: f32, dark: bool, window: &mut Window) {
        // (the same edges as those of the tile: a pixel beside them it would lie on the neighbour)
        let whole = crate::paint::bounds(origin, r);
        let corner = |x: Pixels, y: Pixels| gpui::point(window.pixel_snap(x), window.pixel_snap(y));
        let at = Bounds::from_corners(corner(whole.left(), whole.top()), corner(whole.right(), whole.bottom()));
        let short = r.w.min(r.h);
        for q in self.quads(at, own, short, round.min(r.w * 0.13).min(r.h * 0.13), window.scale_factor(), dark).into_iter().flatten() {
            window.paint_quad(q);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    const WHITE: Hsla = Hsla { h: 0., s: 0., l: 1., a: 0.95 };
    const GREEN: Hsla = Hsla { h: 0.35, s: 0.3, l: 0.4, a: 1. };

    #[test]
    fn a_tile_has_one_frame_on_its_own_edges_however_small_it_is() {
        for scale in [1., 1.25, 1.5, 2.] {
            for device in 1..120 {
                let short = device as f32 / scale;
                let at = Bounds::new(point(px(40.), px(20.)), size(px(short), px(short * 3.)));
                for (wide, wash) in [(1., false), (2., false), (2., true), (3., false)] {
                    let [whole, inner] = Light { color: WHITE, wide, wash }.quads(at, GREEN, short, 2., scale, true);
                    let whole = whole.unwrap();
                    assert_eq!(whole.bounds, at, "{short} at {scale}: neither larger than the tile nor around it");
                    let line = f32::from(whole.border_widths.left);
                    assert!((line * scale - (line * scale).round()).abs() < 1e-3, "{short} at {scale}: whole pixels");
                    assert!(short <= LIT || line * 2. < short, "{short} at {scale}: something of the tile is seen in it");
                    // the dark line lies right inside the other, where there is room for both
                    assert_eq!(inner.is_some(), short >= DOUBLE && wide >= 2., "{short} at {scale}");
                    assert!(inner.is_none_or(|q| q.bounds == at.inset(px(line))));
                }
            }
        }
    }

    #[test]
    fn one_too_small_for_a_frame_is_lit_in_its_own_colour_and_nothing_jumps_on_the_way() {
        let l = Light { color: WHITE, wide: 2., wash: false };
        let near = |a: Hsla, b: Hsla, d: f32| (a.h - b.h).abs() <= 0.01 && (a.s - b.s).abs() <= d && (a.l - b.l).abs() <= d && a.a == b.a;
        for dark in [true, false] {
            for own in [GREEN, Hsla { s: 0., l: 0.2, ..GREEN }, Hsla { h: 0.13, s: 0.8, l: 0.52, a: 1. }, Hsla { h: 0.98, s: 0.63, l: 0.42, a: 1. }] {
                let small = l.ground(own, 3., dark);
                assert!(near(small, strong(own, dark), 0.01) && (small.h - own.h).abs() < 0.01 || own.s == 0., "{own:?} {small:?}");
                assert!(if dark { small.l > own.l + 0.2 } else { small.l < own.l - 0.07 }, "{own:?} {small:?}");
                assert_eq!((l.frame(LIT).0, l.ground(own, LIT, dark)), (0., small));
                // what only belongs to what is chosen is less lit than that
                assert!((Light { wide: 1., ..l }.ground(own, 3., dark).l - own.l).abs() < (small.l - own.l).abs());
                // (two that differ by half a pixel look nearly alike, also where the frame begins to be whole)
                for i in 0..22 {
                    let (a, b) = (i as f32 / 2., i as f32 / 2. + 0.5);
                    assert!(near(l.ground(own, a, dark), l.ground(own, b, dark), 0.12) || own.s == 0., "{a}");
                    assert!((l.frame(a).0 - l.frame(b).0).abs() <= 0.13);
                }
                assert!(near(l.ground(own, FRAMED - 0.01, dark), own, 0.01) || own.s == 0.);
            }
        }
        assert_eq!((l.frame(FRAMED), l.ground(GREEN, FRAMED, true).a), ((1., 2.), 0.));
        assert_eq!((Light { wash: true, ..l }).ground(GREEN, 200., true).a, WASH);
    }
}
