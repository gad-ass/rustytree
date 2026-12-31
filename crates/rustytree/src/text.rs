//! Numbers and dates as the language of the window writes them. The words: `lang`.

use crate::lang::{now, say};

/// The mark before the decimals, and the one between thousands.
fn marks() -> (char, char) {
    match now().code {
        "da" | "de-DE" | "el" | "es-ES" | "id-ID" | "it-IT" | "nl-NL" | "pt-BR" | "ro-RO" | "sr-Cyrl" | "hr-HR" | "tr" | "ca" | "vi" => (',', '.'),
        "af" | "be-BY" | "bg" | "cs-CZ" | "fi-FI" | "fr-FR" | "hu-HU" | "hy-AM" | "ka" | "lt-LT" | "lv-LV" | "nb-NO" | "pl-PL" | "pt-PT" | "ru-RU" | "sk-SK" | "sq-AL" | "sv-SE"
            | "uk-UA" => (',', '\u{a0}'),
        _ => ('.', ','),
    }
}

/// One digit after the mark.
pub fn decimal(v: f64) -> String {
    format!("{v:.1}").replace('.', marks().0.encode_utf8(&mut [0; 4]))
}

/// How long a scan took, in `say`'s "Scan time: {s} s": below a second in milliseconds.
pub fn scan_time(t: std::time::Duration) -> String {
    let whole = say("Scan time: {s} s");
    if t.as_millis() >= 1000 {
        return whole.replace("{s}", &decimal(t.as_secs_f64()));
    }
    let unit = match now().code {
        "ru-RU" | "uk-UA" | "be-BY" | "bg" | "sr-Cyrl" => "мс",
        "ar" => "مللي ثانية",
        "fa-IR" => "میلی\u{200c}ثانیه",
        "ja-JP" => "ミリ秒",
        "zh-Hans" | "zh-Hant" => "毫秒",
        "ko-KR" => "밀리초",
        "th-TH" => "มิลลิวินาที",
        _ => "ms",
    };
    // (the second's own sign is what follows the number)
    let words = whole.split("{s}").next().unwrap_or_default();
    format!("{words}{} {unit}", t.as_millis().max(1))
}

/// The names of the sizes, as rustyfiles has them.
fn units() -> [&'static str; 6] {
    match now().code {
        "ru-RU" | "uk-UA" | "be-BY" => ["байт", "КБ", "МБ", "ГБ", "ТБ", "ПБ"],
        "bg" => ["байта", "КБ", "МБ", "ГБ", "ТБ", "ПБ"],
        "sr-Cyrl" => ["бајтова", "КБ", "МБ", "ГБ", "ТБ", "ПБ"],
        "ar" => ["بايت", "كيلوبايت", "ميغابايت", "غيغابايت", "تيرابايت", "بيتابايت"],
        _ => ["B", "KB", "MB", "GB", "TB", "PB"],
    }
}

/// As Windows counts: 1024 bytes are a KB, three digits at most.
pub fn size(b: u64) -> String {
    let (mut v, mut u) = (b as f64, 0);
    while v >= 1000. && u < 5 {
        (v, u) = (v / 1024., u + 1);
    }
    let unit = units()[u];
    // (99.95 would read 100.0)
    if u == 0 || v >= 99.95 { format!("{v:.0} {unit}") } else { format!("{} {unit}", decimal(v)) }
}

/// Something that is only known roughly, in whole MB.
pub fn about(b: u64) -> String {
    format!("{} {}", b >> 20, units()[2])
}

pub fn count(n: u64) -> String {
    let s = n.to_string();
    // (these write four digits together)
    if s.len() < 5 && matches!(now().code, "pl-PL" | "es-ES" | "pt-PT") {
        return s;
    }
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(marks().1);
        }
        out.push(c);
    }
    out
}

pub fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return String::new();
    }
    let p = part as f64 * 100. / whole as f64;
    if part > 0 && p < 0.05 { format!("<{}%", decimal(0.1)) } else { format!("{}%", decimal(p)) }
}

/// "3 files". Polish has three forms; the other languages keep to the one that rustyfiles has.
pub fn items(n: u64) -> String {
    (if n == 1 { say("{n} item") } else { say("{n} items") }).replace("{n}", &count(n))
}

pub fn files(n: u64) -> String {
    if n == 1 {
        return say("1 file").to_string();
    }
    if now().code == "pl-PL" {
        let few = (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
        return format!("{} {}", count(n), if few { "pliki" } else { "plików" });
    }
    say("{n} files").replace("{n}", &count(n))
}

/// "7 links": what only points at files or folders elsewhere.
fn links(n: u64) -> String {
    if n == 1 {
        return say("1 link").to_string();
    }
    say("{n} links").replace("{n}", &count(n))
}

/// "12 files, 7 links", of which there may be only one or the other.
pub fn files_and_links(n: u64, l: u64) -> String {
    match (n, l) {
        (_, 0) => files(n),
        (0, _) => links(l),
        _ => format!("{}, {}", files(n), links(l)),
    }
}

/// "3 versions".
pub fn versions(n: u64) -> String {
    if n == 1 {
        return say("1 version").to_string();
    }
    if now().code == "pl-PL" {
        let few = (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
        return format!("{} {}", count(n), if few { "wersje" } else { "wersji" });
    }
    say("{n} versions").replace("{n}", &count(n))
}

/// How many of the numbered files are there: "240 files", with gaps "238 of 240 files".
pub fn numbered(p: &rustytree_scan::piles::Pile) -> String {
    let n = p.files.len() as u64;
    match p.missing + p.hidden {
        0 => files(n),
        more => files_of(n, n.saturating_add(more)),
    }
}

/// "8 of 1,811 files".
pub fn files_of(part: u64, whole: u64) -> String {
    // (Polish has another ending here)
    let all = if now().code == "pl-PL" { format!("{} {}", count(whole), if whole == 1 { "pliku" } else { "plików" }) } else { files(whole) };
    part_of(&count(part), &all)
}

pub fn part_of(part: &str, whole: &str) -> String {
    say("{part} of {whole}").replace("{part}", part).replace("{whole}", whole)
}

pub fn gigabyte() -> String {
    format!("1 {}", units()[3])
}

/// Seconds since 1970 as a local day, written as Windows' settings say.
pub fn date(t: u32) -> String {
    if t == 0 { String::new() } else { crate::win::short_date(t) }
}

/// The day, and of what is older than a year only the year: that has room on a small tile.
pub fn day_or_year(t: u32, now: u32) -> String {
    if now.saturating_sub(t) / 86_400 > 365 { crate::win::year(t) } else { date(t) }
}

/// The day and the time of day.
pub fn moment(t: u64) -> String {
    let t = t.min(u32::MAX as u64) as u32;
    format!("{} {}", date(t), crate::win::short_time(t))
}

/// The day; of today the time of day.
pub fn day_or_time(t: u64) -> String {
    let t = t.min(u32::MAX as u64) as u32;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    if date(t) == date(now) { crate::win::short_time(t) } else { date(t) }
}

/// More or less than before, with its sign: "+1.2 GB", "−3 files" as "−3".
pub fn change(v: i64, files: bool) -> String {
    let words = if files { count(v.unsigned_abs()) } else { size(v.unsigned_abs()) };
    match v {
        0 => words,
        1.. => format!("+{words}"),
        _ => format!("\u{2212}{words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::set;

    #[test]
    fn numbers_read_as_the_language_writes_them() {
        assert_eq!((size(0), size(999), size(1000), size(1536), size(10 << 30)), ("0 B".into(), "999 B".into(), "1.0 KB".into(), "1.5 KB".into(), "10.0 GB".into()));
        assert_eq!((size(102_349_000_000), size((99.97 * 1024.) as u64)), ("95.3 GB".into(), "100 KB".into()));
        assert_eq!((count(7), count(1234), count(1234567), files(1), files(2)), ("7".into(), "1,234".into(), "1,234,567".into(), "1 file".into(), "2 files".into()));
        assert_eq!((percent(1, 3), percent(1, 1 << 20), percent(0, 5), percent(1, 0)), ("33.3%".into(), "<0.1%".into(), "0.0%".into(), String::new()));
        assert_eq!((change(1536, false), change(-1234, true), change(0, false), change(i64::MIN, true).len()), ("+1.5 KB".into(), "\u{2212}1,234".into(), "0 B".into(), 28));
        set("pl-PL");
        assert_eq!((size(1536), count(1234), count(12345), percent(1, 1 << 20)), ("1,5 KB".into(), "1234".into(), "12\u{a0}345".into(), "<0,1%".into()));
        assert_eq!([1, 2, 5, 12, 22, 112].map(|n| files(n).split(' ').last().unwrap().to_string()), ["plik", "pliki", "plików", "plików", "pliki", "plików"]);
        set("de-DE");
        assert_eq!((size(1536), count(1234), files(1234)), ("1,5 KB".into(), "1.234".into(), "1.234 Dateien".into()));
        let ms = std::time::Duration::from_millis;
        assert_eq!((scan_time(ms(12)), scan_time(ms(999)), scan_time(ms(1000)), scan_time(ms(0))), ("Scandauer: 12 ms".into(), "Scandauer: 999 ms".into(), "Scandauer: 1,0 s".into(), "Scandauer: 1 ms".into()));
        set("ru-RU");
        assert_eq!((size(1536), scan_time(ms(12))), ("1,5 КБ".into(), "Время сканирования: 12 мс".into()));
        set("en");
    }
}
