use serde::Deserialize;
use serde_json::Value;

use crate::lrc::{LyricLine, LyricWord, Lyrics, LyricsSource, join_words};
use crate::lrcred;
use crate::models::Track;

pub(super) fn accept_lyrics(cand: Lyrics, best_synced: &mut Option<Lyrics>, best_plain: &mut Option<Lyrics>) -> Option<Lyrics> {
    if cand.is_empty() {
        return None;
    }
    if cand.word_synced {
        return Some(cand);
    }
    if cand.synced || cand.instrumental {
        if best_synced.is_none() {
            *best_synced = Some(cand);
        }
    } else if best_plain.is_none() {
        *best_plain = Some(cand);
    }
    None
}

pub(super) fn pick_spicy_track_id(val: &Value, target: &TrackNorm) -> Option<String> {
    let arr = val
        .as_array()
        .or_else(|| val.get("tracks").and_then(Value::as_array))
        .or_else(|| val.get("results").and_then(Value::as_array))
        .or_else(|| val.pointer("/Body/tracks").and_then(Value::as_array))
        .or_else(|| val.pointer("/Body/results").and_then(Value::as_array))
        .or_else(|| val.get("data").and_then(Value::as_array))?;
    let mut best: Option<(f64, String)> = None;
    for item in arr {
        let title = item.get("title").or_else(|| item.get("name")).and_then(Value::as_str).unwrap_or("");
        if !target.matches_title(title) {
            continue;
        }
        let artist_ok = if let Some(a) = item.get("artist").and_then(Value::as_str) {
            target.matches_artist(a)
        } else if let Some(list) = item.get("artists").and_then(Value::as_array) {
            list.iter().any(|x| {
                let s = x.as_str().or_else(|| x.get("name").and_then(Value::as_str)).unwrap_or("");
                target.matches_artist(s)
            })
        } else {
            true
        };
        if !artist_ok {
            continue;
        }
        let dur = item
            .get("duration")
            .and_then(Value::as_f64)
            .map(|d| if d > 10_000.0 { d / 1000.0 } else { d })
            .or_else(|| item.get("durationMs").or_else(|| item.get("duration_ms")).and_then(Value::as_f64).map(|ms| ms / 1000.0));
        let gap = match (dur.filter(|&d| d > 0.0), target.duration_secs) {
            (Some(t), Some(o)) => {
                let g = (t - o).abs();
                if g > 5.5 {
                    continue;
                }
                g
            }
            _ => 0.0,
        };
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| item.pointer("/ids/spotify").and_then(Value::as_str))
            .or_else(|| item.pointer("/ids/isrc").and_then(Value::as_str))
            .or_else(|| item.get("spotifyId").and_then(Value::as_str))
            .or_else(|| item.get("isrc").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        if let Some(id) = id
            && best.as_ref().is_none_or(|(g, _)| gap < *g)
        {
            best = Some((gap, id.to_owned()));
        }
    }
    best.map(|(_, id)| id)
}

fn sec_to_ms(v: Option<&Value>) -> Option<u32> {
    let f = v?.as_f64()?;
    if !f.is_finite() || f < 0.0 {
        return None;
    }
    Some((f * 1000.0).round() as u32)
}

fn parse_spicy_words(arr: &[Value]) -> Vec<LyricWord> {
    let mut words = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(text) = item.get("Text").or_else(|| item.get("text")).and_then(Value::as_str) else { continue };
        let Some(start_ms) = sec_to_ms(item.get("StartTime").or_else(|| item.get("startTime"))) else { continue };
        let end_ms = sec_to_ms(item.get("EndTime").or_else(|| item.get("endTime"))).unwrap_or(start_ms);
        let part = item.get("IsPartOfWord").or_else(|| item.get("isPartOfWord")).and_then(Value::as_bool).unwrap_or(false);
        let clean = text.trim_end_matches('-');
        if clean.is_empty() {
            continue;
        }
        words.push(LyricWord { start_ms, end_ms: end_ms.max(start_ms), text: clean.to_owned(), space_after: !part && !text.ends_with('-') });
    }
    words
}

pub(super) fn parse_spicy_payload(val: &Value) -> Option<Lyrics> {
    let body = val.get("Body").or_else(|| val.get("body")).unwrap_or(val);
    let kind = body.get("Type").or_else(|| body.get("type")).and_then(Value::as_str).unwrap_or("");
    let content = body.get("Content").or_else(|| body.get("content")).and_then(Value::as_array)?;
    let mut lines: Vec<LyricLine> = Vec::with_capacity(content.len());
    let mut word_synced = false;
    let mut synced = false;

    for item in content {
        let lead = item.get("Lead").or_else(|| item.get("lead"));
        let syl_arr =
            lead.and_then(|l| l.get("Syllables").or_else(|| l.get("syllables"))).or_else(|| item.get("Syllables").or_else(|| item.get("syllables"))).and_then(Value::as_array);
        if let Some(arr) = syl_arr
            && !arr.is_empty()
        {
            let words = parse_spicy_words(arr);
            if !words.is_empty() {
                let start_ms = lead
                    .and_then(|l| sec_to_ms(l.get("StartTime").or_else(|| l.get("startTime"))))
                    .or_else(|| sec_to_ms(item.get("StartTime").or_else(|| item.get("startTime"))))
                    .or_else(|| words.first().map(|w| w.start_ms));
                let end_ms = lead
                    .and_then(|l| sec_to_ms(l.get("EndTime").or_else(|| l.get("endTime"))))
                    .or_else(|| sec_to_ms(item.get("EndTime").or_else(|| item.get("endTime"))))
                    .or_else(|| words.last().map(|w| w.end_ms));
                let backing = item
                    .get("Background")
                    .or_else(|| item.get("background"))
                    .and_then(Value::as_array)
                    .map(|bg| {
                        bg.iter()
                            .flat_map(|b| b.get("Syllables").or_else(|| b.get("syllables")).and_then(Value::as_array).into_iter().flat_map(|a| parse_spicy_words(a)))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let text = join_words(&words);
                word_synced = true;
                synced = true;
                lines.push(LyricLine { time_ms: start_ms, end_ms, text, words, backing, part: None });
                continue;
            }
        }
        let text = item.get("Text").or_else(|| item.get("text")).and_then(Value::as_str).unwrap_or("").trim();
        let start_ms = sec_to_ms(item.get("StartTime").or_else(|| item.get("startTime")));
        let end_ms = sec_to_ms(item.get("EndTime").or_else(|| item.get("endTime")));
        if start_ms.is_some() {
            synced = true;
        }
        if !text.is_empty() || start_ms.is_some() {
            lines.push(LyricLine { time_ms: start_ms, end_ms, text: text.to_owned(), ..LyricLine::default() });
        }
    }

    if kind.eq_ignore_ascii_case("Static") {
        synced = false;
        word_synced = false;
    }
    if synced {
        lines.sort_by_key(|l| l.time_ms);
    }
    let out = Lyrics { lines, synced, word_synced, instrumental: false, source: LyricsSource::SpicyLyrics, link: None };
    (!out.is_empty()).then_some(out)
}

/// Musixmatch answers with a decoy `"NOKIA"` track/lyrics payload when the token is rejected.
pub(super) const MXM_NOKIA_DECOY: &str = "NOKIA";

pub(super) fn musixmatch_is_decoy(raw: &[u8]) -> bool {
    raw.windows(MXM_NOKIA_DECOY.len()).any(|w| w == MXM_NOKIA_DECOY.as_bytes())
}

/// Picks the best `track.search` candidate whose title, artist and duration match the target.
/// Returns the Musixmatch track id and whether the track is flagged instrumental.
pub(super) fn pick_musixmatch_track(val: &Value, target: &TrackNorm) -> Option<(String, bool)> {
    let list = val.pointer("/message/body/track_list").and_then(Value::as_array)?;
    let mut best: Option<(f64, String, bool)> = None;
    for item in list {
        let Some(tr) = item.get("track") else { continue };
        let Some(id) = tr.get("track_id").and_then(Value::as_i64).filter(|&id| id > 0) else { continue };
        let m_title = tr.get("track_name").and_then(Value::as_str).unwrap_or("");
        let m_artist = tr.get("artist_name").and_then(Value::as_str).unwrap_or("");
        if !target.matches_title(m_title) || !target.matches_artist(m_artist) {
            continue;
        }
        let dur = tr.get("track_length").and_then(Value::as_f64).filter(|&d| d > 0.0);
        let gap = match (dur, target.duration_secs) {
            (Some(theirs), Some(ours)) => {
                let g = (theirs - ours).abs();
                if g > 6.5 {
                    continue;
                }
                g
            }
            _ => 0.0,
        };
        if best.as_ref().is_none_or(|(g, _, _)| gap < *g) {
            let instrumental = tr.get("instrumental").and_then(Value::as_i64) == Some(1);
            best = Some((gap, id.to_string(), instrumental));
        }
    }
    best.map(|(_, id, instrumental)| (id, instrumental))
}

#[derive(Deserialize)]
struct MxmRichLine {
    ts: f64,
    te: f64,
    #[serde(default)]
    l: Vec<MxmRichChar>,
    #[serde(default)]
    x: String,
}

#[derive(Deserialize)]
struct MxmRichChar {
    c: String,
    o: f64,
}

pub(super) fn parse_musixmatch_richsync(raw: &str) -> Option<Lyrics> {
    let entries: Vec<MxmRichLine> = serde_json::from_str(raw).ok()?;
    let mut lines = Vec::with_capacity(entries.len());
    for entry in entries {
        let start_ms = (entry.ts.max(0.0) * 1000.0).round() as u32;
        let end_ms = (entry.te.max(entry.ts) * 1000.0).round() as u32;
        let mut words: Vec<LyricWord> = Vec::new();
        for (i, ch) in entry.l.iter().enumerate() {
            let trimmed = ch.c.trim();
            if trimmed.is_empty() {
                continue;
            }
            let w_start = ((entry.ts + ch.o).max(0.0) * 1000.0).round() as u32;
            let w_end = entry.l.get(i + 1).map(|n| ((entry.ts + n.o).max(0.0) * 1000.0).round() as u32).unwrap_or(end_ms).max(w_start);
            let space_after = entry.l.get(i + 1).is_some_and(|n| n.c == " " || n.c.starts_with(' ')) || ch.c.ends_with(' ');
            words.push(LyricWord { start_ms: w_start, end_ms: w_end, text: trimmed.to_owned(), space_after });
        }
        let text = if !entry.x.trim().is_empty() { entry.x.trim().to_owned() } else { join_words(&words) };
        lines.push(LyricLine { time_ms: Some(start_ms), end_ms: Some(end_ms), text, words, backing: Vec::new(), part: None });
    }
    let word_synced = lines.iter().any(|l| !l.words.is_empty());
    lines.sort_by_key(|l| l.time_ms);
    let out = Lyrics { lines, synced: true, word_synced, instrumental: false, source: LyricsSource::Musixmatch, link: None };
    (!out.is_empty()).then_some(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct LrclibItem {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

pub(super) struct TrackNorm {
    title: String,
    artists: Vec<String>,
    pub(super) duration_secs: Option<f64>,
}

impl TrackNorm {
    pub(super) fn of(track: &Track) -> Self {
        Self {
            title: norm(&track.title),
            artists: track.artists.iter().map(|a| norm(&a.name)).collect(),
            duration_secs: track.duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.0),
        }
    }

    pub(super) fn matches_title(&self, candidate: &str) -> bool {
        similar_norm(&self.title, &norm(candidate))
    }

    pub(super) fn matches_artist(&self, candidate: &str) -> bool {
        if self.artists.is_empty() || candidate.is_empty() {
            return true;
        }
        let other = norm(candidate);
        self.artists.iter().any(|a| similar_norm(a, &other))
    }

    pub(super) fn matches_lrclib(&self, item: &LrclibItem) -> bool {
        if let (Some(theirs), Some(ours)) = (item.duration.filter(|d| *d > 0.0), self.duration_secs)
            && (theirs - ours).abs() > 4.5
        {
            return false;
        }
        if !self.matches_title(item.track_name.as_deref().unwrap_or("")) {
            return false;
        }
        self.matches_artist(item.artist_name.as_deref().unwrap_or(""))
    }
}

fn norm(s: &str) -> String {
    let (mut kept, mut all, mut depth) = (String::new(), String::new(), 0u32);
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if c.is_alphanumeric() => {
                all.extend(c.to_lowercase());
                if depth == 0 {
                    kept.extend(c.to_lowercase());
                }
            }
            _ => {}
        }
    }
    if kept.is_empty() { all } else { kept }
}

fn similar_norm(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && (a == b || (a.chars().count() >= 4 && b.contains(a)) || (b.chars().count() >= 4 && a.contains(b)))
}

pub(super) fn lyrics_from_item(item: &LrclibItem) -> Option<Lyrics> {
    if item.instrumental {
        return Some(Lyrics { source: LyricsSource::Lrclib, ..Lyrics::instrumental() });
    }
    if let Some(src) = item.synced_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let parsed = Lyrics::from_lrc(src, LyricsSource::Lrclib);
        if parsed.synced {
            return Some(parsed);
        }
    }
    let plain = item.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty())?;
    let parsed = Lyrics::from_lrc(plain, LyricsSource::Lrclib);
    (!parsed.is_empty()).then_some(parsed)
}

pub(super) fn best_lrcred_hit<'a>(hits: &'a [lrcred::Hit], track: &Track) -> Option<&'a lrcred::Hit> {
    let target = TrackNorm::of(track);
    let gap = |h: &lrcred::Hit| match (h.duration, target.duration_secs) {
        (Some(t), Some(o)) => (t - o).abs(),
        _ => 0.0,
    };
    hits.iter()
        .filter(|h| lrcred::valid_isrc(&h.isrc))
        .filter(|h| target.matches_title(&h.title))
        .filter(|h| target.matches_artist(&h.artist))
        .filter(|h| h.duration.filter(|d| *d > 0.0).is_none() || target.duration_secs.is_none() || gap(h) <= 4.5)
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

pub(super) fn best_lrclib_match(items: &[LrclibItem], target: &TrackNorm) -> Option<Lyrics> {
    let mut plain: Option<Lyrics> = None;
    for item in items.iter().filter(|i| target.matches_lrclib(i)) {
        match lyrics_from_item(item) {
            Some(l) if l.synced || l.instrumental => return Some(l),
            Some(l) if plain.is_none() => plain = Some(l),
            _ => {}
        }
    }
    plain
}
