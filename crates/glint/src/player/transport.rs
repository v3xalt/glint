//! Wave stations, transport controls, queue editing and equaliser application.

use std::time::Duration;

use ym_api::{Track, WaveEvent};

use super::taper;
use crate::app::{FromName, Page, PlayingFrom, Source, State, Station};
use crate::i18n::S;
use crate::store::{Repeat, WaveTune};

/// How many tracks the queue keeps ahead of the playing one. A batch that lands
/// below this triggers the next fetch at once (see `top_up_queue`).
const WAVE_AHEAD: usize = 10;

impl State {
    pub fn start_wave(&mut self, preset: &str) {
        self.wave_choice = preset.to_owned();
        self.mark_settings_dirty();
        let seeds = self.wave_seeds(preset);
        let picked_name = if preset == "onyourwave" { None } else { self.wheel_wave(preset).map(|w| w.name.clone()) };
        self.wave_name = picked_name.clone();
        let label = match picked_name {
            Some(name) => FromName::Text(name),
            None => FromName::Word(crate::ui::wave_title(preset)),
        };
        self.wave_label = Some((S::WaveTitle, label, Some(Page::Home)));
        self.run_wave(preset);
        self.refresh_wheel_waves_for(&seeds, true);
    }

    /// Starts a wave seeded by one thing ([`Station`]) rather than one of My Wave's moods.
    pub fn start_station(&mut self, station: &Station, name: &str) {
        let id = station.id();
        let (kind, page) = match station {
            Station::Track(_) => (S::WaveByTrack, None),
            Station::Artist(a) => (S::WaveByArtist, Some(Page::Artist(a.clone()))),
            Station::Album(a) => (S::WaveByRelease, Some(Page::Album(a.clone()))),
            Station::Collection => (S::WaveByCollection, Some(Page::Library)),
        };
        if !self.network.online && matches!(station, Station::Collection) && self.play_offline_collection_fallback() {
            return;
        }
        self.wave_label = Some((kind, FromName::Text(name.to_owned()), page));
        self.run_wave(&id);
    }

    fn play_offline_collection_fallback(&mut self) -> bool {
        let mut tracks: Vec<Track> = self.download_order.iter().filter_map(|id| self.downloaded_tracks.get(id).cloned()).collect();
        if tracks.is_empty() {
            tracks.extend(self.downloaded_tracks.values().cloned());
        }
        if tracks.is_empty() {
            return false;
        }
        self.wave_label = None;
        self.play_all(tracks, true);
        let msg = match self.lang {
            crate::i18n::Lang::Ru => "Нет сети — включены скачанные треки",
            crate::i18n::Lang::En => "Offline — playing downloaded tracks",
        };
        self.toast(msg);
        true
    }

    pub fn wave_tune(&self, id: &str) -> WaveTune {
        self.settings.wave_tunes.get(id).copied().unwrap_or_else(|| WaveTune::of(id))
    }

    fn wave_knobs(&self, id: &str) -> Option<ym_api::WaveSettings> {
        WaveTune::applies(id).then(|| self.wave_tune(id).knobs())
    }

    fn wave_seeds(&self, id: &str) -> Vec<String> {
        self.wheel_wave(id).map(|w| w.seeds.clone()).unwrap_or_default()
    }

    fn run_wave(&mut self, preset: &str) {
        self.player.wave_gen += 1;
        let wave = self.player.wave_gen;
        self.player.wave_fetching = true;
        let (b, p) = (self.backend.clone(), preset.to_owned());
        let p2 = p.clone();
        let knobs = self.wave_knobs(preset);
        let seeds = self.wave_seeds(preset);
        self.job(async move { b.wave(&p2, &seeds, knobs, None, &[], None, 0).await }, move |s, _, res| {
            if s.player.wave_gen != wave {
                return;
            }
            s.player.wave_fetching = false;
            match res {
                Ok(wb) if !wb.batch.tracks.is_empty() => {
                    s.play_queue_skip_disliked(wb.batch.tracks, 0, Source::Wave { preset: p, batch: wb.batch.batch_id, session: wb.session, round: 1 });
                    if let Some((kind, name, page)) = s.wave_label.take() {
                        s.playing_from = Some(PlayingFrom { wave: true, kind, name, page });
                    }
                    s.wave_event(WaveEvent::RadioStarted, 0.0);
                }
                Ok(_) => {
                    let text = s.tr(S::Nothing);
                    s.toast(text);
                }
                Err(e) => {
                    let is_col = p == Station::Collection.id();
                    s.wave_label = None;
                    if is_col && s.play_offline_collection_fallback() {
                        return;
                    }
                    s.error_toast(&e);
                }
            }
        });
    }

    /// Keeps at least WAVE_AHEAD tracks ahead of the playing one, in any queue. A wave asks
    /// the service for the next batch. A manual queue (a playlist, an album, a list) has no
    /// more of its own left when it runs low, so it continues with a wave seeded by the
    /// playing track and is a wave queue from there. A cleared queue stays cleared.
    pub(super) fn top_up_queue(&mut self) {
        if self.player.queue_cleared || self.player.wave_fetching || self.now < self.player.queue_retry_at {
            return;
        }
        let remaining = self.player.queue.len().saturating_sub(self.player.index.map_or(0, |i| i + 1));
        if remaining > WAVE_AHEAD {
            return;
        }
        let (preset, session, round) = match self.player.source.clone() {
            Source::Wave { preset, session, round, .. } => (preset, session, round),
            Source::Manual => {
                let Some(cur) = self.current() else { return };
                (Station::Track(cur.id.clone()).id(), None, 0)
            }
        };
        let was_manual = matches!(self.player.source, Source::Manual);
        if self.player.queue.is_empty() {
            return;
        }
        self.player.wave_fetching = true;
        crate::diag_log::event("wave", &format!("topup start kind={} remaining={remaining} session={}", if was_manual { "manual" } else { "wave" }, session.is_some()));
        let wave = self.player.wave_gen;
        let after = self.player.queue.last().map(|t| t.id.clone());
        // The service wants the tracks already played (most recent last), not the upcoming
        // tail of the queue. Passing upcoming ids makes it answer with an empty batch.
        let played_end = self.player.index.unwrap_or(0).min(self.player.queue.len() - 1);
        let played_start = played_end.saturating_sub(9);
        let recent: Vec<String> = self.player.queue[played_start..=played_end].iter().map(|t| t.id.clone()).collect();
        let b = self.backend.clone();
        let knobs = self.wave_knobs(&preset);
        let seeds = self.wave_seeds(&preset);
        let asked = preset.clone();
        self.job(async move { b.wave(&preset, &seeds, knobs, session.as_deref(), &recent, after.as_deref(), round).await }, move |s, _, res| {
            if s.player.wave_gen != wave {
                crate::diag_log::event("wave", "topup discarded gen");
                return;
            }
            s.player.wave_fetching = false;
            let advance_pending = std::mem::take(&mut s.player.wave_advance_pending);
            if s.player.queue_cleared {
                return;
            }
            let is_asked_wave = matches!(&s.player.source, Source::Wave { preset, .. } if *preset == asked);
            if !is_asked_wave && !(was_manual && matches!(s.player.source, Source::Manual)) {
                return;
            }
            let wb = match res {
                Ok(wb) => wb,
                Err(e) => {
                    crate::diag_log::event("wave", &format!("topup err: {e}"));
                    s.player.queue_retry_at = s.now + 2.0;
                    return;
                }
            };
            let got_count = wb.batch.tracks.len();
            // Duplicates are only kept out of what is still ahead (from the playing track
            // on). A track played earlier can come round again: wave batches repeat those
            // a lot, and filtering against the whole queue starves the upcoming list.
            let from = s.player.index.unwrap_or(0).min(s.player.queue.len());
            let mut known: std::collections::HashSet<String> = s.player.queue[from..].iter().map(|t| t.id.clone()).collect();
            let mut fresh: Vec<Track> = Vec::new();
            for t in wb.batch.tracks {
                if s.track_playable(&t) && !s.is_disliked(&t.id) && known.insert(t.id.clone()) {
                    fresh.push(t);
                }
            }
            let fresh_count = fresh.len();
            if was_manual && matches!(s.player.source, Source::Manual) {
                // The manual queue ran low and the continuation batch landed: the queue
                // continues as a wave from here, so later top-ups use its session.
                if fresh_count > 0 {
                    let seed_name = s.player.queue.iter().find(|t| asked == Station::Track(t.id.clone()).id()).map(Track::full_title);
                    s.player.source = Source::Wave { preset: asked, batch: wb.batch.batch_id, session: wb.session, round: 1 };
                    // Name the wave above the cover, as a wave started from the menu/track does.
                    if s.playing_from.is_none()
                        && let Some(name) = seed_name
                    {
                        s.playing_from = Some(PlayingFrom { wave: true, kind: S::WaveByTrack, name: FromName::Text(name), page: None });
                    }
                }
            } else if let Source::Wave { batch: b, session: sid, round, .. } = &mut s.player.source {
                *b = wb.batch.batch_id;
                if wb.session.is_some() {
                    *sid = wb.session;
                }
                *round += 1;
            }
            crate::diag_log::event("wave", &format!("topup got={got_count} fresh={fresh_count}"));
            let was_idle = !s.player.playing && s.player.index.is_some_and(|i| i + 1 >= s.player.queue.len());
            s.player.queue.extend(fresh.iter().cloned());
            s.player.original.extend(fresh);
            let cur_idx = s.player.index.unwrap_or(0);
            let next_idx = s.next_playable_index(cur_idx, false);
            let remaining_after = s.player.queue.len().saturating_sub(s.player.index.map_or(0, |i| i + 1));
            if (was_idle || advance_pending)
                && let Some(ni) = next_idx
            {
                s.player.queue_empty_streak = 0;
                s.play_index(ni);
            } else if remaining_after <= WAVE_AHEAD && fresh_count > 0 {
                // Still short (skips during the fetch ate into the batch): fetch again now
                // instead of waiting for the queue to run down to the last tracks.
                s.player.queue_empty_streak = 0;
                s.top_up_queue();
            } else if remaining_after <= WAVE_AHEAD && s.player.queue_empty_streak < 2 {
                // A batch with nothing new: the session advances on every call, so the next
                // one may still bring tracks. Retry a couple of times before pausing.
                s.player.queue_empty_streak += 1;
                crate::diag_log::event("wave", &format!("topup empty streak={}", s.player.queue_empty_streak));
                s.top_up_queue();
            } else if fresh_count > 0 {
                s.player.queue_empty_streak = 0;
                s.player.queue_retry_at = 0.0;
                s.prefetch_next();
            } else {
                // Nothing new after several tries: pause refills briefly, then retry on the
                // next track instead of looping requests for the whole track.
                s.player.queue_retry_at = s.now + 2.0;
                s.prefetch_next_inner();
            }
        });
    }

    pub(super) fn wave_event(&mut self, event: WaveEvent, played_secs: f64) {
        let Source::Wave { preset, batch, session, .. } = self.player.source.clone() else { return };
        let Some(id) = self.current().map(|t| t.id.clone()) else { return };
        let b = self.backend.clone();
        self.job(async move { b.wave_feedback(&preset, session.as_deref(), event, &id, batch.as_deref(), played_secs).await }, |_, _, _| {});
    }

    pub fn toggle_pause(&mut self) {
        crate::haptic::light();
        if self.current().is_none() {
            if !self.player.queue.is_empty() {
                self.play_index(0);
            }
            return;
        }
        self.player.playing = !self.player.playing;
        self.playback_dirty = true;
        self.mark_ynison_dirty();
        if self.player.playing && self.player.resume_ms.is_some() && !self.player.loading {
            self.load_current();
            return;
        }
        if let Some(e) = &self.player.engine {
            e.set_paused(!self.player.playing);
        }
        if self.player.playing && !self.player.loading && self.player.pos_ms == 0 && self.player.engine.as_ref().is_some_and(|e| e.state().token.is_none()) {
            self.load_current();
        }
    }

    pub fn can_next(&self) -> bool {
        let p = &self.player;
        p.index.is_some_and(|i| i + 1 < p.queue.len() || p.repeat != Repeat::Off || !p.queue_cleared)
    }

    pub fn can_prev(&self) -> bool {
        let p = &self.player;
        p.index.is_some_and(|i| i > 0 || (p.repeat != Repeat::Off && !p.queue.is_empty()))
    }

    pub fn next(&mut self) {
        if !self.can_next() {
            return;
        }
        crate::haptic::medium();
        let skipped = self.player.pos_ms as f64 / 1000.0;
        self.wave_event(WaveEvent::Skip, skipped);
        let Some(i) = self.player.index else { return };
        if let Some(ni) = self.next_playable_index(i, false) {
            self.play_index(ni);
        } else if !self.player.queue_cleared {
            self.player.wave_advance_pending = true;
            self.top_up_queue();
        } else if let Some(ni) = self.next_playable_index(i, true) {
            self.play_index(ni);
        }
    }

    /// Moves off the playing track because it was disliked. Unlike `next`, this does not stop
    /// at the end of the queue: a disliked track must not keep playing just because it is last.
    /// With nothing after it, the queue refills ahead, repeat-all wraps, and otherwise playback stops.
    pub fn skip_current(&mut self) {
        let Some(i) = self.player.index else { return };
        let skipped = self.player.pos_ms as f64 / 1000.0;
        self.wave_event(WaveEvent::Skip, skipped);
        if let Some(ni) = self.next_playable_index(i, false) {
            self.play_index(ni);
        } else if !self.player.queue_cleared {
            self.player.wave_advance_pending = true;
            self.top_up_queue();
        } else if self.player.repeat == Repeat::All
            && let Some(ni) = self.next_playable_index(i, true)
        {
            self.play_index(ni);
        } else {
            self.player.token_seed += 1;
            self.player.token = self.player.token_seed;
            self.player.playing = false;
            self.player.loading = false;
            self.player.pos_ms = 0;
            self.player.next = None;
            self.player.next_audio = None;
            self.player.next_stream_data = None;
            self.player.next_loading = None;
            if let Some(e) = &self.player.engine {
                e.unqueue();
                e.stop();
            }
            self.playback_dirty = true;
        }
    }

    /// Returns the immediate `(previous, next)` tracks around the currently playing track
    /// for horizontal swipe carousels (respecting repeat wrap when queue has >1 track).
    pub fn adjacent_tracks(&self) -> (Option<&Track>, Option<&Track>) {
        let p = &self.player;
        let Some(i) = p.index else { return (None, None) };
        let wrap = p.repeat != Repeat::Off;
        let prev = self.prev_playable_index(i, wrap).and_then(|j| p.queue.get(j));
        let next = self.next_playable_index(i, wrap).and_then(|j| p.queue.get(j));
        (prev, next)
    }

    /// Always steps to the previous track in the queue (used by horizontal swipe carousels
    /// where visually sliding to the previous card should switch tracks even past 3.5s).
    pub fn prev_track_forced(&mut self) {
        if !self.can_prev() {
            return;
        }
        crate::haptic::medium();
        let Some(i) = self.player.index else { return };
        let wrap = self.player.repeat != Repeat::Off;
        if let Some(pi) = self.prev_playable_index(i, wrap) {
            self.play_index(pi);
        } else {
            self.seek_ms(0);
        }
    }

    pub fn prev(&mut self) {
        if !self.can_prev() {
            return;
        }
        crate::haptic::medium();
        let Some(i) = self.player.index else { return };
        if self.player.pos_ms > 3500 && !self.player.loading {
            self.seek_ms(0);
        } else if let Some(pi) = self.prev_playable_index(i, self.player.repeat != Repeat::Off) {
            self.play_index(pi);
        } else {
            self.seek_ms(0);
        }
    }

    pub fn seek_frac(&mut self, f: f32) {
        let dur = self.player.dur_ms;
        self.seek_ms((f.clamp(0.0, 1.0) as f64 * dur as f64) as u64);
    }

    pub fn seek_ms(&mut self, ms: u64) {
        if self.player.loading {
            return;
        }
        self.player.pos_ms = ms;
        self.playback_dirty = true;
        self.mark_ynison_dirty();
        if self.player.resume_ms.is_some() {
            self.player.resume_ms = Some(ms);
        } else if let Some(e) = &self.player.engine {
            e.seek(Duration::from_millis(ms));
            self.player.seek_hold = Some((ms, self.now));
        }
        self.lyrics.active = None;
        self.scroll_lyrics = true;
        self.sync_lives();
    }

    pub fn set_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        if v > 0.01 {
            self.player.unmuted_volume = v;
        }
        self.player.volume = v;
        if let Some(e) = &self.player.engine {
            e.set_volume(taper(v));
        }
        self.sync_lives();
        self.mark_settings_dirty();
    }

    pub fn toggle_mute(&mut self) {
        if self.player.volume > 0.001 {
            self.player.unmuted_volume = self.player.volume;
            self.set_volume(0.0);
        } else {
            let v = if self.player.unmuted_volume > 0.01 { self.player.unmuted_volume } else { 0.8 };
            self.set_volume(v);
        }
    }

    pub fn toggle_shuffle(&mut self) {
        self.player.shuffle = !self.player.shuffle;
        self.mark_settings_dirty();
        let Some(cur) = self.current().cloned() else { return };
        if self.player.shuffle {
            let rest: Vec<Track> = self.player.queue.iter().enumerate().filter(|(i, _)| Some(*i) != self.player.index).map(|(_, t)| t.clone()).collect();
            let mut q = vec![cur];
            q.extend(self.shuffled(rest));
            self.player.queue = q;
            self.player.index = Some(0);
        } else {
            let original = std::mem::take(&mut self.player.original);
            if let Some(i) = original.iter().position(|t| t.id == cur.id) {
                self.player.queue = original.clone();
                self.player.index = Some(i);
            }
            self.player.original = original;
        }
        self.invalidate_next();
    }

    pub fn cycle_repeat(&mut self) {
        self.player.repeat = self.player.repeat.next();
        self.mark_settings_dirty();
        self.mark_ynison_dirty();
        self.invalidate_next();
    }

    pub fn queue_next(&mut self, track: Track) {
        if self.player.queue.is_empty() {
            self.play_queue(vec![track], 0, Source::Manual);
            return;
        }
        let at = self.player.index.map_or(0, |i| i + 1);
        self.player.queue_cleared = false;
        self.player.queue.insert(at, track.clone());
        self.player.original.push(track);
        self.mark_ynison_dirty();
        let text = self.tr(S::PlayNextToast);
        self.toast(text);
        self.invalidate_next();
    }

    /// Puts a whole list after the playing track (`next`) or at the end of the queue, in order.
    pub fn queue_many(&mut self, tracks: Vec<Track>, next: bool) {
        if tracks.is_empty() {
            return;
        }
        if self.player.queue.is_empty() {
            self.play_queue_skip_disliked(tracks, 0, Source::Manual);
            return;
        }
        let at = if next { self.player.index.map_or(0, |i| i + 1) } else { self.player.queue.len() };
        self.player.queue_cleared = false;
        self.player.queue.splice(at..at, tracks.iter().cloned());
        self.player.original.extend(tracks);
        self.mark_ynison_dirty();
        let text = self.tr(if next { S::PlayNextToast } else { S::QueuedToast });
        self.toast(text);
        if next {
            self.invalidate_next();
        } else {
            self.prefetch_next();
        }
    }

    pub fn queue_last(&mut self, track: Track) {
        if self.player.queue.is_empty() {
            self.play_queue(vec![track], 0, Source::Manual);
            return;
        }
        self.player.queue_cleared = false;
        self.player.queue.push(track.clone());
        self.player.original.push(track);
        self.mark_ynison_dirty();
        let text = self.tr(S::QueuedToast);
        self.toast(text);
        self.prefetch_next();
    }

    /// Drops an upcoming track from the queue (the playing one and the played ones stay).
    pub fn remove_from_queue(&mut self, i: usize) {
        if Some(i) <= self.player.index || i >= self.player.queue.len() {
            return;
        }
        let gone = self.player.queue.remove(i);
        self.player.original.retain(|t| t.id != gone.id);
        self.mark_ynison_dirty();
        self.invalidate_next();
    }

    /// Clears all upcoming tracks after the currently playing one.
    pub fn clear_up_next(&mut self) {
        let Some(cur) = self.player.index else { return };
        if cur + 1 >= self.player.queue.len() {
            return;
        }
        self.player.queue.truncate(cur + 1);
        self.player.queue_cleared = true;
        let kept: std::collections::HashSet<&str> = self.player.queue.iter().map(|t| t.id.as_str()).collect();
        self.player.original.retain(|t| kept.contains(t.id.as_str()));
        self.mark_ynison_dirty();
        self.invalidate_next();
        let text = self.tr(S::QueueCleared);
        self.toast(text);
    }

    pub fn stop_all(&mut self) {
        self.finish_listen();
        if let Some(e) = &self.player.engine {
            e.stop();
        }
        self.player.queue.clear();
        self.player.original.clear();
        self.player.index = None;
        self.player.playing = false;
        self.player.loading = false;
        self.player.wave_advance_pending = false;
        self.player.wave_gen += 1;
        self.player.wave_fetching = false;
        self.player.queue_cleared = false;
        self.player.pos_ms = 0;
        self.player.dur_ms = 0;
        self.player.next = None;
        self.player.next_audio = None;
        self.player.next_loading = None;
        self.player.current_audio = None;
        self.player.resume_ms = None;
        self.player.seek_hold = None;
        self.playback_dirty = true;
        self.player.token = self.player.token_seed + 1;
        self.player.token_seed += 1;
        self.lyrics = Default::default();
        self.lyrics_gen = self.lyrics_gen.wrapping_add(1);
        self.palette_key = None;
        self.palette_tpl = None;
    }

    pub fn set_loudness_normalization(&mut self, on: bool) {
        if self.settings.loudness_normalization == on {
            return;
        }
        self.settings.loudness_normalization = on;
        if let Some(e) = &self.player.engine {
            e.set_loudness_normalization(on);
        }
        self.mark_settings_dirty();
    }

    pub fn apply_eq(&mut self) {
        if let Some(e) = &self.player.engine {
            e.set_eq(&self.player.eq);
        }
        self.mark_settings_dirty();
    }
}
