# R128 loudness normalization

This branch adds optional loudness normalization for playback. Tracks from the service now carry R128 loudness metadata, and Glint uses it to bring each track toward -14 LUFS while keeping true peaks at or below -1 dBTP. Tracks without loudness metadata keep their original level.

## Usage

The setting is in **Settings > Playback** as **Loudness normalisation**, with the note "Brings tracks to -14 LUFS and keeps peaks at or below -1 dBTP". The Russian interface labels it **Выравнивание громкости** under **Настройки > Воспроизведение**.

- Default: off.
- Changes take effect during playback without restarting the track.
- The choice is saved with the rest of the settings.
- Turning it off restores the unmodified track gain.

The applied gain is limited to -12 dB through +6 dB, and the true-peak ceiling takes priority when it allows less gain than the loudness target.

## Technical overview

Affected crates and modules:

- `crates/ym-api/src/models.rs`: adds optional `Track::r128` metadata with integrated loudness (`i`, LUFS) and true peak (`tp`, dBTP).
- `crates/ym-audio/src/loudness.rs`: holds the target constants and computes the per-track linear gain. Unknown or non-finite loudness values produce unity gain.
- `crates/ym-audio/src/lib.rs` and `source.rs`: pass loudness metadata through `LoadHint` and apply the gain in the playback source. The setting is an atomic flag, so toggling it needs no engine restart.
- `crates/ym-audio/src/engine.rs`: exposes `Engine::set_loudness_normalization`.
- `crates/glint/src/player/mod.rs` and `transport.rs`: attach metadata for current and queued tracks and forward setting changes to the engine.
- `crates/glint/src/store/settings.rs`: adds `loudness_normalization: bool`, defaulting to `false`.
- `crates/glint/src/ui/settings/mod.rs` and `playback.rs`: add the Playback settings toggle and note.
- `crates/glint/src/i18n.rs`: adds the English and Russian labels and note.

Resource impact is minimal: one atomic boolean, one optional loudness value per track, and one gain multiplication in the existing audio path. No extra decoding or buffering is needed.

Backward compatibility: `Settings` uses `#[serde(default)]`, so existing settings files load with `loudness_normalization` set to `false`. `Track::r128` is optional and defaults to `None`, so payloads without loudness metadata deserialize and play unchanged.

## Screenshots

English:

![Loudness normalisation in Settings > Playback](./screenshot.png)

Russian:

![Выравнивание громкости в настройках воспроизведения](./screenshot-ru.png)
