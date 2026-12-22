use ym_api::Track;

use super::super::{APP_URL, DownloadState, Load, Page, PinnedItem, Session, Source, State, ToastKind};
use crate::i18n::{Lang, S};
use crate::net::{self, Backend};

impl State {
    pub fn log_mem(&self, reason: &str) {
        crate::diag_log::log_memory(reason, self.art.stats(), crate::fx::gpu_stats());
    }

    pub fn trim_hidden_memory(&mut self) {
        let keep = self.current().and_then(|t| State::cover_key(t.cover_template()));
        self.art.trim_hidden(keep.as_deref());
        crate::ui::blobs::clear_cache();
        if !self.settings.backdrop.on {
            self.backdrop = None;
        }
        crate::diag_log::trim_working_set();
    }
}

impl State {
    pub fn track_playable(&self, track: &Track) -> bool {
        track.is_available() || matches!(self.downloads.get(&track.id), Some(DownloadState::Done)) || (self.settings.fkcensor && self.fkcensor.has_track(&track.id))
    }

    pub fn downloads_settled(&self, tracks: &[Track]) -> bool {
        let mut any = false;
        for t in tracks {
            match self.downloads.get(&t.id) {
                Some(DownloadState::Done) => any = true,
                Some(DownloadState::Failed) if self.download_errors.get(&t.id).is_some_and(|f| f.lasting()) => {}
                _ if !self.track_playable(t) => {}
                _ => return false,
            }
        }
        any
    }

    pub fn download_why(&self, id: &str) -> Option<&'static str> {
        self.download_errors.get(id).map(|f| f.reason().get(self.lang))
    }

    pub(crate) fn wipe_downloads(&mut self) {
        self.downloads_gen = self.downloads_gen.wrapping_add(1);
        self.deleted_downloads.extend(self.downloads.keys().cloned());
        if let Some(store) = &self.download_store {
            let _ = store.clear();
        }
        self.downloads.clear();
        self.download_titles.clear();
        self.downloaded_tracks.clear();
        self.download_errors.clear();
        self.download_order.clear();
        self.download_activity = None;
    }

    pub fn clear_download_history(&mut self) {
        self.wipe_downloads();
        self.toast(self.tr(S::DownloadHistoryCleared));
    }

    pub fn error_toast(&mut self, e: &ym_api::Error) {
        #[cfg(feature = "tooling")]
        if matches!(self.backend, Backend::Fixture(_)) {
            return;
        }
        if matches!(e, ym_api::Error::Network(_)) || !self.network.online {
            return;
        }
        let text = net::describe(e, self.lang);
        self.push_toast(text, ToastKind::Error, None, 3.8);
    }

    pub fn mark_settings_dirty(&mut self) {
        self.apply_fade();
        self.apply_cache_limit();
        self.settings_dirty_at = Some(self.now);
    }

    fn apply_fade(&self) {
        if let Some(e) = &self.player.engine {
            e.set_fade_ms(self.settings.fade_ms);
        }
    }

    fn apply_cache_limit(&self) {
        if let Some(cache) = &self.cache {
            cache.set_max_bytes(self.settings.audio_cache_limit_mb.saturating_mul(1 << 20));
        }
    }

    fn sync_settings_fields(&mut self) {
        self.apply_cache_limit();
        self.settings.lang = Some(self.lang.code().into());
        self.settings.volume = self.player.volume;
        self.settings.shuffle = self.player.shuffle;
        self.settings.repeat = self.player.repeat;
        self.settings.eq_enabled = self.player.eq.enabled;
        self.settings.eq_preamp = self.player.eq.preamp_db;
        self.settings.eq_gains = self.player.eq.gains_db;
        self.settings.wave = self.wave_choice.clone();
        self.settings.pinned = self.pinned_items.iter().map(PinnedItem::setting).collect();
        self.apply_fade();
    }

    pub fn save_settings_now(&mut self) {
        self.sync_settings_fields();
        self.store.save(&self.settings);
        self.settings_dirty_at = None;
        self.save_playback_now();
    }

    pub fn save_settings_async(&mut self) {
        self.sync_settings_fields();
        self.store.save_settings_async(self.settings.clone());
        self.settings_dirty_at = None;
        self.save_playback_async();
    }

    pub fn apply_lrc(&mut self) {
        let contact = self.settings.word_lyrics.then_some(APP_URL);
        if let Backend::Live(c) = &self.backend {
            c.set_lrcred_contact(contact);
            c.set_lyrics_providers(self.settings.lyrics_provider_order());
            c.set_prefer_word_synced(self.settings.prefer_word_synced);
        }
        let usable = contact.is_some();
        if usable != self.lrc_usable {
            self.lrc_usable = usable;
            self.lyrics.for_track = None;
            self.load_lyrics_for_current();
        }
    }

    pub fn set_prefer_word_synced(&mut self, on: bool) {
        if self.settings.prefer_word_synced == on {
            return;
        }
        self.settings.prefer_word_synced = on;
        if let Backend::Live(c) = &self.backend {
            c.set_prefer_word_synced(on);
        }
        self.lyrics.for_track = None;
        self.load_lyrics_for_current();
        self.mark_settings_dirty();
    }

    pub fn set_quality(&mut self, quality: crate::store::QualityPref) {
        if self.settings.quality == quality {
            return;
        }
        self.settings.quality = quality;
        self.mark_settings_dirty();
        self.reload_current();
    }

    pub fn set_normalize_volume(&mut self, on: bool) {
        if self.settings.normalize_volume == on {
            return;
        }
        self.settings.normalize_volume = on;
        self.mark_settings_dirty();
        let cur_gain = self.current().map_or(1.0, |t| self.track_norm_gain(t));
        let next_gain = self.player.next.and_then(|(_, i)| self.player.queue.get(i)).map_or(1.0, |t| self.track_norm_gain(t));
        if let Some(e) = &self.player.engine {
            e.set_track_gain(cur_gain);
            e.set_next_track_gain(next_gain);
        }
    }

    pub fn set_crossfade_secs(&mut self, secs: u8) {
        let secs = secs.min(12);
        if self.settings.crossfade_secs == secs {
            return;
        }
        self.settings.crossfade_secs = secs;
        self.mark_settings_dirty();
        if let Some(e) = &self.player.engine {
            e.set_crossfade(secs);
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn set_output_device(&mut self, name: Option<String>) {
        let name = name.filter(|n| !n.trim().is_empty());
        if self.settings.output_device == name {
            return;
        }
        self.settings.output_device = name.clone();
        self.mark_settings_dirty();
        if let Some(e) = &self.player.engine {
            e.set_output_device(name);
        }
    }

    pub fn set_offline_mode(&mut self, on: bool) {
        if self.settings.offline_mode == on {
            return;
        }
        self.settings.offline_mode = on;
        self.mark_settings_dirty();
    }

    pub fn set_custom_cache_dir(&mut self, dir: Option<String>) {
        let dir = dir.map(|d| d.trim().to_owned()).filter(|d| !d.is_empty());
        if self.settings.custom_cache_dir == dir {
            return;
        }
        self.settings.custom_cache_dir = dir.clone();
        self.store.apply_cache_override(dir.as_deref());
        if let Some(root) = self.store.cache_root() {
            ym_audio::set_stream_dir(root.join("stream"));
        }
        let cache_limit = self.settings.audio_cache_limit_mb.saturating_mul(1 << 20);
        self.cache = self.store.cache_dir().and_then(|d| ym_audio::DiskCache::open(d, cache_limit).ok()).map(std::sync::Arc::new);
        self.download_store = self.store.downloads_dir().and_then(|d| crate::store::DownloadStore::open(d).ok()).map(std::sync::Arc::new);
        self.downloads.clear();
        if let Some(ds) = &self.download_store {
            for t in ds.tracks() {
                self.downloads.insert(t.track.id, DownloadState::Done);
            }
        }
        self.disk_usage.set((0, 0, 0, f64::NEG_INFINITY));
        self.disk_usage_busy.set(false);
        self.mark_settings_dirty();
        let text = self.tr(S::CacheFolderUpdated);
        self.toast(text);
    }

    pub fn open_yandex_url(&mut self, url: &str) -> bool {
        let stripped = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://")).unwrap_or(url.trim());
        let path = stripped.strip_prefix("music.yandex.ru").or_else(|| stripped.strip_prefix("music.yandex.com")).unwrap_or("");
        let clean = path.split(['?', '#']).next().unwrap_or("");
        let segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
        match segs.as_slice() {
            ["album", album_id, ..] if !album_id.is_empty() => {
                self.open_album(album_id);
                true
            }
            ["artist", artist_id, ..] if !artist_id.is_empty() => {
                self.open_artist(artist_id);
                true
            }
            ["users", uid_str, "playlists", kind_str, ..] => {
                if let (Ok(uid), Ok(kind)) = (uid_str.parse::<i64>(), kind_str.parse::<i64>()) {
                    self.open_playlist(uid, kind);
                    true
                } else {
                    false
                }
            }
            ["track", track_id, ..] if !track_id.is_empty() => {
                let b = self.backend.clone();
                let tid = (*track_id).to_owned();
                self.job(async move { b.tracks(&[tid]).await }, |s, _, res| {
                    if let Ok(tracks) = res
                        && !tracks.is_empty()
                    {
                        s.play_queue(tracks, 0, Source::Manual);
                    }
                });
                true
            }
            _ => false,
        }
    }

    pub fn set_word_lyrics(&mut self, on: bool) {
        self.settings.word_lyrics = on;
        self.apply_lrc();
        self.mark_settings_dirty();
    }

    pub fn set_fkcensor(&mut self, on: bool) {
        if self.settings.fkcensor == on {
            return;
        }
        self.settings.fkcensor = on;
        if on && let Backend::Live(client) = &self.backend {
            self.refresh_fkcensor(client.clone());
        }
        self.reapply_fkcensor();
        self.reload_current();
        self.mark_settings_dirty();
    }

    fn reapply_fkcensor(&mut self) {
        if self.settings.fkcensor
            && let Load::Ready(tracks) = &mut self.library.tracks
        {
            self.fkcensor.patch_tracks(tracks);
        }
        match self.detail.page.clone() {
            Some(Page::Album(id)) => self.open_album(&id),
            Some(Page::Artist(id)) => self.open_artist(&id),
            _ => {}
        }
    }

    pub(in crate::state) fn refresh_fkcensor(&mut self, client: ym_api::Client) {
        self.fkcensor_checked = self.now;
        let fkcensor = self.fkcensor.clone();
        self.job(async move { fkcensor.refresh(&client).await }, |s, _tx, changed| {
            if changed && s.settings.fkcensor {
                s.reapply_fkcensor();
                s.reload_current();
            }
        });
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        if let Backend::Live(c) = &self.backend {
            c.set_language(lang.code());
        }
        self.mark_settings_dirty();
        if self.session != Session::LoggedOut {
            self.reload_content();
        }
    }
}
