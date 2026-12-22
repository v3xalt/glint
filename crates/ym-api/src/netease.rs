//! NetEase Cloud Music (`music.163.com`): word-timed `yrc` lyrics, line-timed `lrc` lyrics, or
//! plain text.
//!
//! A `yrc` line starts with `[lineStartMs,lineDurationMs]` and continues with word tokens,
//! `(wordStartMs,wordDurationMs,0)word`. Each token's text runs to the next token.
//!
//! ```text
//! [1200,2500](1200,500,0)Hel(1700,800,0)lo (2500,1200,0)world
//! ```
//!
//! Other lines (`{"t":0,"c":[…]}` metadata) are skipped. Everything here is pure: the requests
//! live in [`crate::client`].

use serde::Deserialize;

use crate::lrc::{LyricLine, LyricWord, Lyrics, LyricsSource, join_words};

/// The site that serves the lyrics, for credit links.
pub const HOME: &str = "https://music.163.com";

const MAX_LINES: usize = 3000;
const MAX_WORDS_PER_LINE: usize = 400;
/// How far the search hit's duration may be from the track's, in milliseconds.
const DURATION_TOLERANCE_MS: i64 = 5_000;

/// The page of a song at NetEase.
pub fn page_url(song_id: i64) -> String {
    format!("{HOME}/song?id={song_id}")
}

/// One entry of NetEase's `/api/cloudsearch/pc` response.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SearchResponse {
    result: Option<SearchResult>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SearchResult {
    songs: Vec<Song>,
}

/// One search hit. Recent responses send `dt` and `ar`, older ones `duration` and `artists`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Song {
    id: i64,
    name: Option<String>,
    dt: Option<i64>,
    duration: Option<i64>,
    ar: Vec<Artist>,
    artists: Vec<Artist>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Artist {
    name: Option<String>,
}

impl Song {
    fn duration_ms(&self) -> Option<i64> {
        self.dt.or(self.duration).filter(|&ms| ms > 0)
    }

    fn artist_names(&self) -> Vec<String> {
        let list = if self.ar.is_empty() { &self.artists } else { &self.ar };
        list.iter().filter_map(|a| a.name.clone()).collect()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LyricResponse {
    yrc: Option<LyricTrack>,
    lrc: Option<LyricTrack>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LyricTrack {
    lyric: Option<String>,
}

/// Picks the search hit that best matches the track: the normalized title and one of the
/// artists must match, the duration must be within 5 s when both sides know it, and the closest
/// duration wins. Returns `None` for a missing, unparsable or unmatched response.
pub(crate) fn best_song_id(body: &[u8], title: &str, artists: &[&str], duration_ms: Option<u64>) -> Option<i64> {
    let response: SearchResponse = serde_json::from_slice(body).ok()?;
    let songs = response.result?.songs;
    let expected_ms = duration_ms.unwrap_or(0) as i64;
    let mut best: Option<(i64, i64)> = None;
    for song in &songs {
        if song.id <= 0 {
            continue;
        }
        if !title_matches(title, song.name.as_deref()) || !artists_match(artists, &song.artist_names()) {
            continue;
        }
        let candidate_ms = song.duration_ms();
        let gap = match (expected_ms > 0, candidate_ms) {
            (true, Some(candidate)) => (candidate - expected_ms).abs(),
            _ => 0,
        };
        if expected_ms > 0 && candidate_ms.is_some() && gap > DURATION_TOLERANCE_MS {
            continue;
        }
        if best.is_none_or(|(_, best_gap)| gap < best_gap) {
            best = Some((song.id, gap));
        }
    }
    best.map(|(id, _)| id)
}

/// Parses a `/api/song/lyric` response. `yrc` word timings win, then `lrc` (line-synced or
/// plain). `None` when the response is not JSON or holds no lyric text, which covers missing
/// and instrumental tracks.
pub(crate) fn parse_lyrics(body: &[u8], song_id: i64) -> Option<Lyrics> {
    let response: LyricResponse = serde_json::from_slice(body).ok()?;
    let link = Some(page_url(song_id));
    let yrc_lines = response.yrc.as_ref().and_then(|t| t.lyric.as_deref()).map(parse_yrc).unwrap_or_default();
    if !yrc_lines.is_empty() {
        let word_synced = yrc_lines.iter().any(|l| !l.words.is_empty());
        return Some(Lyrics { lines: yrc_lines, synced: true, word_synced, instrumental: false, source: LyricsSource::NetEase, link });
    }
    let raw_lrc = response.lrc.as_ref().and_then(|t| t.lyric.as_deref()).filter(|s| !s.trim().is_empty())?;
    let mut parsed = Lyrics::from_lrc(raw_lrc, LyricsSource::NetEase);
    if parsed.is_empty() {
        return None;
    }
    parsed.link = link;
    Some(parsed)
}

/// Parses NetEase `yrc` text into chronologically sorted [`LyricLine`]s with per-word timings.
pub fn parse_yrc(src: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw in src.lines() {
        if lines.len() >= MAX_LINES {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('{') {
            continue;
        }
        let Some((line_start_ms, rest)) = line_header(trimmed) else { continue };
        if rest.trim().is_empty() {
            continue;
        }
        let tokens = scan_words(rest);
        if tokens.is_empty() {
            lines.push(LyricLine::plain(Some(line_start_ms), rest.trim()));
            continue;
        }
        let mut words: Vec<LyricWord> = Vec::new();
        for (i, token) in tokens.iter().enumerate() {
            if words.len() >= MAX_WORDS_PER_LINE {
                break;
            }
            let text_end = tokens.get(i + 1).map_or(rest.len(), |next| next.start);
            let segment = &rest[token.end..text_end];
            let text = segment.trim();
            if text.is_empty() {
                if segment.chars().any(char::is_whitespace)
                    && let Some(prev) = words.last_mut()
                {
                    prev.space_after = true;
                }
                continue;
            }
            if segment.starts_with(char::is_whitespace)
                && let Some(prev) = words.last_mut()
            {
                prev.space_after = true;
            }
            words.push(LyricWord {
                start_ms: token.start_ms,
                end_ms: token.start_ms.saturating_add(token.dur_ms),
                text: text.to_owned(),
                space_after: segment.ends_with(char::is_whitespace),
            });
        }
        if words.is_empty() {
            continue;
        }
        if let Some(last) = words.last_mut() {
            last.space_after = false;
        }
        let text = join_words(&words);
        lines.push(LyricLine { time_ms: Some(line_start_ms), text, end_ms: None, words, backing: Vec::new(), part: None });
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

/// Splits `[lineStartMs,lineDurationMs]rest` into the start time and what follows.
fn line_header(line: &str) -> Option<(u32, &str)> {
    let rest = line.strip_prefix('[')?;
    let (start, rest) = rest.split_once(',')?;
    let (duration, rest) = rest.split_once(']')?;
    if start.is_empty() || duration.is_empty() || !start.bytes().all(|b| b.is_ascii_digit()) || !duration.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let start_ms = start.parse::<u32>().ok()?;
    duration.parse::<u64>().ok()?;
    Some((start_ms, rest))
}

struct WordToken {
    /// Byte index of the opening `(`.
    start: usize,
    /// Byte index just past the closing `)`.
    end: usize,
    start_ms: u32,
    dur_ms: u32,
}

/// Finds every `(startMs,durMs,flag)` token and records the byte range it occupies.
fn scan_words(s: &str) -> Vec<WordToken> {
    let bytes = s.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'(' {
            i += 1;
            continue;
        }
        let Some((start_ms, dur_ms, next)) = word_token(bytes, i) else {
            i += 1;
            continue;
        };
        tokens.push(WordToken { start: i, end: next, start_ms, dur_ms });
        i = next;
    }
    tokens
}

/// Reads `(digits,digits,digits)` at `at`, returning the first two numbers and the index after `)`.
fn word_token(bytes: &[u8], at: usize) -> Option<(u32, u32, usize)> {
    let mut i = at + 1;
    let start_ms = read_u32(bytes, &mut i)?;
    expect_byte(bytes, &mut i, b',')?;
    let dur_ms = read_u32(bytes, &mut i)?;
    expect_byte(bytes, &mut i, b',')?;
    skip_digits(bytes, &mut i)?;
    expect_byte(bytes, &mut i, b')')?;
    Some((start_ms, dur_ms, i))
}

fn read_u32(bytes: &[u8], i: &mut usize) -> Option<u32> {
    let from = *i;
    skip_digits(bytes, i)?;
    std::str::from_utf8(&bytes[from..*i]).ok()?.parse().ok()
}

fn skip_digits(bytes: &[u8], i: &mut usize) -> Option<()> {
    let from = *i;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        *i += 1;
    }
    (*i > from).then_some(())
}

fn expect_byte(bytes: &[u8], i: &mut usize, byte: u8) -> Option<()> {
    if bytes.get(*i) == Some(&byte) {
        *i += 1;
        Some(())
    } else {
        None
    }
}

/// Lowercased letters and digits, with every run of anything else collapsed to one space.
fn normalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut space = false;
    for c in value.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        } else {
            space = true;
        }
    }
    out
}

fn similar(expected: &str, candidate: &str) -> bool {
    !expected.is_empty() && !candidate.is_empty() && (candidate == expected || candidate.contains(expected) || expected.contains(candidate))
}

fn title_matches(expected: &str, candidate: Option<&str>) -> bool {
    similar(&normalize(expected), &normalize(candidate.unwrap_or("")))
}

fn artists_match(track_artists: &[&str], candidates: &[String]) -> bool {
    let expected: Vec<String> = track_artists.iter().map(|a| normalize(a)).filter(|a| !a.is_empty() && a.as_str() != "unknown artist").collect();
    if expected.is_empty() {
        return true;
    }
    let candidates: Vec<String> = candidates.iter().map(|a| normalize(a)).filter(|a| !a.is_empty()).collect();
    if candidates.is_empty() {
        return false;
    }
    expected.iter().any(|e| candidates.iter().any(|c| similar(e, c)))
}
