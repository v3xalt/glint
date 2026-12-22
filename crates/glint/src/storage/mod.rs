mod downloads;
mod io;
mod settings;
mod snapshots;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use downloads::{DownloadStore, DownloadedTrack};
pub use settings::{
    BackdropLook, LyricLook, MiniStyle, PinnedSetting, PlayerLayout, QualityPref, Repeat, Settings, SnowDensity, SnowStyle, StageLook, ThemeMode, WaveLook, WaveStyle, WaveTune,
};
pub use snapshots::{HomeSnapshot, LibrarySnapshot, PlaybackSnapshot};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalPlaylistData {
    pub local_tracks: Vec<ym_api::Track>,
    pub order: Vec<String>,
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub position: (i32, i32),
    pub size: (u32, u32),
    #[serde(default = "default_scale")]
    pub scale: f64,
    pub maximized: bool,
}

const CRED_SERVICE: &str = "io.github.orphytype.glint";
const CRED_ACCOUNT: &str = "yandex-music";

#[derive(Clone, Debug)]
pub struct Store {
    pub(super) config: Option<PathBuf>,
    pub(super) cache: Option<PathBuf>,
    default_cache: Option<PathBuf>,
    portable: bool,
}

impl Store {
    pub fn open() -> Store {
        let (dirs, portable) = match (std::env::var_os("GLINT_DATA_DIR"), io::portable_root()) {
            (Some(root), _) => (Some(rune::dirs::AppDirs::rooted(root, io::APP_ID)), true),
            (None, Some(root)) => (Some(rune::dirs::AppDirs::rooted(root, io::APP_ID)), true),
            (None, None) => (rune::dirs::AppDirs::new(io::APP_ID), false),
        };
        let (config, cache) = match dirs {
            Some(d) => {
                let cfg = d.config().to_path_buf();
                let cache = d.cache().to_path_buf();
                let _ = std::fs::create_dir_all(&cfg);
                let _ = std::fs::create_dir_all(&cache);
                (Some(cfg), Some(cache))
            }
            None => (None, None),
        };
        Store { config, default_cache: cache.clone(), cache, portable }
    }

    pub fn none() -> Store {
        Store { config: None, cache: None, default_cache: None, portable: true }
    }

    pub fn backdrop_file(&self) -> Option<PathBuf> {
        self.write_file("backdrop.img")
    }

    pub fn cache_dir(&self) -> Option<PathBuf> {
        self.cache.as_ref().map(|c| c.join("metadata"))
    }

    pub fn downloads_dir(&self) -> Option<PathBuf> {
        self.cache.as_ref().map(|c| c.join("downloads"))
    }

    pub fn updates_dir(&self) -> Option<PathBuf> {
        #[cfg(target_os = "android")]
        let base = self.config.as_ref().or(self.cache.as_ref());
        #[cfg(not(target_os = "android"))]
        let base = self.cache.as_ref();
        base.map(|c| c.join("updates"))
    }

    pub fn cache_root(&self) -> Option<&std::path::Path> {
        self.cache.as_deref()
    }

    pub fn apply_cache_override(&mut self, custom: Option<&str>) {
        if let Some(raw) = custom.map(str::trim).filter(|p| !p.is_empty()) {
            let dir = PathBuf::from(raw);
            if std::fs::create_dir_all(&dir).is_ok() {
                self.cache = Some(dir);
                return;
            }
        }
        self.cache = self.default_cache.clone();
    }

    pub fn logs_dir(&self) -> Option<PathBuf> {
        self.config.as_ref().map(|d| d.join("logs"))
    }

    pub fn legacy_downloads_dir(&self) -> Option<PathBuf> {
        let cache = self.cache.as_ref()?;
        if cache.file_name().and_then(|n| n.to_str()) != Some("Cache") {
            return None;
        }
        let old = cache.parent()?.join("downloads");
        (old.is_dir() && Some(&old) != self.downloads_dir().as_ref()).then_some(old)
    }

    fn read_file(&self, name: &str) -> Option<PathBuf> {
        self.config.as_ref().map(|d| d.join(name))
    }

    fn write_file(&self, name: &str) -> Option<PathBuf> {
        let dir = self.config.as_ref()?;
        if !dir.is_dir() {
            std::fs::create_dir_all(dir).ok()?;
        }
        Some(dir.join(name))
    }

    pub fn load(&self) -> Settings {
        self.read_file("settings.json").and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Settings>(&b).ok()).unwrap_or_default().sanitized()
    }

    pub fn save(&self, settings: &Settings) {
        let Some(path) = self.write_file("settings.json") else { return };
        if let Ok(json) = serde_json::to_vec_pretty(settings) {
            io::write_atomic(&path, &json);
        }
    }

    pub fn save_settings_async(&self, settings: Settings) {
        let Some(path) = self.config.as_ref().map(|d| d.join("settings.json")) else { return };
        io::enqueue_json_pretty(path, settings);
    }

    pub fn load_window(&self) -> Option<SavedWindow> {
        let bytes = std::fs::read(self.read_file("window.json")?).ok()?;
        serde_json::from_slice::<SavedWindow>(&bytes).ok().filter(|w| (200..=20000).contains(&w.size.0) && (200..=20000).contains(&w.size.1))
    }

    pub fn save_window(&self, window: &SavedWindow) {
        let Some(path) = self.write_file("window.json") else { return };
        if let Ok(json) = serde_json::to_vec_pretty(window) {
            io::write_atomic(&path, &json);
        }
    }

    pub fn load_local_playlists(&self) -> std::collections::BTreeMap<String, LocalPlaylistData> {
        self.read_file("playlists.json").and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_local_playlists(&self, map: &std::collections::BTreeMap<String, LocalPlaylistData>) {
        let Some(path) = self.write_file("playlists.json") else { return };
        if let Ok(json) = serde_json::to_vec_pretty(map) {
            io::write_atomic(&path, &json);
        }
    }

    pub fn ynison_device_id(&self) -> String {
        if let Some(path) = self.read_file("ynison-device")
            && let Ok(id) = std::fs::read_to_string(&path)
        {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0u128, |d| d.as_nanos());
        let id = format!("{:032x}", nanos ^ (u128::from(std::process::id()) << 64));
        if let Some(path) = self.write_file("ynison-device") {
            io::write_atomic(&path, id.as_bytes());
        }
        id
    }

    fn use_system_credentials(&self) -> bool {
        !self.portable && self.config.is_some()
    }

    pub fn has_token(&self) -> bool {
        self.config.as_ref().is_some_and(|d| d.join("token.bin").is_file() || d.join(".token_stored").is_file())
    }

    pub fn load_token(&self) -> Option<String> {
        if self.use_system_credentials() {
            if let Ok(Some(cred)) = rune::credentials::Credentials::system().read(CRED_SERVICE)
                && let Ok(token) = std::str::from_utf8(cred.secret())
                && !token.trim().is_empty()
            {
                return Some(token.to_owned());
            }
            if let Some(path) = self.read_file("token.bin")
                && let Ok(sealed) = std::fs::read(&path)
                && let Some(plain) = io::unprotect(&sealed)
                && let Ok(token) = String::from_utf8(plain)
                && !token.trim().is_empty()
            {
                if rune::credentials::Credentials::system().write(CRED_SERVICE, CRED_ACCOUNT, token.as_bytes()).is_ok() {
                    let _ = std::fs::remove_file(&path);
                    if let Some(marker) = self.write_file(".token_stored") {
                        io::write_atomic(&marker, b"1");
                    }
                }
                return Some(token);
            }
            return None;
        }
        let path = self.read_file("token.bin")?;
        let sealed = std::fs::read(path).ok()?;
        let plain = io::unprotect(&sealed)?;
        String::from_utf8(plain).ok().filter(|t| !t.trim().is_empty())
    }

    pub fn save_token(&self, token: Option<&str>) {
        if self.use_system_credentials() {
            let creds = rune::credentials::Credentials::system();
            match token {
                Some(t) => {
                    if creds.write(CRED_SERVICE, CRED_ACCOUNT, t.as_bytes()).is_ok() {
                        if let Some(marker) = self.write_file(".token_stored") {
                            io::write_atomic(&marker, b"1");
                        }
                        if let Some(legacy) = self.read_file("token.bin") {
                            let _ = std::fs::remove_file(legacy);
                        }
                        return;
                    }
                }
                None => {
                    let _ = creds.delete(CRED_SERVICE);
                    if let Some(marker) = self.write_file(".token_stored") {
                        let _ = std::fs::remove_file(marker);
                    }
                    if let Some(legacy) = self.write_file("token.bin") {
                        let _ = std::fs::remove_file(legacy);
                    }
                    return;
                }
            }
        }
        let Some(path) = self.write_file("token.bin") else { return };
        match token {
            Some(t) => {
                if let Some(sealed) = io::protect(t.as_bytes()) {
                    io::write_private(&path, &sealed);
                }
            }
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}
