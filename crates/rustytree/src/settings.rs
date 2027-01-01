//! What the user chose, in `%APPDATA%\rustytree\settings.json` (`RUSTYTREE_CONFIG_DIR` names another folder, for tests).

use std::path::{Path, PathBuf};

use rustytree_scan::{Kind, Metric};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Paint {
    /// What a file is.
    Kind,
    /// How large it is among those on the map, green to red.
    Size,
    /// How long ago it was changed: see [`AgeColors`].
    Age,
    /// How much of its own folder it takes.
    Share,
    /// How deep it lies.
    Level,
}

/// The map by age.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum AgeColors {
    /// A colour for each age.
    #[default]
    Scale,
    /// Old and large at once.
    Both,
    /// Whole folders in which nothing changed for long.
    Asleep,
}

/// The map beside the older versions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum OlderColors {
    /// Only what could go.
    #[default]
    Spare,
    /// What stays, and the others the redder the older.
    Scale,
}

/// The map beside the duplicates.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum CopyColors {
    /// What stays, and what could go.
    #[default]
    Spare,
    /// Each file with its copies has its own colour.
    Each,
}

/// Which files of a folder are one tile on the map.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Small {
    /// Those too small to be hit with the pointer.
    #[default]
    Auto,
    /// Only those too small to be seen.
    Every,
    /// All that lie directly in it.
    One,
}

/// The smallest tile a file has of its own, on a side: what a target for a pointer needs at least (WCAG 2.2, 2.5.8). In the units of the
/// window, so it grows with the screen's scale.
const HIT: f32 = 24.;

impl Small {
    /// See [`rustytree_scan::map::Look::join`].
    pub fn join(self) -> f32 {
        match self {
            Small::Auto => HIT,
            Small::Every => 0.,
            Small::One => f32::INFINITY,
        }
    }
}

/// One that this version does not know is the usual one, and the other settings are kept.
fn known_paint<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Paint, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or(Settings::default().paint))
}

fn known<'de, D: serde::Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Column {
    Name,
    Share,
    Size,
    Disk,
    Files,
    Folders,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum By {
    Size,
    OnDisk,
    Files,
}

impl By {
    pub fn metric(self) -> Metric {
        match self {
            By::Size => Metric::Size,
            By::OnDisk => Metric::OnDisk,
            By::Files => Metric::Files,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tree_right: bool,
    /// The tree's part of the window, in every view; 0 until its edge is dragged.
    pub split: f32,
    /// The part of the space beside the tree that the list next to the map has, and the map's part of the height above a list; 0 until the
    /// edge is dragged.
    pub list_part: f32,
    pub map_part: f32,
    pub sort: Column,
    pub descending: bool,
    pub by: By,
    #[serde(deserialize_with = "known_paint")]
    pub paint: Paint,
    #[serde(deserialize_with = "known")]
    pub age_colors: AgeColors,
    #[serde(deserialize_with = "known")]
    pub older_colors: OlderColors,
    #[serde(deserialize_with = "known")]
    pub copy_colors: CopyColors,
    /// The map of "Clean up" has the colours of `paint`, and does not say what could go.
    pub tidy_as_map: bool,
    pub small_files: Small,
    /// The files alone, without the folders around them.
    pub flat: bool,
    pub names: bool,
    pub sizes: bool,
    pub shares: bool,
    pub counts: bool,
    pub full_paths: bool,
    /// Numbered files that belong together are one row and one tile.
    pub numbered: bool,
    /// A frame around the files that take 1% of the scan or more.
    pub mark: bool,
    /// The map moves to what it shows next (when Windows' own animations are on).
    pub motion: bool,
    pub round: f32,
    pub gaps: f32,
    pub depth: u8,
    pub share: bool,
    pub size: bool,
    pub disk: bool,
    pub files: bool,
    pub folders: bool,
    pub date: bool,
    /// By `Kind`'s number.
    pub colors: [String; 7],
    /// The smallest file looked at in the search for copies, in MB; 0 for every file.
    pub copies_from: u32,
    /// So many of the newest versions of a thing stay.
    pub keep_newest: u32,
    /// The list last looked at under "Clean up" was that of the duplicates.
    pub copies_last: bool,
    /// By rustyfiles' code; empty: as rustyfiles has it, else as Windows.
    pub language: String,
    /// Finished scans are kept for a while, to be compared with later ones.
    pub remember: bool,
    pub recent: Vec<PathBuf>,
    pub window: Option<[f32; 4]>,
    /// The question about the menu of folders was answered: it comes once.
    pub menu_asked: bool,
    /// Whether to look for newer versions: `None` until somebody said so, and then nothing is asked.
    #[serde(deserialize_with = "known")]
    pub updates: Option<bool>,
    /// The version that was started last.
    pub version: String,
    /// When this was chosen, in milliseconds since 1970: a slow write must not put it over something newer.
    pub at: u64,
}

/// Told apart also with the common kinds of colour blindness (checked).
pub const COLORS: [&str; 7] = ["#65656D", "#B02839", "#9E50AB", "#C67B02", "#6FAF7A", "#00A1D9", "#5665F9"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tree_right: false,
            split: 0.,
            list_part: 0.,
            map_part: 0.,
            sort: Column::Size,
            descending: true,
            by: By::Size,
            paint: Paint::Size,
            age_colors: AgeColors::Scale,
            older_colors: OlderColors::Spare,
            copy_colors: CopyColors::Spare,
            tidy_as_map: false,
            small_files: Small::Auto,
            flat: false,
            names: true,
            sizes: true,
            shares: false,
            counts: false,
            full_paths: false,
            numbered: true,
            mark: true,
            motion: true,
            round: 0.,
            gaps: 1.,
            depth: 12,
            share: true,
            size: true,
            disk: true,
            files: true,
            folders: true,
            date: true,
            colors: COLORS.map(String::from),
            copies_from: 1,
            keep_newest: 2,
            copies_last: false,
            language: String::new(),
            remember: true,
            recent: Vec::new(),
            window: None,
            menu_asked: false,
            updates: None,
            version: String::new(),
            at: 0,
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn file() -> Option<PathBuf> {
    let dir = match std::env::var_os("RUSTYTREE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("APPDATA")?).join("rustytree"),
    };
    Some(dir.join("settings.json"))
}

/// Whole or not at all: beside the old one, on the disk, and only then in its place.
pub fn write_whole(f: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    f.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    let new = f.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&new, f)
}

impl Settings {
    pub fn load() -> Settings {
        // (a window closed a moment ago may still be writing them; not waited for long, the file is whole at any time)
        let _turn = crate::win::Turn::take(500);
        file().and_then(|f| Settings::read(&f)).unwrap_or_default()
    }

    fn read(f: &Path) -> Option<Settings> {
        std::fs::read_to_string(f).ok().and_then(|t| Settings::parse(&t))
    }

    /// As they are now, to be written off the interface thread.
    pub fn chosen_now(&self) -> Settings {
        Settings { at: now(), ..self.clone() }
    }

    pub fn parse(text: &str) -> Option<Settings> {
        let mut s: Settings = serde_json::from_str(text).ok()?;
        // (up to 2612.28 the corners were 4 unless somebody chose, and the file does not say who did: what it says there is no choice)
        if s.round == 4. && !text.contains("\"copies_last\"") {
            s.round = Settings::default().round;
        }
        // (up to 2612.29 half the window was written down also when nobody had dragged the edge)
        if s.split <= 0. || s.split == 0.5 && text.contains("\"split_copies\"") {
            s.split = 0.;
        } else {
            s.split = s.split.clamp(0.1, 0.9);
        }
        for part in [&mut s.list_part, &mut s.map_part] {
            *part = if *part > 0. { part.clamp(0.1, 0.9) } else { 0. };
        }
        s.round = s.round.clamp(0., 12.);
        s.gaps = s.gaps.clamp(0., 3.);
        s.depth = s.depth.clamp(1, 40);
        s.keep_newest = s.keep_newest.clamp(1, 3);
        Some(s)
    }

    pub fn save(&self) {
        if let Some(f) = file() {
            let _ = self.write(&f);
        }
    }

    /// One at a time, over all windows of the program, and never over what was chosen later.
    fn write(&self, f: &Path) -> std::io::Result<()> {
        let Some(_turn) = crate::win::Turn::take(30_000) else { return Err(std::io::ErrorKind::TimedOut.into()) };
        // (a time that is still to come is a clock that was set back: that would hold for ever)
        if Settings::read(f).is_some_and(|there| there.at > self.at && there.at <= now()) {
            return Ok(());
        }
        write_whole(f, &serde_json::to_string_pretty(self)?)
    }

    pub fn color(&self, k: Kind) -> gpui::Hsla {
        let i = k as usize;
        crate::look::color(&self.colors[i]).or_else(|| crate::look::color(COLORS[i])).unwrap_or_default()
    }

    /// Whether the map shows the files alone. Counted by files each one weighs the same, and a map of equal tiles says nothing: the
    /// folders are shown then, and the choice waits for the other measures.
    pub fn files_alone(&self) -> bool {
        self.flat && self.by != By::Files
    }

    /// The choices of `other`. What is no choice stays: the folders scanned before, the window's place and how it is divided, and
    /// what the first questions were answered.
    pub fn choose_as(&mut self, other: Settings) {
        *self = Settings { recent: std::mem::take(&mut self.recent), split: self.split, list_part: self.list_part, map_part: self.map_part, window: self.window, menu_asked: self.menu_asked, updates: self.updates, version: std::mem::take(&mut self.version), ..other };
    }

    pub fn remember(&mut self, p: &std::path::Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_alone_waits_while_files_are_counted() {
        let mut s = Settings { flat: true, ..Default::default() };
        assert!(s.files_alone());
        s.by = By::Files;
        assert!(!s.files_alone());
        s.by = By::OnDisk;
        assert!(s.files_alone());
        s.flat = false;
        assert!(!s.files_alone());
    }

    #[test]
    fn a_new_window_shows_folders_coloured_by_size_and_a_saved_choice_stays() {
        let s = Settings::default();
        assert!(s.by == By::Size && s.paint == Paint::Size && !s.flat);
        // (somebody who saved nothing about the colours)
        assert_eq!(Settings::parse(r#"{"depth":7}"#).unwrap().paint, Paint::Size);
        // (all the choices are written down with the first save: a map that was coloured by depth stays so)
        assert_eq!(Settings::parse(r#"{"version":"2612.31.1","paint":"Level","depth":7}"#).unwrap().paint, Paint::Level);
        for p in [Paint::Kind, Paint::Size, Paint::Share, Paint::Level] {
            let text = serde_json::to_string_pretty(&Settings { paint: p, ..Default::default() }).unwrap();
            assert!(text.contains("\"paint\""));
            assert_eq!(Settings::parse(&text).unwrap().paint, p);
        }
        assert_eq!(Settings::parse(r#"{"paint":"Kind"}"#).unwrap().paint, Paint::Kind);
        let s = Settings::parse(r#"{"paint":"Moon","depth":7}"#).unwrap();
        assert_eq!((s.paint, s.depth, s.small_files), (Paint::Size, 7, Small::Auto));
        // (what a later version may add to a choice)
        let s = Settings::parse(r#"{"paint":"Age","age_colors":"Moon","older_colors":"Scale","copy_colors":7}"#).unwrap();
        assert_eq!((s.paint, s.age_colors, s.older_colors, s.copy_colors), (Paint::Age, AgeColors::Scale, OlderColors::Scale, CopyColors::Spare));
        // (the corners of a file from before are kept when they are not what they all were)
        assert_eq!([r#"{"round":4}"#, r#"{"round":7}"#, r#"{"round":4,"copies_last":false}"#].map(|t| Settings::parse(t).unwrap().round), [0., 7., 4.]);
    }

    #[test]
    fn choices_put_back_leave_the_window_and_the_folders_alone() {
        let mine = Settings { round: 3., paint: Paint::Kind, names: false, ..Default::default() };
        let mut s = mine.clone();
        s.choose_as(Settings::default());
        assert_eq!(s, Settings::default());
        // (moved and scanned meanwhile)
        (s.split, s.list_part, s.map_part, s.window, s.menu_asked, s.updates) = (0.3, 0.4, 0.6, Some([1., 2., 3., 4.]), true, Some(false));
        s.remember(std::path::Path::new("C:\\x"));
        let now = s.clone();
        s.choose_as(mine.clone());
        assert_eq!(s, Settings { split: 0.3, list_part: 0.4, map_part: 0.6, window: now.window, recent: now.recent, menu_asked: true, updates: Some(false), ..mine });
        s.choose_as(Settings::default());
        assert!(s.menu_asked && s.updates == Some(false));
    }

    #[test]
    fn a_slow_write_does_not_undo_a_newer_one_and_no_half_file_is_read() {
        let d = std::env::temp_dir().join(format!("rustytree-settings-{}", std::process::id()));
        let f = d.join("settings.json");
        let with = |at: u64| Settings { at, split: 0.2 + at as f32 / 1000., ..Default::default() };
        with(5).write(&f).unwrap();
        with(3).write(&f).unwrap();
        assert_eq!(Settings::read(&f), Some(with(5)));
        // several windows at once, in any order, and one that starts and reads meanwhile
        std::thread::scope(|s| {
            for t in 0..4u64 {
                let (f, with) = (&f, &with);
                s.spawn(move || (0..10).for_each(|i| with(10 + (i * 7 + t * 11) % 40).write(f).unwrap()));
            }
            s.spawn(|| (0..200).for_each(|_| if let Ok(t) = std::fs::read_to_string(&f) { assert!(Settings::parse(&t).is_some(), "{t:?}") }));
        });
        let last = (0..4u64).flat_map(|t| (0..10u64).map(move |i| 10 + (i * 7 + t * 11) % 40)).max().unwrap();
        assert_eq!(Settings::read(&f), Some(with(last)));
        // a clock that was wrong once does not keep the settings for ever
        with(now() + 3_600_000).write(&f).unwrap();
        let mine = Settings::default().chosen_now();
        mine.write(&f).unwrap();
        assert_eq!(Settings::read(&f), Some(mine));
        assert!(!f.with_extension("new").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_older_or_odd_file_still_loads() {
        let s = Settings::parse(r#"{"split":9.0,"depth":0,"tree_right":true,"unknown":1}"#).unwrap();
        assert_eq!([r#"{"split":0.5,"split_copies":0.28}"#, r#"{"split":0.5}"#, r#"{"split":0.29,"split_copies":0.28}"#, r#"{"split":0.01}"#].map(|t| Settings::parse(t).unwrap().split), [0., 0.5, 0.29, 0.1]);
        let parts = |t: &str| Settings::parse(t).map(|s| (s.list_part, s.map_part)).unwrap();
        assert_eq!((parts("{}"), parts(r#"{"list_part":-1.0,"map_part":7.0}"#), parts(r#"{"list_part":0.3,"map_part":0.5}"#)), ((0., 0.), (0., 0.9), (0.3, 0.5)));
        assert!(s.tree_right && s.split == 0.9 && s.depth == 1 && s.sort == Column::Size && s.mark);
        // (no answer, in a file from before or an odd one, is none: nobody is asked then)
        assert_eq!([r#"{"menu_asked":true}"#, r#"{"updates":"yes"}"#, r#"{"updates":null}"#, r#"{"updates":true}"#].map(|t| Settings::parse(t).unwrap().updates), [None, None, None, Some(true)]);
        assert!(Settings::parse("{").is_none());
        let mut s = Settings::default();
        (0..9).for_each(|i| s.remember(&PathBuf::from(format!("C:\\{}", i % 8))));
        assert_eq!((s.recent.len(), s.recent[0].clone(), s.recent[1].clone()), (6, "C:\\0".into(), "C:\\7".into()));
        assert_eq!(Settings::parse(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    }
}
