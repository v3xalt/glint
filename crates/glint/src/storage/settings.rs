use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QualityPref {
    Saver,
    #[default]
    Balanced,
    #[serde(alias = "Lossless")]
    Best,
}

impl QualityPref {
    pub fn api(self) -> ym_api::Quality {
        match self {
            QualityPref::Saver => ym_api::Quality::Saver,
            QualityPref::Balanced => ym_api::Quality::Balanced,
            QualityPref::Best => ym_api::Quality::Best,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlayerLayout {
    #[default]
    Auto,
    Comfortable,
    Compact,
    Cover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MiniStyle {
    Compact,
    #[default]
    Standard,
    Cover,
}

impl MiniStyle {
    pub fn size(self) -> (f32, f32) {
        match self {
            MiniStyle::Compact => (392.0, 68.0),
            MiniStyle::Standard => (376.0, 148.0),
            MiniStyle::Cover => (256.0, 310.0),
        }
    }

    pub fn next(self) -> MiniStyle {
        match self {
            MiniStyle::Compact => MiniStyle::Standard,
            MiniStyle::Standard => MiniStyle::Cover,
            MiniStyle::Cover => MiniStyle::Compact,
        }
    }
}

const STAGE_V: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageLook {
    pub effects: u8,
    #[serde(default)]
    pub waveform: bool,
    #[serde(default)]
    pub card: bool,
    #[serde(alias = "rays", default, skip_serializing)]
    flash: u8,
    #[serde(default, skip_serializing)]
    react: u8,
    #[serde(default)]
    pub v: u8,
}

impl Default for StageLook {
    fn default() -> Self {
        StageLook { effects: 0, waveform: false, card: false, flash: 0, react: 0, v: STAGE_V }
    }
}

impl StageLook {
    pub fn sanitized(self) -> StageLook {
        if self.v < 2 {
            return StageLook::default();
        }
        let effects = if self.v < STAGE_V { 0 } else { u8::from(self.effects > 0) };
        StageLook { effects, waveform: self.waveform, card: self.card, flash: 0, react: 0, v: STAGE_V }
    }
}

const LYRIC_FONTS: u8 = 3;

const LYRIC_V: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricLook {
    pub size: u8,
    #[serde(default)]
    pub align: u8,
    #[serde(rename = "face")]
    pub font: u8,
    #[serde(default)]
    pub v: u8,
}

impl Default for LyricLook {
    fn default() -> Self {
        LyricLook { size: 2, align: 1, font: 1, v: LYRIC_V }
    }
}

impl LyricLook {
    pub fn sanitized(self) -> LyricLook {
        if self.v < LYRIC_V && (self.size, self.align, self.font) == (1, 0, 1) {
            return LyricLook::default();
        }
        let size = if self.v == 0 { [1, 1, 2][usize::from(self.size.min(2))] } else { self.size.min(2) };
        LyricLook { size, align: self.align.min(2), font: self.font.min(LYRIC_FONTS - 1), v: LYRIC_V }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackdropLook {
    pub on: bool,
    pub rev: u32,
    pub blur: f32,
    pub dim: f32,
    pub effect: u8,
}

impl Default for BackdropLook {
    fn default() -> Self {
        BackdropLook { on: false, rev: 0, blur: 0.3, dim: 0.35, effect: 0 }
    }
}

impl BackdropLook {
    pub fn sanitized(self) -> BackdropLook {
        let unit = |x: f32, or: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { or };
        BackdropLook { blur: unit(self.blur, 0.3), dim: unit(self.dim, 0.35), effect: self.effect.min(crate::backdrop::EFFECTS.len() as u8 - 1), ..self }
    }
}

/// One lyrics source in the user's priority list: whether it may be asked, and where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsProviderPref {
    pub provider: ym_api::LyricsProvider,
    pub enabled: bool,
}

impl Default for LyricsProviderPref {
    fn default() -> Self {
        Self { provider: ym_api::LyricsProvider::default(), enabled: true }
    }
}

fn default_lyrics_providers() -> Vec<LyricsProviderPref> {
    ym_api::LyricsProvider::DEFAULT_ORDER.iter().map(|&provider| LyricsProviderPref { provider, enabled: true }).collect()
}

fn default_prefer_word_synced() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Option<String>,
    pub accent: usize,
    pub theme: ThemeMode,
    /// Pure `#000000` page and chrome while the dark theme is showing, for OLED screens.
    #[serde(default)]
    pub oled: bool,
    pub reduce_motion: bool,
    pub quality: QualityPref,
    pub player_layout: PlayerLayout,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub eq_enabled: bool,
    pub eq_preamp: f32,
    pub eq_gains: [f32; 10],
    /// Fade duration in milliseconds for play, pause, seek and stop (`0..=1000`).
    #[serde(default = "default_fade_ms")]
    pub fade_ms: u32,
    pub wave: String,
    pub wave_tunes: std::collections::BTreeMap<String, WaveTune>,
    pub wave_look: WaveLook,
    pub home_look: HomePlayerLook,
    pub show_tray: bool,
    pub auto_update: bool,
    pub logging: bool,
    pub show_fps: bool,
    pub close_to_tray: bool,
    pub autostart: bool,
    pub autostart_hidden: bool,
    pub butterflies: bool,
    pub butterfly_count: u8,
    pub word_lyrics: bool,
    #[serde(default = "default_prefer_word_synced")]
    pub prefer_word_synced: bool,
    pub lyrics_providers: Vec<LyricsProviderPref>,
    pub fkcensor: bool,
    pub play_on_launch: bool,
    pub search_history: Vec<String>,
    pub stage: StageLook,
    pub backdrop: BackdropLook,
    pub lyric_look: LyricLook,
    pub pinned: Vec<PinnedSetting>,
    pub keys: std::collections::BTreeMap<String, String>,
    pub mini_style: MiniStyle,
    pub mini_always_on_top: bool,
    pub mini_opacity: f32,
    pub mini_on_close: bool,
    pub mini_pos: Option<(i32, i32)>,
    pub normalize_volume: bool,
    pub crossfade_secs: u8,
    pub output_device: Option<String>,
    pub custom_cache_dir: Option<String>,
    pub offline_mode: bool,
    pub discord_rpc: bool,
    pub winter_fx: bool,
    pub winter_fx_season: u16,
    pub snow_style: SnowStyle,
    pub snow_density: SnowDensity,
    pub new_year_greeted: u16,
    pub new_year_upcoming_greeted: u16,
    /// Rolling cache limit in MiB. `0` keeps every cached file.
    #[serde(default)]
    pub audio_cache_limit_mb: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PinnedSetting {
    pub kind: String,
    pub id: String,
    pub secondary: i64,
    pub title: String,
    pub cover: Option<String>,
}

fn default_fade_ms() -> u32 {
    200
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: None,
            accent: 0,
            theme: ThemeMode::Dark,
            oled: false,
            reduce_motion: false,
            quality: QualityPref::Balanced,
            player_layout: PlayerLayout::Auto,
            volume: 0.8,
            shuffle: false,
            repeat: Repeat::Off,
            eq_enabled: false,
            eq_preamp: 0.0,
            eq_gains: [0.0; 10],
            fade_ms: default_fade_ms(),
            wave: "onyourwave".into(),
            wave_tunes: std::collections::BTreeMap::new(),
            wave_look: WaveLook::default(),
            home_look: HomePlayerLook::default(),
            show_tray: true,
            auto_update: true,
            logging: true,
            show_fps: false,
            close_to_tray: false,
            autostart: false,
            autostart_hidden: true,
            butterflies: false,
            butterfly_count: 3,
            word_lyrics: true,
            prefer_word_synced: true,
            lyrics_providers: default_lyrics_providers(),
            fkcensor: true,
            play_on_launch: false,
            search_history: Vec::new(),
            stage: StageLook::default(),
            backdrop: BackdropLook::default(),
            lyric_look: LyricLook::default(),
            pinned: Vec::new(),
            keys: std::collections::BTreeMap::new(),
            mini_style: MiniStyle::Standard,
            mini_always_on_top: true,
            mini_opacity: 0.95,
            mini_on_close: false,
            mini_pos: None,
            normalize_volume: false,
            crossfade_secs: 0,
            output_device: None,
            custom_cache_dir: None,
            offline_mode: false,
            discord_rpc: true,
            winter_fx: true,
            winter_fx_season: 0,
            snow_style: SnowStyle::Mixed,
            snow_density: SnowDensity::Normal,
            new_year_greeted: 0,
            new_year_upcoming_greeted: 0,
            audio_cache_limit_mb: 0,
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Settings {
        self.accent = self.accent.min(crate::theme::ACCENTS.len() - 1);
        self.fade_ms = self.fade_ms.min(1000);
        self.butterfly_count = self.butterfly_count.clamp(1, 10);
        self.crossfade_secs = self.crossfade_secs.min(12);
        if self.output_device.as_deref().is_some_and(|d| d.trim().is_empty()) {
            self.output_device = None;
        }
        if self.custom_cache_dir.as_deref().is_some_and(|d| d.trim().is_empty()) {
            self.custom_cache_dir = None;
        }
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, 1.0) } else { 0.8 };
        self.mini_opacity = if self.mini_opacity.is_finite() { self.mini_opacity.clamp(0.65, 1.0) } else { 0.95 };
        self.eq_preamp = if self.eq_preamp.is_finite() { self.eq_preamp.clamp(-12.0, 12.0) } else { 0.0 };
        for g in &mut self.eq_gains {
            *g = if g.is_finite() { g.clamp(-12.0, 12.0) } else { 0.0 };
        }
        self.search_history.retain(|q| !q.trim().is_empty());
        for q in &mut self.search_history {
            *q = q.trim().chars().take(120).collect();
        }
        self.search_history.truncate(crate::app::SEARCH_HISTORY);
        self.lyrics_providers = sanitize_lyrics_providers(self.lyrics_providers);
        self.stage = self.stage.sanitized();
        self.backdrop = self.backdrop.sanitized();
        self.lyric_look = self.lyric_look.sanitized();
        self.pinned.retain(|p| !p.kind.is_empty() && !p.id.is_empty() && !p.title.trim().is_empty());
        self.pinned.truncate(24);
        crate::keys::sanitize(&mut self.keys);
        self.wave_look = WaveLook { form: if self.wave_look.form < WAVE_FORMS { self.wave_look.form } else { 0 }, print: self.wave_look.print.min(WAVE_PRINTS - 1) };
        self.home_look = self.home_look.sanitized();
        self.wave_tunes.retain(|id, t| {
            *t = t.sanitized();
            *t != WaveTune::of(id)
        });
        self
    }

    /// The lyrics sources to ask, in priority order. lrc.red stays out while word lyrics are off,
    /// which is the setting it had before the list existed.
    pub fn lyrics_provider_order(&self) -> Vec<ym_api::LyricsProvider> {
        self.lyrics_providers.iter().filter(|p| p.enabled).map(|p| p.provider).filter(|p| *p != ym_api::LyricsProvider::LrcRed || self.word_lyrics).collect()
    }
}

fn sanitize_lyrics_providers(list: Vec<LyricsProviderPref>) -> Vec<LyricsProviderPref> {
    let mut out: Vec<LyricsProviderPref> = Vec::with_capacity(ym_api::LyricsProvider::DEFAULT_ORDER.len());
    for pref in list {
        if pref.provider == ym_api::LyricsProvider::Unknown || out.iter().any(|p| p.provider == pref.provider) {
            continue;
        }
        out.push(pref);
    }
    // Sources the saved list does not name are appended so an old, empty or damaged list can
    // never leave a source unreachable, and the list is capped to the known sources.
    for provider in ym_api::LyricsProvider::DEFAULT_ORDER {
        if !out.iter().any(|p| p.provider == provider) {
            out.push(LyricsProviderPref { provider, enabled: true });
        }
    }
    out.truncate(ym_api::LyricsProvider::DEFAULT_ORDER.len());
    out
}

const WAVE_DIVERSITY: [&str; 4] = ["default", "favorite", "discover", "popular"];
const WAVE_MOOD: [&str; 5] = ["all", "active", "fun", "calm", "sad"];
const WAVE_LANGUAGE: [&str; 4] = ["any", "russian", "not-russian", "without-words"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WaveTune {
    pub diversity: u8,
    pub mood: u8,
    pub language: u8,
}

impl WaveTune {
    pub fn of(id: &str) -> WaveTune {
        let mut t = WaveTune::default();
        let seeds: &[&str] = if id == "collection" { &["settingDiversity:favorite"] } else { ym_api::wave::preset(id).map(|p| p.seeds).unwrap_or(&[]) };
        for seed in seeds {
            let Some((knob, value)) = seed.split_once(':') else { continue };
            let at = |list: &[&str]| list.iter().position(|v| *v == value).unwrap_or(0) as u8;
            match knob {
                "settingDiversity" => t.diversity = at(&WAVE_DIVERSITY),
                "settingMoodEnergy" => t.mood = at(&WAVE_MOOD),
                "settingLanguage" => t.language = at(&WAVE_LANGUAGE),
                _ => {}
            }
        }
        t
    }

    pub fn applies(id: &str) -> bool {
        id == "collection" || ym_api::wave::preset(id).is_some_and(|p| p.station == "user:onyourwave")
    }

    fn sanitized(self) -> WaveTune {
        WaveTune {
            diversity: self.diversity.min(WAVE_DIVERSITY.len() as u8 - 1),
            mood: self.mood.min(WAVE_MOOD.len() as u8 - 1),
            language: self.language.min(WAVE_LANGUAGE.len() as u8 - 1),
        }
    }

    pub fn knobs(self) -> ym_api::WaveSettings {
        let t = self.sanitized();
        ym_api::WaveSettings { diversity: WAVE_DIVERSITY[usize::from(t.diversity)], mood_energy: WAVE_MOOD[usize::from(t.mood)], language: WAVE_LANGUAGE[usize::from(t.language)] }
    }
}

const WAVE_FORMS: u8 = 4;
const WAVE_PRINTS: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WaveLook {
    pub form: u8,
    pub print: u8,
}

const HOME_LOOK_V: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomePlayerLook {
    pub cover_size: u8,
    pub bar_style: u8,
    pub show_peek: bool,
    pub show_progress: bool,
    pub show_waves: bool,
    #[serde(default)]
    pub v: u8,
}

impl Default for HomePlayerLook {
    fn default() -> Self {
        Self { cover_size: 1, bar_style: 0, show_peek: true, show_progress: true, show_waves: true, v: HOME_LOOK_V }
    }
}

impl HomePlayerLook {
    pub fn sanitized(self) -> Self {
        let bar_style = if self.v < HOME_LOOK_V && self.bar_style == 1 { 0 } else { self.bar_style.min(2) };
        Self { cover_size: self.cover_size.min(2), bar_style, v: HOME_LOOK_V, ..self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnowStyle {
    Flakes,
    #[default]
    #[serde(alias = "Morph")]
    Mixed,
    Snow,
}

impl SnowStyle {
    pub fn shader_value(self) -> f32 {
        match self {
            SnowStyle::Flakes => 0.0,
            SnowStyle::Mixed => 1.0,
            SnowStyle::Snow => 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnowDensity {
    Light,
    #[default]
    Normal,
    Heavy,
}

impl SnowDensity {
    pub fn shader_value(self) -> f32 {
        match self {
            SnowDensity::Light => 0.22,
            SnowDensity::Normal => 0.42,
            SnowDensity::Heavy => 1.0,
        }
    }
}
