//! What language a track is sung in, for `radio sameLang` / `radio diffLang`: read from its
//! lyrics when it has some, else from its title, artist and album. Cached by path.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::LyricsConfig;
use crate::library::Track;

/// Track languages by path ("" = couldn't tell, not tried again).
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Languages(HashMap<String, String>);

impl Languages {
    /// A missing or corrupt cache is empty (everything is detected again).
    pub fn load(path: &Path) -> Languages {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::state::write_atomic(path, &serde_json::to_vec(self)?)
    }

    pub fn has(&self, path: &Path) -> bool {
        self.0.contains_key(&*path.to_string_lossy())
    }

    /// The language code ("ja", "en" …), None when unknown.
    pub fn get(&self, path: &Path) -> Option<&str> {
        self.0.get(&*path.to_string_lossy()).map(String::as_str).filter(|c| !c.is_empty())
    }

    /// Record `code`; true when that changed something.
    pub fn set(&mut self, path: &Path, code: Option<&str>) -> bool {
        let code = code.unwrap_or_default();
        self.0.insert(path.to_string_lossy().into_owned(), code.to_string()).as_deref() != Some(code)
    }
}

/// `track`'s language: from its lyrics (sidecar, lyric folders or embedded, as `cfg` finds them),
/// else from its title, artist and album when their script gives it away (kana, Hangul, Cyrillic
/// …). Latin titles say little (K-pop and J-pop often have English ones), and Han characters alone
/// can be Japanese or Chinese: those wait for lyrics. Reads files: call it off the UI thread.
pub fn of_track(track: &Track, cfg: &LyricsConfig) -> Option<&'static str> {
    let lyrics = crate::lyrics::load(track, cfg).map(|l| l.plain_text());
    let title = || detect(&format!("{} {} {}", track.title, track.artist, track.album)).filter(|c| !matches!(*c, "zh" | "en" | "es" | "fr" | "de" | "pt" | "it"));
    lyrics.as_deref().and_then(detect).or_else(title)
}

/// English name of a language code.
pub fn name(code: &str) -> &str {
    match code {
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "en" => "English",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "pt" => "Portuguese",
        "it" => "Italian",
        "ru" => "Russian",
        "el" => "Greek",
        "th" => "Thai",
        "ar" => "Arabic",
        "he" => "Hebrew",
        "hi" => "Hindi",
        other => other,
    }
}

/// Common words of Latin-script languages, to tell them apart.
const WORDS: [(&str, &[&str]); 6] = [
    ("en", &["the", "you", "and", "i", "to", "me", "my", "it", "is", "that", "your", "don't", "i'm", "we", "all", "love", "be", "on", "can", "just"]),
    ("es", &["que", "el", "la", "y", "en", "no", "mi", "tu", "lo", "por", "una", "es", "se", "con", "amor", "yo", "las", "los", "del", "pero"]),
    ("fr", &["je", "et", "le", "les", "pas", "est", "moi", "une", "dans", "mon", "ne", "qui", "pour", "toi", "c'est", "j'ai", "suis", "tout", "au", "des"]),
    ("de", &["ich", "du", "und", "die", "der", "das", "nicht", "ist", "mich", "ein", "eine", "zu", "mit", "wir", "dich", "auf", "sie", "mir", "dir", "noch"]),
    ("pt", &["não", "eu", "você", "o", "um", "meu", "com", "é", "do", "da", "pra", "mais", "minha", "na", "no", "ao", "seu", "como", "quando", "estou"]),
    ("it", &["che", "di", "il", "non", "io", "mi", "ti", "per", "sono", "del", "ma", "come", "anche", "della", "questo", "cosa", "nel", "mio", "tutto", "sei"]),
];

/// The language `text` is most likely in. The script decides most: kana means Japanese, Hangul
/// Korean, Han characters without kana Chinese, and so on; a song counts as Japanese or Korean when
/// at least a fifth of it is in that script (K-pop and J-pop lyrics mix in English). Latin-script
/// text is told apart by its common words. None when there's too little to tell.
pub fn detect(text: &str) -> Option<&'static str> {
    // in syllables, roughly: a CJK or Hangul character is one, three letters of an alphabet are one
    let mut count: HashMap<&str, f32> = HashMap::new();
    let (mut kana, mut han) = (0.0, 0.0);
    for c in text.chars() {
        let (code, weight) = match c as u32 {
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => {
                kana += 1.0;
                continue;
            }
            0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF => {
                han += 1.0;
                continue;
            }
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => ("ko", 1.0),
            0x0400..=0x04FF => ("ru", 1.0 / 3.0),
            0x0370..=0x03FF => ("el", 1.0 / 3.0),
            0x0E00..=0x0E7F => ("th", 1.0 / 2.0),
            0x0600..=0x06FF => ("ar", 1.0 / 3.0),
            0x0590..=0x05FF => ("he", 1.0 / 3.0),
            0x0900..=0x097F => ("hi", 1.0 / 2.0),
            _ if c.is_alphabetic() && (c.is_ascii() || (0xC0..=0x24F).contains(&(c as u32))) => ("latin", 1.0 / 3.0),
            _ => continue,
        };
        *count.entry(code).or_default() += weight;
    }
    if kana > 0.0 {
        *count.entry("ja").or_default() += kana + han;
    } else if han > 0.0 {
        *count.entry("zh").or_default() += han;
    }
    let total: f32 = count.values().sum();
    if total < 2.0 {
        return None;
    }
    let share = |code: &str| count.get(code).copied().unwrap_or(0.0) / total;
    let best = if share("ja") >= 0.2 {
        "ja"
    } else if share("ko") >= 0.2 {
        "ko"
    } else {
        count.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(c, _)| *c)?
    };
    if best != "latin" {
        return Some(best);
    }
    let words: Vec<String> = text.split(|c: char| !(c.is_alphabetic() || c == '\'')).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let hits = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    // first (English) wins ties
    let (code, n) = WORDS.iter().map(|(code, list)| (*code, hits(list))).fold(("", 0), |best, x| if x.1 > best.1 { x } else { best });
    (n > 0).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_by_script_and_words() {
        assert_eq!(detect("沈むように溶けてゆくように 二人だけの空が広がる夜に"), Some("ja"));
        assert_eq!(detect("白日"), Some("zh"), "kanji alone can't be told from Chinese");
        assert_eq!(detect("처음 본 널 기억해, we skipped the small talk and went straight to the heart of it all"), Some("ko"));
        assert_eq!(detect("Can we pretend that airplanes in the night sky are like shooting stars"), Some("en"));
        assert_eq!(detect("Despacito, quiero respirar tu cuello despacito, que le enseñes a mi boca"), Some("es"));
        assert_eq!(detect("Je ne regrette rien, ni le bien qu'on m'a fait, c'est payé"), Some("fr"));
        assert_eq!(detect("Мы пойдём с конём по полю вдвоём"), Some("ru"));
        assert_eq!(detect("DRIP"), None, "a word that's no language's common word");
        assert_eq!(detect("♪ 3:45"), None);
    }

    #[test]
    fn cache_records_unknowns_and_changes() {
        let mut l = Languages::default();
        let p = Path::new("/m/a.mp3");
        assert!(!l.has(p));
        assert!(l.set(p, None));
        assert!(l.has(p) && l.get(p).is_none());
        assert!(l.set(p, Some("ko")) && !l.set(p, Some("ko")));
        assert_eq!(l.get(p), Some("ko"));
    }
}
