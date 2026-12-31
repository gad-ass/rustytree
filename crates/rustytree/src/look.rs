//! rustyfiles' look: `look.json`, which it writes for its add-ons (docs/addons.md there). Without it the window follows Windows.

use std::path::PathBuf;
use std::time::SystemTime;

use gpui::{Hsla, WindowBackgroundAppearance, hsla};

#[derive(Clone, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub language: String,
    pub font: Option<String>,
    /// Text size, 1 is the usual one.
    pub text: f32,
    pub material: WindowBackgroundAppearance,
    /// HyperGlass' frost, tint, refraction and saturation, when it is the material. `material` is then what stands in for it.
    pub glass: Option<[f32; 4]>,
    pub window: Hsla,
    pub content: Hsla,
    pub card: Hsla,
    pub ink: Hsla,
    pub ink2: Hsla,
    pub ink3: Hsla,
    pub border: Hsla,
    pub divider: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub selection: Hsla,
    pub danger: Hsla,
}

/// `#RRGGBB` or `#RRGGBBAA`.
pub fn color(s: &str) -> Option<Hsla> {
    let h = s.strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    let v = match h.len() {
        6 => v << 8 | 0xFF,
        8 => v,
        _ => return None,
    };
    Some(gpui::rgba(v).into())
}

impl Look {
    /// A sign that something is to be looked at.
    pub fn caution(&self) -> Hsla {
        gpui::rgb(if self.dark { 0xf2c661 } else { 0x9d5d00 }).into()
    }
}

/// A panel's ground when the look's card lets something through.
pub fn opaque(l: &Look) -> Hsla {
    Look::plain(l.dark).card.blend(l.card)
}

#[cfg(test)]
pub fn hex(c: Hsla) -> String {
    let c = gpui::Rgba::from(c);
    let b = |v: f32| (v * 255.).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

impl Look {
    /// The colours rustyfiles has before anybody changed one.
    pub fn plain(dark: bool) -> Look {
        let c = |s: &str| color(s).unwrap_or_default();
        let w = |a: f32| hsla(0., 0., if dark { 1. } else { 0. }, a);
        Look {
            dark,
            language: String::new(),
            font: None,
            text: 1.,
            material: WindowBackgroundAppearance::Opaque,
            glass: None,
            window: c(if dark { "#202020" } else { "#F3F3F3" }),
            content: c(if dark { "#171717" } else { "#FBFBFB" }),
            card: c(if dark { "#2C2C2C" } else { "#FFFFFF" }),
            ink: w(if dark { 0.94 } else { 0.9 }),
            ink2: w(if dark { 0.7 } else { 0.62 }),
            ink3: w(if dark { 0.46 } else { 0.45 }),
            border: w(0.08),
            divider: w(0.07),
            accent: c("#F38064"),
            on_accent: hsla(0., 0., 0., 0.9),
            hover: w(if dark { 0.06 } else { 0.04 }),
            pressed: w(if dark { 0.1 } else { 0.07 }),
            selection: w(if dark { 0.09 } else { 0.06 }),
            danger: c(if dark { "#FF99A4" } else { "#C42B1C" }),
        }
    }

    pub fn parse(text: &str) -> Option<Look> {
        Self::parse_for_surface(text, crate::page::embedded())
    }

    fn parse_for_surface(text: &str, embedded: bool) -> Option<Look> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("");
        let theme = s("theme");
        if theme.is_empty() {
            return None;
        }
        let mut l = Look::plain(theme != "light");
        l.language = s("language").to_string();
        l.font = Some(s("font").to_string()).filter(|f| !f.is_empty());
        l.text = v.get("text_percent").and_then(|x| x.as_f64()).map_or(1., |p| (p as f32 / 100.).clamp(0.7, 1.6));
        // (Acrylic is also what rustyfiles falls back to where the glass cannot be drawn)
        l.material = match (theme, s("material")) {
            // The page has no backdrop of its own. Use the same solid ground
            // as an opaque window, both here and when the host changes theme.
            _ if embedded => WindowBackgroundAppearance::Opaque,
            ("black", _) => WindowBackgroundAppearance::Opaque,
            (_, "mica") => WindowBackgroundAppearance::MicaBackdrop,
            (_, "mica_alt") => WindowBackgroundAppearance::MicaAltBackdrop,
            (_, "acrylic" | "glass") => WindowBackgroundAppearance::Blurred,
            _ => WindowBackgroundAppearance::Opaque,
        };
        if (s("material"), l.material) == ("glass", WindowBackgroundAppearance::Blurred) {
            let n = |k: &str| v.get("glass").and_then(|g| g.get(k)).and_then(|x| x.as_f64()).map_or(f32::NAN, |x| x as f32);
            l.glass = Some(["frost", "tint", "refraction", "saturation"].map(n));
        }
        let named = |k: &str| v.get("colors")?.get(k)?.as_str().and_then(color);
        for (k, slot) in [
            ("window", &mut l.window),
            ("content", &mut l.content),
            ("card", &mut l.card),
            ("text", &mut l.ink),
            ("text_secondary", &mut l.ink2),
            ("text_tertiary", &mut l.ink3),
            ("border", &mut l.border),
            ("divider", &mut l.divider),
            ("accent", &mut l.accent),
            ("accent_text", &mut l.on_accent),
            ("hover", &mut l.hover),
            ("pressed", &mut l.pressed),
            ("selection", &mut l.selection),
            ("danger", &mut l.danger),
        ] {
            if let Some(c) = named(k) {
                *slot = c;
            }
        }
        if let Some(c) = color(s("accent")) {
            l.accent = c;
        }
        if l.material == WindowBackgroundAppearance::Opaque {
            // nothing lies behind the window: what was meant to be seen through is laid over a plain ground
            let ground = if theme == "black" { hsla(0., 0., 0., 1.) } else { Look::plain(l.dark).window };
            l.window = ground.blend(l.window);
            l.content = l.window.blend(l.content);
        }
        Some(l)
    }
}

/// Where the file is: named by rustyfiles when it starts us, else two folders above ours.
pub fn file() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RUSTYFILES_LOOK") {
        return Some(p.into());
    }
    let p = std::env::current_exe().ok()?.ancestors().nth(3)?.join("look.json");
    p.exists().then_some(p)
}

pub fn changed(file: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_colours_use_the_matching_solid_ground_without_changing_standalone_windows() {
        for (theme, window, content) in [
            ("dark", "#20202066", "#14141473"),
            ("light", "#F3F3F366", "#FFFFFF73"),
            ("black", "#00000066", "#00000073"),
        ] {
            let file = |material| serde_json::json!({
                "theme": theme, "material": material, "accent": "#9EABAE",
                "colors": { "window": window, "content": content }
            }).to_string();
            let solid = Look::parse_for_surface(&file("solid"), false).unwrap();
            for material in ["mica", "mica_alt", "acrylic", "glass", "solid"] {
                let page = Look::parse_for_surface(&file(material), true).unwrap();
                assert!(page == solid && page.glass.is_none());
                assert_eq!((page.window.a, page.content.a), (1., 1.));
                assert_eq!(hex(page.window), &window[..7]);
                assert_eq!(hex(page.accent), "#9EABAE");
                if theme != "black" && material != "solid" {
                    let standalone = Look::parse_for_surface(&file(material), false).unwrap();
                    assert!(standalone.window.a < 1. && standalone.content.a < 1.);
                    assert_eq!(standalone.glass.is_some(), material == "glass");
                }
            }
        }
    }

    #[test]
    fn the_file_is_read_and_what_is_missing_keeps_its_colour() {
        let l = Look::parse(r##"{"version":1,"theme":"dark","language":"pl","accent":"#29F7FF","font":"Inter","text_percent":112,"material":"mica","new":{},"colors":{"card":"#101112","hover":"#FFFFFF0F","text":"nonsense"}}"##).unwrap();
        assert!(l.dark && l.language == "pl" && l.font.as_deref() == Some("Inter") && (l.text - 1.12).abs() < 1e-3);
        assert_eq!((hex(l.accent), hex(l.card)), ("#29F7FF".into(), "#101112".into()));
        assert!((l.hover.a - 15. / 255.).abs() < 1e-3);
        assert!(l.ink == Look::plain(true).ink && l.material == WindowBackgroundAppearance::MicaBackdrop);
        assert!(Look::parse("half a fi").is_none() && Look::parse("{}").is_none());
        // nothing shines through a solid window
        let g = Look::parse(r##"{"theme":"dark","material":"glass","glass":{"frost":10,"tint":20,"refraction":30,"surface":50}}"##).unwrap();
        assert!(g.glass.is_some_and(|v| v[..3] == [10., 20., 30.] && v[3].is_nan()) && l.glass.is_none());
        let s = Look::parse(r##"{"theme":"light","material":"solid","colors":{"window":"#20202066","content":"#14141473"}}"##).unwrap();
        assert!(!s.dark && s.window.a > 0.999 && s.content.a > 0.999);
    }
}
