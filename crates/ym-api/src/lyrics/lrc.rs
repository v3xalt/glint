use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct LyricWord {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
    pub space_after: bool,
}

impl LyricWord {
    pub fn progress(&self, pos_ms: u32) -> f32 {
        if pos_ms <= self.start_ms {
            0.0
        } else if pos_ms >= self.end_ms || self.end_ms <= self.start_ms {
            1.0
        } else {
            (pos_ms - self.start_ms) as f32 / (self.end_ms - self.start_ms) as f32
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct LyricLine {
    pub time_ms: Option<u32>,
    pub text: String,
    pub end_ms: Option<u32>,
    pub words: Vec<LyricWord>,
    pub backing: Vec<LyricWord>,
    pub part: Option<String>,
}

impl LyricLine {
    pub fn plain(time_ms: Option<u32>, text: impl Into<String>) -> LyricLine {
        LyricLine { time_ms, text: text.into(), ..LyricLine::default() }
    }

    pub fn backing_text(&self) -> String {
        join_words(&self.backing)
    }
}

pub fn is_filler(text: &str) -> bool {
    !text.chars().any(char::is_alphanumeric)
}

pub fn join_words(words: &[LyricWord]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        out.push_str(&w.text);
        if w.space_after && i + 1 < words.len() {
            out.push(' ');
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub enum LyricsSource {
    #[default]
    Yandex,
    SpicyLyrics,
    Musixmatch,
    Lrclib,
    LrcRed,
    /// NetEase Cloud Music: word-synced YRC first, then LRC.
    NetEase,
    Demo,
}

/// A lyrics source that can be switched on or off and moved up or down the list. The order is
/// the priority: the first source with lyrics of the best quality wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsProvider {
    #[default]
    Yandex,
    Lrclib,
    LrcRed,
    SpicyLyrics,
    Musixmatch,
    NetEase,
    /// A source this build does not know, so one unknown name cannot wipe the user's settings.
    #[serde(other)]
    Unknown,
}

impl LyricsProvider {
    /// Every source in the order they are tried before the user changes it: Yandex Music first,
    /// then the word-synced sources, with LRCLIB as the last fallback.
    pub const DEFAULT_ORDER: [LyricsProvider; 6] =
        [LyricsProvider::Yandex, LyricsProvider::LrcRed, LyricsProvider::SpicyLyrics, LyricsProvider::Musixmatch, LyricsProvider::NetEase, LyricsProvider::Lrclib];
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    pub synced: bool,
    pub word_synced: bool,
    pub instrumental: bool,
    pub source: LyricsSource,
    pub link: Option<String>,
}

impl Lyrics {
    pub fn from_lrc(src: &str, source: LyricsSource) -> Lyrics {
        let lines = parse(src);
        let synced = lines.iter().any(|l| l.time_ms.is_some());
        Lyrics { lines, synced, source, ..Lyrics::default() }
    }

    pub fn instrumental() -> Lyrics {
        Lyrics { instrumental: true, ..Lyrics::default() }
    }

    pub fn has_words(&self) -> bool {
        self.lines.iter().any(|l| !is_filler(&l.text) || l.words.iter().any(|w| !is_filler(&w.text)))
    }

    pub fn is_empty(&self) -> bool {
        !self.has_words() && !self.instrumental
    }

    pub fn active(&self, pos_ms: u32) -> Option<usize> {
        if self.synced { line_at(&self.lines, pos_ms) } else { None }
    }
}

pub fn line_at(lines: &[LyricLine], pos_ms: u32) -> Option<usize> {
    let n = lines.partition_point(|l| l.time_ms.is_some_and(|t| t <= pos_ms));
    n.checked_sub(1)
}

fn parse_stamp(s: &str) -> Option<u32> {
    let (min, rest) = s.split_once(':')?;
    let min: u32 = min.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((sec, frac)) => (sec, Some(frac)),
        None => (rest, None),
    };
    let sec: u32 = sec.trim().parse().ok()?;
    if sec >= 100 {
        return None;
    }
    let ms = match frac {
        None => 0,
        Some(f) => {
            let f = f.trim();
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let digits: String = f.chars().take(3).collect();
            let v: u32 = digits.parse().ok()?;
            match digits.len() {
                1 => v * 100,
                2 => v * 10,
                _ => v,
            }
        }
    };
    Some(min.saturating_mul(60_000).saturating_add(sec * 1000).saturating_add(ms))
}

fn strip_word_marks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let after = &rest[i + 1..];
        match after.find('>') {
            Some(j) if parse_stamp(&after[..j]).is_some() => {
                out.push_str(&rest[..i]);
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn parse(src: &str) -> Vec<LyricLine> {
    let mut stamped: Vec<LyricLine> = Vec::new();
    let mut plain: Vec<LyricLine> = Vec::new();
    let mut offset_ms: i64 = 0;

    for raw in src.lines() {
        let mut line = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps: Vec<u32> = Vec::new();
        let mut had_tag = false;
        while let Some(rest) = line.strip_prefix('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[..end];
            if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            } else if let Some((k, v)) = tag.split_once(':') {
                if k.trim().eq_ignore_ascii_case("offset") {
                    offset_ms = v.trim().trim_start_matches('+').parse().unwrap_or(0);
                }
                had_tag = true;
            } else {
                break;
            }
            line = rest[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            if !had_tag && !line.is_empty() {
                plain.push(LyricLine::plain(None, strip_word_marks(line).trim()));
            }
            continue;
        }
        let text = strip_word_marks(line).trim().to_owned();
        for ms in stamps {
            stamped.push(LyricLine::plain(Some(ms), text.clone()));
        }
    }

    if stamped.is_empty() {
        return plain;
    }
    for l in &mut stamped {
        if let Some(t) = l.time_ms.as_mut() {
            *t = (i64::from(*t) - offset_ms).clamp(0, i64::from(u32::MAX)) as u32;
        }
    }
    stamped.sort_by_key(|l| l.time_ms);
    stamped
}
