//! Track loudness normalisation: target integrated loudness with a true-peak ceiling.
//!
//! The service sends each track's integrated loudness (LUFS) and may send its true peak (dBTP).
//! Normalisation only needs one linear gain per track, smoothed by the playback source.

/// Target integrated loudness in LUFS.
pub const TARGET_LUFS: f32 = -14.0;
/// Highest true peak the normalised signal may reach, in dBTP.
pub const MAX_TRUE_PEAK_DBTP: f32 = -1.0;
/// Bounds on the gain adjustment, in dB.
pub const MIN_GAIN_DB: f32 = -12.0;
pub const MAX_GAIN_DB: f32 = 6.0;

/// Integrated loudness and true peak of a track as reported by the service.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackLoudness {
    /// Integrated loudness in LUFS.
    pub integrated_lufs: f32,
    /// True peak in dBTP, when the service sent it.
    pub true_peak_dbtp: Option<f32>,
}

impl TrackLoudness {
    /// Linear gain that brings the track to [`TARGET_LUFS`] within [`MIN_GAIN_DB`]..=[`MAX_GAIN_DB`],
    /// limited so the true peak stays at or below [`MAX_TRUE_PEAK_DBTP`]. Without a known true peak,
    /// only attenuation is applied.
    pub fn normalization_gain(self) -> f32 {
        if !self.integrated_lufs.is_finite() {
            return 1.0;
        }
        let desired_db = TARGET_LUFS - self.integrated_lufs;
        let mut gain_db = desired_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB);
        match self.true_peak_dbtp.filter(|tp| tp.is_finite()) {
            Some(tp) => gain_db = gain_db.min(MAX_TRUE_PEAK_DBTP - tp),
            None => gain_db = gain_db.min(0.0),
        }
        10.0_f32.powf(gain_db / 20.0)
    }
}

/// Linear gain for a track, or `1.0` when normalisation is off or the loudness is unknown.
pub fn normalization_gain(enabled: bool, loudness: Option<TrackLoudness>) -> f32 {
    if !enabled {
        return 1.0;
    }
    loudness.map_or(1.0, TrackLoudness::normalization_gain)
}
