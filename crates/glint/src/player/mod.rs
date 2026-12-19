//! Playback: the queue, shuffle and repeat, gapless hand-over to the next track, the endless
//! Wave, offline downloads and per-frame sync into UI state.

mod downloads;
mod sync;
mod transport;

use std::time::Duration;

use ym_api::{Track, WaveEvent};
use ym_audio::{Engine, Event, LoadHint, TrackLoudness};

use crate::app::{DownloadState, Source, State};
use crate::i18n::S;
use crate::net::{self, StreamAudio};
use crate::store::Repeat;

pub use sync::Listen;

/// Slider position (0..1) to the gain the engine plays at (linear in dB over a 40 dB range).
pub fn taper(p: f32) -> f32 {
    const RANGE_DB: f32 = 40.0;
    if !p.is_finite() || p <= 0.0 {
        return 0.0;
    }
    let p = p.min(1.0);
    10f32.powf(-RANGE_DB * (1.0 - p) / 20.0) * (p / 0.04).min(1.0)
}

pub fn fmt_time(ms: u64) -> String {
    let mut out = String::with_capacity(8);
    write_time(&mut out, ms / 1000);
    out
}

/// Writes `h:mm:ss` (when an hour or longer) or `m:ss` into `out` without allocating another string.
pub(super) fn write_time(out: &mut String, secs: u64) {
    use std::fmt::Write as _;
    if secs >= 3600 {
        let _ = write!(out, "{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60);
    } else {
        let _ = write!(out, "{}:{:02}", secs / 60, secs % 60);
    }
}

fn hint(ext: &str, duration_ms: Option<u64>) -> LoadHint {
    let h = LoadHint::default().ext(ext);
    match duration_ms {
        Some(ms) if ms > 0 => h.duration(Duration::from_millis(ms)),
        _ => h,
    }
}

fn playback_hint(track: &Track, ext: &str, duration_ms: Option<u64>) -> LoadHint {
    let h = hint(ext, duration_ms);
    let loudness = match track.r128.and_then(|r| r.i.zip(r.tp)) {
        Some((i, tp)) if i.is_finite() && tp.is_finite() => Some(TrackLoudness { integrated_lufs: i, true_peak_dbtp: tp }),
        _ => None,
    };
    match loudness {
        Some(l) => h.loudness(l),
        None => h,
    }
}

impl State {
    fn engine_ready(&mut self) -> bool {
        if self.headless || self.player.engine_failed {
            return false;
        }
        if self.player.engine.is_some() {
            return true;
        }
        if self.player.engine_init {
            return false;
        }
        let Some(app) = self.app.clone() else { return false };
        self.player.engine_init = true;
        self.job(
            async move {
                tokio::task::spawn_blocking(move || {
                    Engine::new(move |ev| {
                        let app = app.clone();
                        app.update(move |s, tx| {
                            let was = s.track_mark();
                            s.on_audio_event(ev);
                            s.animate_if_moved(tx, &was);
                        });
                    })
                })
                .await
                .ok()
                .and_then(Result::ok)
            },
            |s, _, engine| {
                s.player.engine_init = false;
                if let Some(engine) = engine {
                    engine.set_volume(taper(s.player.volume));
                    engine.set_eq(&s.player.eq);
                    engine.set_loudness_normalization(s.settings.loudness_normalization);
                    if let Some(p) = s.player.pending_load.take()
                        && p.token == s.player.token
                    {
                        engine.load(p.token, p.data, p.hint, s.player.playing, p.start);
                    }
                    #[cfg(target_os = "android")]
                    let engine = crate::desktop::android::register_engine(engine);
                    s.player.engine = Some(engine);
                    if s.player.sim_started {
                        s.prefetch_next();
                    }
                } else {
                    // A route change can temporarily leave Android without an output.
                    // Let the next track load try again.
                    s.player.engine_failed = !cfg!(target_os = "android");
                    s.player.pending_load = None;
                    let text = s.tr(S::NoAudioDevice);
                    s.toast(text);
                }
            },
        );
        false
    }

    fn rand(&mut self) -> u64 {
        let mut x = self.now.to_bits() ^ ((self.player.token_seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.player.token_seed = self.player.token_seed.wrapping_add(1);
        x
    }

    pub(super) fn shuffled(&mut self, mut items: Vec<Track>) -> Vec<Track> {
        for i in (1..items.len()).rev() {
            let j = (self.rand() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
        items
    }

    /// Replaces the queue with `tracks` and starts at `start` (allowing a disliked track when
    /// explicitly chosen by the user).
    pub fn play_queue(&mut self, tracks: Vec<Track>, start: usize, source: Source) {
        self.play_queue_inner(tracks, start, source, true);
    }

    /// Replaces the queue with `tracks` and starts at the first non-disliked track from `start`
    /// (used when starting an album, playlist, wave, or list playback as a whole).
    pub fn play_queue_skip_disliked(&mut self, tracks: Vec<Track>, start: usize, source: Source) {
        self.play_queue_inner(tracks, start, source, false);
    }

    fn play_queue_inner(&mut self, tracks: Vec<Track>, start: usize, source: Source, allow_disliked_start: bool) {
        let start = tracks.iter().take(start).filter(|t| self.track_playable(t)).count();
        let tracks: Vec<Track> = tracks.into_iter().filter(|t| self.track_playable(t)).collect();
        if tracks.is_empty() {
            let text = self.tr(S::NotAvailable);
            self.toast(text);
            return;
        }
        let mut start = start.min(tracks.len() - 1);
        if !allow_disliked_start
            && self.is_disliked(&tracks[start].id)
            && let Some(i) = (start + 1..tracks.len()).chain(0..start).find(|&i| !self.is_disliked(&tracks[i].id))
        {
            start = i;
        }
        self.playing_from = None;
        self.player.resume_ms = None;
        self.player.wave_advance_pending = false;
        // A new queue: batches fetched for the previous one must not land in this one.
        // Clearing the fetching flag here matters: the stale completion returns early on the
        // generation mismatch and would otherwise leave it set, wedging every later refill.
        self.player.wave_gen += 1;
        self.player.wave_fetching = false;
        self.player.queue_cleared = false;
        self.player.queue_empty_streak = 0;
        self.player.fail_streak = 0;
        self.player.original = tracks.clone();
        self.player.source = source;
        if self.player.shuffle {
            let first = tracks[start].clone();
            let rest: Vec<Track> = tracks.into_iter().enumerate().filter(|(i, _)| *i != start).map(|(_, t)| t).collect();
            let mut q = vec![first];
            q.extend(self.shuffled(rest));
            self.player.queue = q;
            self.player.index = Some(0);
        } else {
            self.player.queue = tracks;
            self.player.index = Some(start);
        }
        self.load_current();
    }

    pub fn play_index(&mut self, index: usize) {
        self.player.fail_streak = 0;
        self.play_index_inner(index);
    }

    fn play_index_inner(&mut self, index: usize) {
        if index >= self.player.queue.len() {
            return;
        }
        if self.player.index != Some(index) {
            self.player.resume_ms = None;
        }
        self.player.wave_advance_pending = false;
        // The player shows the new track at once: its cover, title and artists don't wait for
        // the audio, which follows as soon as it has loaded.
        self.player.index = Some(index);
        self.load_current();
    }

    /// Fetches the current track again when its audio source changes (e.g. FkCensor toggled).
    pub fn reload_current(&mut self) {
        if self.player.index.is_none() || self.player.resume_ms.is_some() {
            return;
        }
        let playing = self.player.playing;
        self.player.resume_ms = Some(self.player.pos_ms);
        self.load_current();
        self.player.playing = playing;
    }

    pub(super) fn load_current(&mut self) {
        let Some(track) = self.current().cloned() else { return };
        self.player.token_seed += 1;
        let token = self.player.token_seed;
        self.player.token = token;
        self.player.next = None;
        self.player.next_audio = None;
        self.player.next_stream_data = None;
        self.player.next_loading = None;
        self.player.stream_data = None;
        self.player.pending_load = None;
        self.player.buffered_frac = 0.0;
        if let Some(e) = &self.player.engine {
            e.unqueue();
            e.stop();
        }
        self.player.loading = true;
        self.player.playing = true;
        self.player.seek_hold = None;
        let start = self.player.resume_ms.take().unwrap_or(0);
        self.player.pos_ms = start;
        self.player.dur_ms = track.duration_ms.unwrap_or(0);
        self.player.current_audio = None;
        self.player.sim_started = false;
        self.on_track_changed(&track);
        #[cfg(feature = "tooling")]
        if matches!(self.backend, net::Backend::Fixture(_)) {
            self.player.loading = false;
            self.player.buffered_frac = 1.0;
            self.player.current_audio = Some(net::fixture_playing_quality(&track, self.settings.quality));
            self.remember_max_quality(track.id.clone(), net::fixture_max_quality(&track));
            return;
        }
        self.engine_ready();
        let (b, q, downloads, fkcensor, fkcensor_on) =
            (self.backend.clone(), self.settings.quality.api(), self.download_store.clone(), self.fkcensor.clone(), self.settings.fkcensor);
        self.job(async move { b.audio_stream(&track, q, downloads, &fkcensor, fkcensor_on).await }, move |s, _, res| s.on_audio(token, q, res, start));
    }

    pub(super) fn remember_max_quality(&mut self, id: String, quality: net::StreamQuality) {
        if self.track_max_quality.len() >= 128 && !self.track_max_quality.contains_key(&id) {
            let cur = self.current().map(|t| t.id.clone());
            self.track_max_quality.retain(|k, _| Some(k) == cur.as_ref());
        }
        self.track_max_quality.insert(id, quality);
    }

    pub(super) fn probe_max_quality(&mut self, track: &Track) {
        if self.track_max_quality.contains_key(&track.id) || !self.max_quality_jobs.insert(track.id.clone()) {
            return;
        }
        let b = self.backend.clone();
        let t = track.clone();
        let id = track.id.clone();
        self.job(async move { b.max_quality(&t).await }, move |s, _, quality| {
            s.max_quality_jobs.remove(&id);
            if let Some(quality) = quality {
                s.remember_max_quality(id, quality);
            }
        });
    }

    fn on_track_changed(&mut self, track: &Track) {
        self.playback_dirty = true;
        self.mark_ynison_dirty();
        self.finish_listen();
        self.listen = Some(Listen::of(track));
        self.listening_history.retain(|old| old.id != track.id);
        self.listening_history.insert(0, track.clone());
        self.listening_history.truncate(30);
        self.lyrics.active = None;
        self.lyrics.user_scroll_at = None;
        self.scroll_lyrics = true;
        self.load_lyrics_for_current();
        if self.settings.quality != crate::store::QualityPref::Best || !self.player.loading {
            self.probe_max_quality(track);
        }
        if let Some(key) = State::cover_key(track.cover_template()) {
            self.art.pixels(&key);
        }
        // A track can change while no frame is coming (the app is at rest, or the screen is
        // locked on Android), so tell the tray and the media card right here. It only sends
        // what changed since the last push.
        self.sync_desktop();
    }

    pub fn on_audio(&mut self, token: u64, requested: ym_api::Quality, res: net::Result<StreamAudio>, start_ms: u64) {
        if token != self.player.token {
            return;
        }
        self.player.loading = false;
        match res {
            Ok(a) => {
                self.player.fail_streak = 0;
                self.player.current_audio = Some(a.quality);
                self.player.buffered_frac = a.data.buffered_frac();
                self.player.stream_data = Some(a.data.clone());
                if let Some(t) = self.current().cloned() {
                    if a.clean {
                        self.clean_tracks.insert(t.id.clone());
                    }
                    if requested == ym_api::Quality::Best && !a.from_disk && !a.clean {
                        self.remember_max_quality(t.id, a.quality);
                    } else {
                        self.probe_max_quality(&t);
                    }
                }
                let dur = self.current().and_then(|t| t.duration_ms);
                let h = self.current().map_or_else(|| hint(a.ext, dur), |t| playback_hint(t, a.ext, dur));
                let playing = self.player.playing;
                if self.engine_ready()
                    && let Some(e) = &self.player.engine
                {
                    e.load(token, a.data.clone(), h, playing, Duration::from_millis(start_ms));
                } else if self.player.engine_init {
                    self.player.pending_load = Some(crate::app::PendingLoad { token, data: a.data.clone(), hint: h, start: Duration::from_millis(start_ms) });
                }
                if self.settings.stage.waveform {
                    self.measure_waveform(a.data, a.ext, dur);
                }
                self.player.sim_started = true;
                self.wave_event(WaveEvent::TrackStarted, 0.0);
                // Keep the queue topped up from the start of the track, not only near its end.
                self.top_up_queue();
                // Short tracks prefetch immediately; longer tracks defer until the final 18 s in
                // `tick_player` so two streams do not compete for bandwidth.
                if self.player.dur_ms == 0 || self.player.dur_ms.saturating_sub(start_ms) <= 18_000 {
                    self.prefetch_next();
                }
            }
            Err(e) => {
                self.error_toast(&e);
                if matches!(e, ym_api::Error::Network(_))
                    && let Some(i) = self.next_downloaded()
                {
                    self.play_index(i);
                    return;
                }
                self.skip_failed();
            }
        }
    }

    fn measure_waveform(&mut self, data: ym_audio::AudioData, ext: &'static str, dur: Option<u64>) {
        // Skip whole-file waveform decode for very long mixes or huge lossless files (> 20 min or > 128 MiB).
        const MAX_WAVE_DURATION_MS: u64 = 20 * 60 * 1000;
        const MAX_WAVE_BYTES: u64 = 128 << 20;
        if dur.is_some_and(|ms| ms > MAX_WAVE_DURATION_MS) || data.byte_len() > MAX_WAVE_BYTES {
            return;
        }
        let Some(id) = self.current().map(|t| t.id.clone()) else { return };
        if self.waveforms.contains_key(&id) || !self.waveform_jobs.insert(id.clone()) {
            return;
        }
        let h = hint(ext, dur);
        self.job(
            async move {
                tokio::task::spawn_blocking(move || {
                    if !data.wait_complete() || data.byte_len() > MAX_WAVE_BYTES {
                        return None;
                    }
                    ym_audio::waveform(data, &h, crate::fx::WAVE_N).ok()
                })
                .await
                .ok()
                .flatten()
            },
            move |s, _, wave| {
                s.waveform_jobs.remove(&id);
                let Some(wave) = wave else { return };
                if s.waveforms.len() >= 64 {
                    let cur = s.current().map(|t| t.id.clone());
                    s.waveforms.retain(|k, _| Some(k) == cur.as_ref());
                }
                s.waveforms.insert(id, wave.into());
            },
        );
    }

    pub(super) fn next_playable_index(&self, from: usize, wrap: bool) -> Option<usize> {
        let q = &self.player.queue;
        if let Some(j) = (from + 1..q.len()).find(|&j| !self.is_disliked(&q[j].id)) {
            return Some(j);
        }
        if wrap {
            return (0..from.min(q.len())).find(|&j| !self.is_disliked(&q[j].id));
        }
        None
    }

    pub(super) fn prev_playable_index(&self, from: usize, wrap: bool) -> Option<usize> {
        let q = &self.player.queue;
        if let Some(j) = (0..from.min(q.len())).rev().find(|&j| !self.is_disliked(&q[j].id)) {
            return Some(j);
        }
        if wrap && from + 1 < q.len() {
            return (from + 1..q.len()).rev().find(|&j| !self.is_disliked(&q[j].id));
        }
        None
    }

    fn next_downloaded(&self) -> Option<usize> {
        let cur = self.player.index?;
        (cur + 1..self.player.queue.len())
            .find(|&i| !self.is_disliked(&self.player.queue[i].id) && matches!(self.downloads.get(&self.player.queue[i].id), Some(DownloadState::Done)))
    }

    fn skip_failed(&mut self) {
        self.player.fail_streak = self.player.fail_streak.saturating_add(1);
        if self.player.fail_streak >= 3 {
            self.player.playing = false;
            return;
        }
        let cur = self.player.index.unwrap_or(0);
        if let Some(ni) = self.next_playable_index(cur, false) {
            self.play_index_inner(ni);
        } else {
            self.player.playing = false;
        }
    }

    fn next_index(&self) -> Option<usize> {
        let p = &self.player;
        let i = p.index?;
        match p.repeat {
            Repeat::One => Some(i),
            Repeat::All => self.next_playable_index(i, true),
            Repeat::Off => self.next_playable_index(i, false),
        }
    }

    pub(super) fn invalidate_next(&mut self) {
        self.player.next = None;
        self.player.next_audio = None;
        self.player.next_stream_data = None;
        self.player.next_loading = None;
        if let Some(e) = &self.player.engine {
            e.unqueue();
        }
        self.prefetch_next();
    }

    pub(super) fn prefetch_next(&mut self) {
        // Top the queue up even when the next track is already prefetched or this one
        // still has a while to play: the queue depth does not wait for the 18 s window.
        self.top_up_queue();
        self.prefetch_next_inner();
    }

    pub(super) fn prefetch_next_inner(&mut self) {
        if self.player.engine.is_none() || self.player.next.is_some() || self.player.next_loading.is_some() || !self.player.sim_started {
            return;
        }
        if self.player.dur_ms > 0 && self.player.dur_ms.saturating_sub(self.player.pos_ms) > 18_000 {
            return;
        }
        let Some(ni) = self.next_index() else { return };
        let Some(track) = self.player.queue.get(ni).cloned() else { return };
        if !self.track_playable(&track) {
            return;
        }
        self.player.token_seed += 1;
        let token = self.player.token_seed;
        self.player.next_loading = Some(token);
        let parent = self.player.token;
        let (b, q, downloads, fkcensor, fkcensor_on) =
            (self.backend.clone(), self.settings.quality.api(), self.download_store.clone(), self.fkcensor.clone(), self.settings.fkcensor);
        self.job(async move { b.audio_stream(&track, q, downloads, &fkcensor, fkcensor_on).await }, move |s, _, res| s.on_next_audio(parent, token, ni, q, res));
    }

    fn on_next_audio(&mut self, parent: u64, token: u64, index: usize, requested: ym_api::Quality, res: net::Result<StreamAudio>) {
        if self.player.token != parent || self.player.next_loading != Some(token) {
            return;
        }
        self.player.next_loading = None;
        let Ok(a) = res else { return };
        if let Some(t) = self.player.queue.get(index).cloned() {
            if a.clean {
                self.clean_tracks.insert(t.id.clone());
            }
            if requested == ym_api::Quality::Best && !a.from_disk && !a.clean {
                self.remember_max_quality(t.id, a.quality);
            }
        }
        let dur = self.player.queue.get(index).and_then(|t| t.duration_ms);
        let h = self.player.queue.get(index).map_or_else(|| hint(a.ext, dur), |t| playback_hint(t, a.ext, dur));
        if let Some(e) = &self.player.engine {
            self.player.next_stream_data = Some(a.data.clone());
            e.enqueue(token, a.data, h);
            self.player.next = Some((token, index));
            self.player.next_audio = Some(a.quality);
        }
    }

    pub fn on_audio_event(&mut self, ev: Event) {
        match ev {
            Event::Advanced { token } => {
                if let Some((nt, ni)) = self.player.next
                    && nt == token
                {
                    let played = self.player.dur_ms as f64 / 1000.0;
                    self.wave_event(WaveEvent::TrackFinished, played);
                    self.player.next = None;
                    self.player.current_audio = self.player.next_audio.take();
                    self.player.stream_data = self.player.next_stream_data.take();
                    self.player.buffered_frac = self.player.stream_data.as_ref().map_or(1.0, ym_audio::AudioData::buffered_frac);
                    self.player.token = token;
                    self.player.index = Some(ni);
                    self.player.pos_ms = 0;
                    if let Some(t) = self.current().cloned() {
                        self.player.dur_ms = t.duration_ms.unwrap_or(0);
                        self.on_track_changed(&t);
                    }
                    if self.sleep_end_of_track {
                        self.sleep_end_of_track = false;
                        self.player.playing = false;
                        self.playback_dirty = true;
                        if let Some(e) = &self.player.engine {
                            e.set_paused(true);
                        }
                        let text = self.tr(S::SleepPaused);
                        self.toast(text);
                    } else {
                        self.wave_event(WaveEvent::TrackStarted, 0.0);
                        self.prefetch_next();
                    }
                }
            }
            Event::Ended { token } => {
                if token == self.player.token {
                    self.handle_end();
                }
            }
            Event::Error { token, message: _ } => {
                if token == self.player.token {
                    let text = self.tr(S::PlaybackFailed);
                    self.toast(text);
                    self.skip_failed();
                } else if self.player.next.is_some_and(|(t, _)| t == token) {
                    self.player.next = None;
                    self.player.next_audio = None;
                }
            }
            Event::DeviceError(m) => self.toast(m),
        }
        // Engine events can stop playback (the queue ran out, the track failed) while no frame
        // is coming, and the media card must learn about it right away.
        self.sync_desktop();
    }

    fn handle_end(&mut self) {
        let finished = self.player.dur_ms as f64 / 1000.0;
        self.wave_event(WaveEvent::TrackFinished, finished);
        if self.sleep_end_of_track {
            self.sleep_end_of_track = false;
            self.player.playing = false;
            self.player.pos_ms = 0;
            self.playback_dirty = true;
            if let Some(e) = &self.player.engine {
                e.stop();
            }
            let text = self.tr(S::SleepPaused);
            self.toast(text);
            return;
        }
        match self.next_index() {
            Some(i) => self.play_index(i),
            None => {
                if !self.player.queue_cleared && !self.player.wave_fetching {
                    self.player.playing = false;
                    self.top_up_queue();
                } else {
                    self.player.playing = false;
                    self.player.pos_ms = 0;
                    if let Some(e) = &self.player.engine {
                        e.stop();
                    }
                }
            }
        }
    }
}
