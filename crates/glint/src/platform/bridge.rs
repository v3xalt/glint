use std::time::Instant;

use super::{Command, Desktop, Playback};
use crate::app::State;

pub const DESKTOP_AFTER_S: f64 = 0.4;
impl State {
    fn ensure_desktop(&mut self) {
        if self.headless || self.desktop.is_some() {
            return;
        }
        if self.now < DESKTOP_AFTER_S && self.current().is_none() {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        let app_toggle = app.clone();
        self.desktop = Some(Desktop::start(self.lang, self.settings.show_tray, self.settings.discord_rpc, move |command| match command {
            Command::Show => app.update(|s, _| s.expand_mini_player()),
            Command::ToggleWindow => {
                if app_toggle.is_visible() {
                    app_toggle.hide();
                    app.update(|s, _| s.sync_desktop());
                } else {
                    app.update(|s, _| {
                        s.expand_mini_player();
                        s.sync_desktop();
                    });
                }
            }
            Command::Quit => app.quit(),
            other => app.update(move |s, tx| {
                let was = s.track_mark();
                s.on_desktop(other);
                s.animate_if_moved(tx, &was);
            }),
        }));
    }

    pub fn desktop_pending(&self) -> bool {
        !self.headless && self.desktop.is_none()
    }

    pub fn sync_desktop(&mut self) {
        if self.headless {
            return;
        }
        self.ensure_desktop();
        self.sync_engine_position();
        #[cfg(target_os = "android")]
        if let Some(url) = super::android::take_pending_deep_link() {
            self.open_yandex_url(&url);
        }
        let p = &self.player;
        let track = p.index.and_then(|i| p.queue.get(i));
        let window_visible = self.app.as_ref().is_none_or(rune::AppHandle::is_visible);
        let view = Playback {
            track,
            playing: p.playing,
            loading: p.loading,
            pos_ms: p.pos_ms,
            dur_ms: p.dur_ms,
            has_next: self.can_next(),
            has_prev: self.can_prev(),
            liked: track.is_some_and(|t| self.is_liked(&t.id)),
            disliked: track.is_some_and(|t| self.is_disliked(&t.id)),
            repeat: p.repeat,
            window_visible,
            mini_open: self.mini_open,
        };
        let Some(desktop) = self.desktop.as_mut() else { return };
        if desktop.sync(&view, self.lang, Instant::now()) {
            self.send_card_cover();
        }
    }

    fn send_card_cover(&self) {
        let Some(track) = self.current() else {
            *self.card_cover.borrow_mut() = None;
            return;
        };
        let Some(key) = State::cover_key(track.cover_template()) else { return };
        let id = track.id.clone();
        {
            let mut asked = self.card_cover.borrow_mut();
            if asked.as_deref() == Some(id.as_str()) {
                return;
            }
            *asked = Some(id.clone());
        }
        let backend = self.backend.clone();
        let art = self.art.clone();
        let disk = self.cache.clone();
        self.job(
            async move {
                let from_ram = art.encoded(&key);
                let disk_read = disk.clone();
                let key_disk = key.clone();
                let local = tokio::task::spawn_blocking(move || from_ram.or_else(|| disk_read.as_ref().and_then(|d| d.get(&key_disk)))).await.ok().flatten();
                let img = match local {
                    Some(raw) => tokio::task::spawn_blocking(move || crate::art::decode(&raw, crate::art::COVER_PX)).await.ok().flatten(),
                    None => match backend.image_bytes(&key).await {
                        Some(raw) => {
                            let disk_put = disk.clone();
                            let art_put = art.clone();
                            let key_put = key.clone();
                            tokio::task::spawn_blocking(move || {
                                let img = crate::art::decode(&raw, crate::art::COVER_PX)?;
                                if let Some(d) = disk_put {
                                    let _ = d.put(&key_put, &raw);
                                }
                                art_put.store_encoded(&key_put, raw);
                                Some(img)
                            })
                            .await
                            .ok()
                            .flatten()
                        }
                        None => backend.image(&key, crate::art::COVER_PX).await,
                    },
                }?;
                tokio::task::spawn_blocking(move || super::cover_png(img.width, img.height, img.rgba, crate::art::COVER_PX)).await.ok().flatten()
            },
            move |s, _, png| {
                if let (Some(png), Some(desktop)) = (png, s.desktop.as_mut()) {
                    desktop.set_cover(&id, png);
                }
            },
        );
    }

    pub fn on_desktop(&mut self, command: Command) {
        let loaded = self.current().is_some();
        match command {
            Command::Play if !self.player.playing => self.toggle_pause(),
            Command::Pause if self.player.playing => self.toggle_pause(),
            Command::Toggle => self.toggle_pause(),
            Command::Next if loaded => self.next(),
            Command::Prev if loaded => self.prev(),
            Command::Like if loaded => {
                if let Some(track) = self.current().cloned() {
                    self.toggle_like(&track);
                }
            }
            Command::Dislike if loaded => {
                if let Some(track) = self.current().cloned() {
                    self.toggle_dislike(&track);
                }
            }
            Command::CycleRepeat => self.cycle_repeat(),
            Command::Stop if loaded => {
                if self.player.playing {
                    self.toggle_pause();
                }
                self.seek_ms(0);
            }
            Command::MiniPlayer => self.toggle_mini_player(),
            Command::CheckUpdates => {
                self.expand_mini_player();
                self.check_updates(true);
            }
            Command::Seek(ms) if loaded => {
                let end = self.player.dur_ms.saturating_sub(1);
                self.seek_ms(ms.min(end));
            }
            Command::OpenUrl(url) => {
                self.open_yandex_url(&url);
            }
            _ => {}
        }
        self.sync_desktop();
    }

    pub fn shutdown_desktop(&mut self) {
        if let Some(desktop) = self.desktop.take() {
            desktop.shutdown();
        }
    }

    pub fn keeps_running_when_closed(&self) -> bool {
        self.settings.close_to_tray && self.desktop.as_ref().is_some_and(Desktop::tray_alive)
    }

    pub fn set_discord_rpc(&mut self, on: bool) {
        self.settings.discord_rpc = on;
        if let Some(desktop) = self.desktop.as_mut() {
            desktop.set_discord_rpc(on);
        }
        self.mark_settings_dirty();
        self.sync_desktop();
    }

    pub fn set_show_tray(&mut self, on: bool) {
        self.settings.show_tray = on;
        if let Some(desktop) = self.desktop.as_mut() {
            desktop.set_tray(on);
        }
        self.mark_settings_dirty();
    }

    pub fn set_autostart(&mut self, on: bool) {
        self.settings.autostart = on;
        crate::autostart::apply(on);
        self.mark_settings_dirty();
    }

    pub fn set_close_to_tray(&mut self, on: bool) {
        self.settings.close_to_tray = on;
        self.mark_settings_dirty();
    }
}
