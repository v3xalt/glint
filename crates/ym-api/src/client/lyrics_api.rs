use std::sync::PoisonError;
use std::time::{Duration, Instant};

use reqwest::header::{AUTHORIZATION, USER_AGENT};
use serde_json::Value;

use super::lyrics_parse::{
    LrclibItem, MXM_NOKIA_DECOY, TrackNorm, accept_lyrics, best_lrclib_match, best_lrcred_hit, lyrics_from_item, musixmatch_is_decoy, parse_musixmatch_richsync,
    parse_spicy_payload, pick_musixmatch_track, pick_spicy_track_id,
};
use super::parse::{https, seg, unix_millis};
use super::{APP_UA, Client, LRCRED_SEEN_MAX, MAX_TEXT_BYTES, read_limited};
use crate::lrc::{Lyrics, LyricsProvider, LyricsSource};
use crate::models::{Track, lossy_vec, strip_nulls};
use crate::{Result, cover, lrcred, netease, sign};

const LRCLIB: &str = "https://lrclib.net/api";
const LRCRED: &str = lrcred::HOME;
const NETEASE: &str = netease::HOME;
const SPICY_API: &str = "https://api.spicylyrics.org";
const MXM_API: &str = "https://www.musixmatch.com/ws/1.1";
const MXM_APP_ID: &str = "web-desktop-app-v1.0";
const FOREIGN_TIMEOUT: Duration = Duration::from_secs(3);
const BLOCK_COOLDOWN: Duration = Duration::from_secs(10 * 60);

impl Client {
    fn provider_blocked(&self, name: &'static str) -> bool {
        let now = Instant::now();
        let guard = self.inner.blocked_until.lock().unwrap_or_else(PoisonError::into_inner);
        guard.get(name).is_some_and(|&until| now < until)
    }

    fn mark_provider_blocked(&self, name: &'static str) {
        let mut guard = self.inner.blocked_until.lock().unwrap_or_else(PoisonError::into_inner);
        guard.insert(name, Instant::now() + BLOCK_COOLDOWN);
    }

    /// Fetches lyrics from the enabled sources in the configured order. Yandex Music (or
    /// LRCLIB, when the user put it first) and the word-synced sources are asked at the same
    /// time, so a blocked foreign host does not hold up the rest; their answers are then read
    /// in priority order. A word-synced answer wins at once, otherwise the first synced answer
    /// is kept, and the first plain one is the last resort. When word-synced lyrics are not
    /// preferred, the sources are asked strictly in order and the first hit wins.
    pub async fn lyrics(&self, track: &Track) -> Result<Lyrics> {
        if !self.prefer_word_synced() {
            return Ok(self.lyrics_in_order(track).await.unwrap_or_default());
        }
        let providers = self.lyrics_providers();
        let at = |p: LyricsProvider| providers.iter().position(|x| *x == p).unwrap_or(usize::MAX);
        let on = |p: LyricsProvider| providers.contains(&p);
        let mut best_synced: Option<Lyrics> = None;
        let mut best_plain: Option<Lyrics> = None;

        let lrcred_ready = self.inner.lrcred_ua.read().unwrap_or_else(PoisonError::into_inner).is_some();
        let want_ym = on(LyricsProvider::Yandex);
        let want_lrcred = lrcred_ready && on(LyricsProvider::LrcRed);
        let want_spicy = on(LyricsProvider::SpicyLyrics);
        let want_mxm = on(LyricsProvider::Musixmatch);
        let want_netease = on(LyricsProvider::NetEase);
        let want_lrclib = on(LyricsProvider::Lrclib);
        // LRCLIB is normally the last fallback, but the first round follows the configured
        // order: when LRCLIB is ahead of Yandex Music, LRCLIB is asked first and Yandex waits.
        let lrclib_first = want_lrclib && at(LyricsProvider::Lrclib) < at(LyricsProvider::Yandex);

        let primary = if lrclib_first { LyricsProvider::Lrclib } else { LyricsProvider::Yandex };
        let primary_on = if lrclib_first { want_lrclib } else { want_ym };
        let primary_fut = async {
            match primary {
                LyricsProvider::Lrclib => self.lrclib_lyrics(track).await,
                _ if want_ym => self.yandex_lyrics_opt(track, "LRC").await,
                _ => None,
            }
        };
        let word_fut = async {
            let (lrcred, spicy, mxm, netease_res) = tokio::join!(
                async { if want_lrcred { self.lrcred_lyrics(track).await } else { None } },
                async { if want_spicy { self.spicy_lyrics(track).await } else { None } },
                async { if want_mxm { self.musixmatch_lyrics(track).await } else { None } },
                async { if want_netease { self.netease_lyrics(track).await } else { None } },
            );
            (lrcred, spicy, mxm, netease_res)
        };

        let any_word = want_lrcred || want_spicy || want_mxm || want_netease;
        let (primary_res, word_res) = if primary_on && any_word {
            tokio::pin!(primary_fut);
            tokio::pin!(word_fut);

            tokio::select! {
                found = &mut primary_fut => {
                    // The first source answered: if it already has synced lyrics, give the
                    // word-synced sources at most 1.2s to upgrade them, else wait up to 2.5s.
                    let grace = if found.as_ref().is_some_and(|l| l.synced || l.instrumental) {
                        Duration::from_millis(1200)
                    } else {
                        Duration::from_millis(2500)
                    };
                    let words = tokio::time::timeout(grace, &mut word_fut).await.ok();
                    (found, words)
                }
                words = &mut word_fut => {
                    if words.0.as_ref().is_some_and(|l| l.word_synced)
                        || words.1.as_ref().is_some_and(|l| l.word_synced)
                        || words.2.as_ref().is_some_and(|l| l.word_synced)
                        || words.3.as_ref().is_some_and(|l| l.word_synced)
                    {
                        (None, Some(words))
                    } else {
                        let found = primary_fut.await;
                        (found, Some(words))
                    }
                }
            }
        } else {
            let (found, words) = tokio::join!(primary_fut, async { if any_word { Some(word_fut.await) } else { None } });
            (found, words)
        };

        let mut first = Vec::with_capacity(5);
        if primary_on {
            first.push((primary, primary_res));
        }
        if let Some((lrcred, spicy, mxm, netease_res)) = word_res {
            if want_lrcred {
                first.push((LyricsProvider::LrcRed, lrcred));
            }
            if want_spicy {
                first.push((LyricsProvider::SpicyLyrics, spicy));
            }
            if want_mxm {
                first.push((LyricsProvider::Musixmatch, mxm));
            }
            if want_netease {
                first.push((LyricsProvider::NetEase, netease_res));
            }
        }
        first.sort_by_key(|(p, _)| at(*p));
        for (_, found) in first {
            if let Some(found) = found
                && let Some(done) = accept_lyrics(found, &mut best_synced, &mut best_plain)
            {
                return Ok(done);
            }
        }

        if let Some(synced) = best_synced {
            return Ok(synced);
        }

        // Nothing synced yet: ask the sources that were held back, in order.
        let ym_fut = async {
            if !want_ym {
                None
            } else if lrclib_first {
                self.yandex_lyrics_for_provider(track).await
            } else {
                self.yandex_lyrics_opt(track, "TEXT").await
            }
        };
        let lrclib_fut = async { if want_lrclib && !lrclib_first { self.lrclib_lyrics(track).await } else { None } };
        let (ym_res, lrclib_res) = tokio::join!(ym_fut, lrclib_fut);
        let mut fallback = Vec::with_capacity(2);
        if want_ym {
            fallback.push((LyricsProvider::Yandex, ym_res));
        }
        if want_lrclib && !lrclib_first {
            fallback.push((LyricsProvider::Lrclib, lrclib_res));
        }
        fallback.sort_by_key(|(p, _)| at(*p));
        for (_, found) in fallback {
            if let Some(found) = found {
                let _ = accept_lyrics(found, &mut best_synced, &mut best_plain);
            }
        }

        Ok(best_synced.or(best_plain).unwrap_or_default())
    }

    /// Fetches lyrics strictly in configured provider order, returning the first non-empty hit.
    async fn lyrics_in_order(&self, track: &Track) -> Option<Lyrics> {
        for provider in self.lyrics_providers() {
            let found = match provider {
                LyricsProvider::Yandex => self.yandex_lyrics_for_provider(track).await,
                LyricsProvider::Lrclib => self.lrclib_lyrics(track).await,
                LyricsProvider::LrcRed => self.lrcred_lyrics(track).await,
                LyricsProvider::SpicyLyrics => self.spicy_lyrics(track).await,
                LyricsProvider::Musixmatch => self.musixmatch_lyrics(track).await,
                LyricsProvider::NetEase => self.netease_lyrics(track).await,
                LyricsProvider::Unknown => None,
            };
            if let Some(found) = found
                && !found.is_empty()
            {
                return Some(found);
            }
        }
        None
    }

    /// Yandex Music's signed LRC, falling back to its plain TEXT endpoint when LRC has no words.
    async fn yandex_lyrics_for_provider(&self, track: &Track) -> Option<Lyrics> {
        let lrc = self.yandex_lyrics_opt(track, "LRC").await;
        if lrc.as_ref().is_some_and(|l| l.synced || l.instrumental) {
            return lrc;
        }
        self.yandex_lyrics_opt(track, "TEXT").await.or(lrc)
    }

    /// Yandex Music's signed `LRC` or plain `TEXT` endpoint, if a token is set.
    async fn yandex_lyrics_opt(&self, track: &Track, format: &str) -> Option<Lyrics> {
        if !self.has_token() || track.id.is_empty() {
            return None;
        }
        self.yandex_lyrics(&track.id, format).await.ok().flatten()
    }

    /// LRCLIB with the tight foreign-host timeout, or `None` while it is in cooldown.
    async fn lrclib_lyrics(&self, track: &Track) -> Option<Lyrics> {
        if self.provider_blocked("lrclib") {
            return None;
        }
        tokio::time::timeout(FOREIGN_TIMEOUT, self.lrclib(track)).await.ok().and_then(Result::ok).flatten()
    }

    /// lrc.red's word-timed lyrics, or `None` (off, blocked, no match, or any failure).
    async fn lrcred_lyrics(&self, track: &Track) -> Option<Lyrics> {
        if self.provider_blocked("lrcred") {
            return None;
        }
        let ua = self.inner.lrcred_ua.read().unwrap_or_else(PoisonError::into_inner).clone()?;
        if track.title.is_empty() || track.id.is_empty() {
            return None;
        }
        if let Some(seen) = self.inner.lrcred_seen.lock().unwrap_or_else(PoisonError::into_inner).get(track.id.as_str()) {
            return seen.clone();
        }
        let found = self.lrcred_lookup(track, &ua).await;
        match &found {
            Ok(found) => {
                let mut seen = self.inner.lrcred_seen.lock().unwrap_or_else(PoisonError::into_inner);
                if seen.len() >= LRCRED_SEEN_MAX {
                    seen.clear();
                }
                seen.insert(track.id.clone(), found.clone());
            }
            Err(_) => {
                self.mark_provider_blocked("lrcred");
            }
        }
        found.ok().flatten()
    }

    async fn lrcred_lookup(&self, track: &Track, ua: &str) -> Result<Option<Lyrics>> {
        let q = format!("{} {}", track.title, track.primary_artist()).trim().to_owned();
        let Some(body) = self.lrcred_get(ua, "/search.json", &[("q", q.as_str())]).await? else { return Ok(None) };
        let hits: Vec<lrcred::Hit> = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|mut v| {
                strip_nulls(&mut v);
                v.get_mut("hits").map(Value::take)
            })
            .map(lossy_vec)
            .unwrap_or_default();
        let Some(hit) = best_lrcred_hit(&hits, track) else { return Ok(None) };
        let Some(ttml) = self.lrcred_get(ua, &format!("/s/{}.ttml", hit.isrc), &[]).await? else { return Ok(None) };
        Ok(lrcred::parse_ttml(&String::from_utf8_lossy(&ttml)).map(|l| Lyrics { link: Some(lrcred::page_url(&hit.isrc)), ..l }))
    }

    async fn lrcred_get(&self, ua: &str, path: &str, query: &[(&str, &str)]) -> Result<Option<Vec<u8>>> {
        let resp = self.inner.http.get(format!("{LRCRED}{path}")).query(query).header(USER_AGENT, ua).timeout(FOREIGN_TIMEOUT).send().await?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        Ok(Some(read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await?))
    }

    async fn spicy_lyrics(&self, track: &Track) -> Option<Lyrics> {
        if self.provider_blocked("spicy") {
            return None;
        }
        let title = track.title.trim();
        let artist = track.primary_artist().trim();
        if title.is_empty() {
            return None;
        }
        let target = TrackNorm::of(track);
        let key = self.inner.spicy_key.read().unwrap_or_else(PoisonError::into_inner).clone();

        let mut query = vec![("title", title)];
        if !artist.is_empty() {
            query.push(("artist", artist));
        }
        let search_val = self.spicy_get("/v1/tracks/search", &query, key.as_deref()).await?;
        let track_id = pick_spicy_track_id(&search_val, &target)?;

        if let Some(body) = self.spicy_get(&format!("/v1/lyrics/{track_id}"), &[], key.as_deref()).await
            && let Some(parsed) = parse_spicy_payload(&body)
        {
            return Some(parsed);
        }

        let batch = self.spicy_query_id(&track_id, key.as_deref()).await?;
        parse_spicy_payload(&batch)
    }

    async fn spicy_get(&self, path: &str, query: &[(&str, &str)], key: Option<&str>) -> Option<Value> {
        let mut rb = self.inner.http.get(format!("{SPICY_API}{path}")).query(query).header(USER_AGENT, APP_UA).timeout(FOREIGN_TIMEOUT);
        if let Some(k) = key {
            rb = rb.header(AUTHORIZATION, format!("Bearer {k}"));
        }
        let Ok(resp) = rb.send().await else {
            self.mark_provider_blocked("spicy");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let body = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        serde_json::from_slice::<Value>(&body).ok()
    }

    async fn spicy_query_id(&self, track_id: &str, key: Option<&str>) -> Option<Value> {
        let payload = serde_json::json!({
            "queries": [{ "operation": "lyrics", "variables": { "id": track_id } }],
            "client": { "version": env!("CARGO_PKG_VERSION") }
        });
        let mut rb = self.inner.http.post(format!("{SPICY_API}/query")).header(USER_AGENT, APP_UA).header("X-mode", "2").json(&payload).timeout(FOREIGN_TIMEOUT);
        if let Some(k) = key {
            rb = rb.header(AUTHORIZATION, format!("Bearer {k}"));
        }
        let Ok(resp) = rb.send().await else {
            self.mark_provider_blocked("spicy");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let body = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        let val = serde_json::from_slice::<Value>(&body).ok()?;
        val.pointer("/queries/0/result/responseData").cloned().or(Some(val))
    }

    /// NetEase Cloud Music's `yrc` word timings, `lrc` lines or plain text, or `None` (off,
    /// blocked, no match, or any failure).
    async fn netease_lyrics(&self, track: &Track) -> Option<Lyrics> {
        if self.provider_blocked("netease") {
            return None;
        }
        let title = track.title.trim();
        if title.is_empty() {
            return None;
        }
        let artist = track.primary_artist().trim();
        let query = if artist.is_empty() { title.to_owned() } else { format!("{title} {artist}") };
        let Ok(resp) = self
            .inner
            .http
            .post(format!("{NETEASE}/api/cloudsearch/pc"))
            .header(USER_AGENT, APP_UA)
            .form(&[("s", query.as_str()), ("type", "1"), ("limit", "5")])
            .timeout(FOREIGN_TIMEOUT)
            .send()
            .await
        else {
            self.mark_provider_blocked("netease");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let search_body = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        let artists: Vec<&str> = track.artists.iter().map(|a| a.name.as_str()).collect();
        let song_id = netease::best_song_id(&search_body, title, &artists, track.duration_ms)?;

        let id = song_id.to_string();
        let Ok(resp) = self
            .inner
            .http
            .get(format!("{NETEASE}/api/song/lyric"))
            .query(&[("id", id.as_str()), ("lv", "1"), ("kv", "1"), ("tv", "1"), ("yv", "1"), ("rv", "1")])
            .header(USER_AGENT, APP_UA)
            .timeout(FOREIGN_TIMEOUT)
            .send()
            .await
        else {
            self.mark_provider_blocked("netease");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let lyric_body = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        netease::parse_lyrics(&lyric_body, song_id)
    }

    async fn yandex_lyrics(&self, track_id: &str, format: &str) -> Result<Option<Lyrics>> {
        let ts = unix_millis() / 1000;
        let signature = sign::lyrics_sign(track_id, ts);
        let ts = ts.to_string();
        let v = self.get(&format!("/tracks/{}/lyrics", seg(track_id)?), &[("format", format), ("timeStamp", &ts), ("sign", &signature)]).await?;
        let Some(url) = v.get("downloadUrl").and_then(Value::as_str).map(https) else { return Ok(None) };
        if !cover::is_trusted_host(&url) {
            return Ok(None);
        }
        let raw = self.fetch_text(&url).await?;
        let parsed = Lyrics::from_lrc(&raw, LyricsSource::Yandex);
        Ok((!parsed.is_empty()).then_some(parsed))
    }

    async fn musixmatch_token(&self) -> Option<String> {
        if self.provider_blocked("mxm") {
            return None;
        }
        {
            let guard = self.inner.mxm_token.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((tok, exp)) = guard.as_ref()
                && Instant::now() < *exp
            {
                return Some(tok.clone());
            }
        }
        let Ok(resp) = self
            .inner
            .http
            .get(format!("{MXM_API}/token.get"))
            .query(&[("app_id", MXM_APP_ID), ("format", "json")])
            .header(USER_AGENT, APP_UA)
            .timeout(FOREIGN_TIMEOUT)
            .send()
            .await
        else {
            self.mark_provider_blocked("mxm");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let bytes = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        if musixmatch_is_decoy(&bytes) {
            return None;
        }
        let val: Value = serde_json::from_slice(&bytes).ok()?;
        if val.pointer("/message/header/status_code").and_then(Value::as_i64) != Some(200) {
            return None;
        }
        let tok = val.pointer("/message/body/user_token").and_then(Value::as_str)?.trim().to_owned();
        if tok.is_empty() || tok.contains("UpgradeOnly") || tok.contains(MXM_NOKIA_DECOY) {
            return None;
        }
        *self.inner.mxm_token.lock().unwrap_or_else(PoisonError::into_inner) = Some((tok.clone(), Instant::now() + Duration::from_secs(12 * 60)));
        Some(tok)
    }

    /// Call one Musixmatch Web API method with the shared envelope checks. `None` covers transport
    /// failures (which start the block cooldown), non-200 responses, the `NOKIA` decoy payload and
    /// an expired token (whose cache is cleared).
    async fn musixmatch_call(&self, method: &str, token: &str, extra: &[(&str, &str)]) -> Option<Value> {
        let mut query = vec![("format", "json"), ("usertoken", token), ("app_id", MXM_APP_ID)];
        query.extend_from_slice(extra);
        let Ok(resp) = self.inner.http.get(format!("{MXM_API}/{method}")).query(&query).header(USER_AGENT, APP_UA).timeout(FOREIGN_TIMEOUT).send().await else {
            self.mark_provider_blocked("mxm");
            return None;
        };
        if !resp.status().is_success() {
            return None;
        }
        let bytes = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await.ok()?;
        if musixmatch_is_decoy(&bytes) {
            return None;
        }
        let val: Value = serde_json::from_slice(&bytes).ok()?;
        let code = val.pointer("/message/header/status_code").and_then(Value::as_i64).unwrap_or(0);
        if code == 401 {
            *self.inner.mxm_token.lock().unwrap_or_else(PoisonError::into_inner) = None;
            return None;
        }
        (code == 200).then_some(val)
    }

    async fn musixmatch_lyrics(&self, track: &Track) -> Option<Lyrics> {
        let title = track.title.trim();
        let artist = track.primary_artist().trim();
        if title.is_empty() {
            return None;
        }
        let token = self.musixmatch_token().await?;
        let mut search = vec![("q_track", title), ("f_has_lyrics", "1"), ("page_size", "5")];
        if !artist.is_empty() && !artist.eq_ignore_ascii_case("Unknown Artist") {
            search.push(("q_artist", artist));
        }
        let found = self.musixmatch_call("track.search", &token, &search).await?;
        let target = TrackNorm::of(track);
        let (track_id, instrumental) = pick_musixmatch_track(&found, &target)?;
        if instrumental {
            return Some(Lyrics { source: LyricsSource::Musixmatch, ..Lyrics::instrumental() });
        }

        // 1. Word-synced richsync JSON
        if let Some(val) = self.musixmatch_call("track.richsync.get", &token, &[("track_id", &track_id)]).await
            && let Some(rich_str) = val.pointer("/message/body/richsync/richsync_body").and_then(Value::as_str)
            && !rich_str.contains(MXM_NOKIA_DECOY)
            && let Some(parsed) = parse_musixmatch_richsync(rich_str)
        {
            return Some(parsed);
        }
        if self.provider_blocked("mxm") {
            return None;
        }

        // 2. Line-synced LRC subtitles
        if let Some(val) = self.musixmatch_call("track.subtitle.get", &token, &[("track_id", &track_id), ("subtitle_format", "lrc")]).await
            && let Some(lrc_str) = val.pointer("/message/body/subtitle/subtitle_body").and_then(Value::as_str)
            && !lrc_str.contains(MXM_NOKIA_DECOY)
        {
            let parsed = Lyrics::from_lrc(lrc_str, LyricsSource::Musixmatch);
            if parsed.synced && !parsed.is_empty() {
                return Some(parsed);
            }
        }
        None
    }

    async fn lrclib(&self, track: &Track) -> Result<Option<Lyrics>> {
        let title = track.title.as_str();
        let artist = track.primary_artist();
        if title.is_empty() {
            return Ok(None);
        }
        let secs = track.duration_ms.map(|ms| (ms / 1000).to_string());
        let album = track.album().map(|a| a.title.as_str()).unwrap_or("");
        let target = TrackNorm::of(track);

        let mut query: Vec<(&str, &str)> = vec![("track_name", title)];
        if !artist.is_empty() {
            query.push(("artist_name", artist));
        }
        if !album.is_empty() {
            query.push(("album_name", album));
        }
        if let Some(s) = secs.as_deref() {
            query.push(("duration", s));
        }
        if let Some(item) = self.lrclib_get("/get", &query).await?.and_then(|v| serde_json::from_value::<LrclibItem>(v).ok())
            && target.matches_lrclib(&item)
            && let Some(found) = lyrics_from_item(&item)
        {
            return Ok(Some(found));
        }

        let mut query = vec![("track_name", title)];
        if !artist.is_empty() {
            query.push(("artist_name", artist));
        }
        let items = self.lrclib_get("/search", &query).await?.map(lossy_vec::<LrclibItem>).unwrap_or_default();
        Ok(best_lrclib_match(&items, &target))
    }

    async fn lrclib_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        let resp = match self.inner.http.get(format!("{LRCLIB}{path}")).query(query).header(USER_AGENT, APP_UA).timeout(FOREIGN_TIMEOUT).send().await {
            Ok(r) => r,
            Err(e) => {
                self.mark_provider_blocked("lrclib");
                return Err(e.into());
            }
        };
        if !resp.status().is_success() {
            return Ok(None);
        }
        let body = read_limited(resp, MAX_TEXT_BYTES, |_, _| {}).await?;
        Ok(serde_json::from_slice::<Value>(&body).ok().map(|mut v| {
            strip_nulls(&mut v);
            v
        }))
    }
}
