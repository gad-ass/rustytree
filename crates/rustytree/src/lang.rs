//! The languages: the 49 of rustyfiles, by its codes and names. The English text is the key; the others lie in `locales/<code>.json`,
//! where a wrong word can be put right by hand. Texts that rustyfiles has too are its own translations; the rest were made by machine.

use std::collections::HashMap;
use std::sync::OnceLock;
#[cfg(not(test))]
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Lang {
    pub code: &'static str,
    pub name: &'static str,
    file: &'static str,
    words: OnceLock<HashMap<&'static str, &'static str>>,
}

macro_rules! langs {
    ($(($code:literal, $name:literal)),* $(,)?) => {
        /// English comes first: it is the key itself and has no file.
        pub static LANGS: [Lang; 49] = [
            Lang { code: "en", name: "English", file: "{}", words: OnceLock::new() },
            $(Lang { code: $code, name: $name, file: include_str!(concat!("../locales/", $code, ".json")), words: OnceLock::new() }),*
        ];
    };
}

langs![
    ("tr", "Türkçe"), ("af", "Afrikaans"), ("ar", "العربية"), ("be-BY", "Беларуская"), ("bg", "Български"), ("ca", "Català"), ("cs-CZ", "Čeština"),
    ("da", "Dansk"), ("de-DE", "Deutsch"), ("el", "Ελληνικά"), ("en-GB", "English (United Kingdom)"), ("es-419", "Español (Latinoamérica)"),
    ("es-ES", "Español (España)"), ("fa-IR", "فارسی"), ("fi-FI", "Suomi"), ("fil-PH", "Filipino"), ("fr-FR", "Français"), ("he-IL", "עברית"),
    ("hi-IN", "हिन्दी"), ("hr-HR", "Hrvatski"), ("hu-HU", "Magyar"), ("hy-AM", "Հայերեն"), ("id-ID", "Bahasa Indonesia"), ("it-IT", "Italiano"),
    ("ja-JP", "日本語"), ("ka", "ქართული"), ("km-KH", "ខ្មែរ"), ("ko-KR", "한국어"), ("lt-LT", "Lietuvių"), ("lv-LV", "Latviešu"),
    ("ms-MY", "Bahasa Melayu"), ("nb-NO", "Norsk bokmål"), ("nl-NL", "Nederlands"), ("pl-PL", "Polski"), ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"), ("ro-RO", "Română"), ("ru-RU", "Русский"), ("sk-SK", "Slovenčina"), ("sq-AL", "Shqip"), ("sr-Cyrl", "Српски"),
    ("sv-SE", "Svenska"), ("ta", "தமிழ்"), ("th-TH", "ไทย"), ("uk-UA", "Українська"), ("vi", "Tiếng Việt"), ("zh-Hans", "简体中文"), ("zh-Hant", "繁體中文"),
];

#[cfg(not(test))]
static NOW: AtomicUsize = AtomicUsize::new(0);

// (one per test thread: the tests run side by side, and one that changes the language must not change another's texts)
#[cfg(test)]
thread_local! {
    static NOW_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A language by rustyfiles' code. Nothing, or `system`: the one Windows is shown in.
pub fn set(code: &str) {
    let i = match code {
        "" | "system" => by_tag(&crate::win::ui_language()),
        c => by_code(c).unwrap_or_else(|| by_tag(c)),
    };
    #[cfg(test)]
    NOW_HERE.set(i);
    #[cfg(not(test))]
    NOW.store(i, Relaxed);
}

pub fn now() -> &'static Lang {
    #[cfg(test)]
    let i = NOW_HERE.get();
    #[cfg(not(test))]
    let i = NOW.load(Relaxed);
    &LANGS[i]
}

fn by_code(code: &str) -> Option<usize> {
    LANGS.iter().position(|l| l.code.eq_ignore_ascii_case(code))
}

/// Windows' name of a language, as rustyfiles matches it.
fn by_tag(tag: &str) -> usize {
    let tag = tag.trim().to_ascii_lowercase();
    let lang = tag.split('-').next().unwrap_or("");
    let code = match lang {
        "en" if tag != "en-gb" => "en",
        // (rustyfiles chooses these only when they are asked for by name)
        "ar" | "he" | "iw" | "fa" => "en",
        "zh" if ["-tw", "-hk", "-mo", "-hant"].iter().any(|s| tag.contains(s)) => "zh-Hant",
        "zh" => "zh-Hans",
        "sr" => "sr-Cyrl",
        "no" | "nb" | "nn" => "nb-NO",
        "es" if tag != "es-es" => "es-419",
        "pt" if tag != "pt-br" => "pt-PT",
        _ => tag.as_str(),
    };
    by_code(code).or_else(|| LANGS.iter().position(|l| l.code.split('-').next() == Some(lang))).unwrap_or(0)
}

impl Lang {
    /// Arabic, Hebrew and Persian are read from right to left, and the window is laid out that way.
    pub fn is_rtl(&self) -> bool {
        matches!(self.code, "ar" | "he-IL" | "fa-IR")
    }

    fn words(&self) -> &HashMap<&'static str, &'static str> {
        self.words.get_or_init(|| {
            let read: HashMap<String, String> = serde_json::from_str(self.file).unwrap_or_default();
            // (kept until the program ends, like the texts written in it)
            read.into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect()
        })
    }

    pub fn say(&self, en: &'static str) -> &'static str {
        self.words().get(en).copied().unwrap_or(en)
    }
}

/// The text in the language of now. A test reads the sources for `say` with a text written out: never call it with a variable.
pub fn say(en: &'static str) -> &'static str {
    now().say(en)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text the program says, read from its sources.
    fn said() -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for source in [include_str!("view.rs"), include_str!("start.rs"), include_str!("recycle.rs"), include_str!("text.rs"), include_str!("copies.rs"), include_str!("win.rs"), include_str!("main.rs"), include_str!("ready.rs"), include_str!("older.rs"), include_str!("fetch.rs"), include_str!("ask.rs"), include_str!("moving.rs"), include_str!("tidy.rs"), include_str!("clouded.rs"), include_str!("shade.rs"), include_str!("back.rs"), include_str!("putback.rs"), include_str!("updates.rs"), include_str!("newer.rs"), include_str!("keys.rs"), include_str!("swap.rs")] {
            for part in source.split("say(\"").skip(1) {
                let (mut text, mut chars) = (String::new(), part.chars());
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => text.push(match chars.next() { Some('n') => '\n', Some(c) => c, None => break }),
                        c => text.push(c),
                    }
                }
                out.insert(text);
            }
        }
        out
    }

    fn marks(s: &str) -> Vec<&str> {
        let mut m: Vec<&str> = s.split('{').skip(1).filter_map(|p| p.split('}').next()).collect();
        m.sort();
        m
    }

    #[test]
    fn every_language_has_every_text_with_the_same_marks() {
        let said = said();
        assert!(said.len() > 100 && said.contains("Scan with RustyTree"), "{}", said.len());
        assert_eq!(LANGS.len(), 49);
        for l in &LANGS[1..] {
            let words: HashMap<String, String> = serde_json::from_str(l.file).unwrap_or_else(|e| panic!("{}: {e}", l.code));
            let has: BTreeSet<String> = words.keys().cloned().collect();
            assert_eq!(said.difference(&has).collect::<Vec<_>>(), Vec::<&String>::new(), "{} lacks these", l.code);
            assert_eq!(has.difference(&said).collect::<Vec<_>>(), Vec::<&String>::new(), "{} has these for nothing", l.code);
            for (en, text) in &words {
                assert!(!text.trim().is_empty() && marks(en) == marks(text), "{}: {en} = {text}", l.code);
            }
        }
    }

    #[test]
    fn a_language_is_found_by_its_code_and_by_windows_name() {
        let code = |tag: &str| LANGS[by_tag(tag)].code;
        assert_eq!(["pl-PL", "de-AT", "en-US", "en-GB", "zh-TW", "zh-CN", "nn-NO", "es-MX", "es-ES", "pt-BR", "pt-AO", "sr-Latn-RS", "uk", "xx-YY", ""].map(code),
            ["pl-PL", "de-DE", "en", "en-GB", "zh-Hant", "zh-Hans", "nb-NO", "es-419", "es-ES", "pt-BR", "pt-PT", "sr-Cyrl", "uk-UA", "en", "en"]);
        assert_eq!((code("ar-SA"), code("he-IL")), ("en", "en"));
        set("pl");
        assert_eq!((now().code, say("Cancel")), ("pl-PL", "Anuluj"));
        set("he-IL");
        assert!(now().is_rtl() && now().name == "עברית" && say("Cancel") != "Cancel");
        set("en");
        assert!(!now().is_rtl() && say("Cancel") == "Cancel");
        assert_eq!(LANGS.iter().filter(|l| l.is_rtl()).count(), 3);
    }
}
