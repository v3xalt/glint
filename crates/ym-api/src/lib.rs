#![forbid(unsafe_code)]

pub mod auth;
pub mod censor;
pub mod client;
pub(crate) mod crypto;
pub mod error;
pub mod lyrics;
pub mod media;
pub mod netease;
pub mod sync;
pub mod types;

pub use censor as fkcensor;
pub use client::{AudioResponse, Client, Likeable, Quality, SearchKind, StreamInfo, WaveEvent};
pub use error::{Error, Result};
pub use lyrics::lrc::{LyricLine, LyricWord, Lyrics, LyricsProvider, LyricsSource, join_words};
pub use lyrics::lrclib as lrcred;
pub use media::{cover, files};
pub use sync::ynison::{YnisonNow, YnisonState, YnisonTrack};
pub use types::discover::{Chart, ChartEntry};
pub use types::library::{PlayReport, QueueInfo, Visibility, device_header};
pub use types::rotor::{RotorSession, Station, WaveSettings, WheelItem};
pub use types::wave::{WAVE_PRESETS, WaveGroup, WavePreset};
pub use types::*;

pub(crate) use crypto::{aes_ctr, signature as sign};
pub(crate) use lyrics::lrc;
