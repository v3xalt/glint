use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rodio::{ChannelCount, SampleRate, Source};

pub(crate) use super::backing::AudioData;
pub(crate) use super::decoder::{FrameRead, MAX_CHANNELS, Track};
use crate::analyzer::{TAP_BLOCK, TapShared};
use crate::eq::EqShared;

pub(crate) const NO_SEEK: u64 = u64::MAX;
const POLL_FRAMES: u32 = 32;
const DEFAULT_FADE_SECS: f32 = 0.2;
const MAX_FADE_SECS: f32 = 1.0;
pub(crate) const SWITCH_FADE_SECS: f32 = 0.1;
const VOLUME_SECS: f32 = 0.02;

fn fade_step(seconds: f32, rate: f32) -> f32 {
    if seconds <= 0.0 { f32::INFINITY } else { 1.0 / (seconds * rate.max(1.0)) }
}

pub(crate) struct Shared {
    pub paused: AtomicBool,
    pub volume: AtomicU32,
    pub fade_secs: AtomicU32,
    pub track_gain: AtomicU32,
    pub next_track_gain: AtomicU32,
    pub crossfade_secs: AtomicU32,
    pub seek_us: AtomicU64,
    pub pos_us: AtomicU64,
    pub dur_us: AtomicU64,
    pub token: AtomicU64,
    pub eq: EqShared,
    pub tap: TapShared,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            paused: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            fade_secs: AtomicU32::new(DEFAULT_FADE_SECS.to_bits()),
            track_gain: AtomicU32::new(1f32.to_bits()),
            next_track_gain: AtomicU32::new(1f32.to_bits()),
            crossfade_secs: AtomicU32::new(0),
            seek_us: AtomicU64::new(NO_SEEK),
            pos_us: AtomicU64::new(0),
            dur_us: AtomicU64::new(0),
            token: AtomicU64::new(0),
            eq: EqShared::default(),
            tap: TapShared::default(),
        }
    }
}

impl Shared {
    pub(crate) fn fade_secs(&self) -> f32 {
        let secs = f32::from_bits(self.fade_secs.load(Ordering::Relaxed));
        if secs.is_finite() { secs.clamp(0.0, MAX_FADE_SECS) } else { DEFAULT_FADE_SECS }
    }
}

pub(crate) struct SourceCtl {
    pub stop: AtomicBool,
    pub stop_fade_secs: AtomicU32,
    pub next: Mutex<Option<Track>>,
    pub joins: AtomicU32,
    pub finished: AtomicBool,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl SourceCtl {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> SourceCtl {
        SourceCtl {
            stop: AtomicBool::new(false),
            stop_fade_secs: AtomicU32::new(DEFAULT_FADE_SECS.to_bits()),
            next: Mutex::new(None),
            joins: AtomicU32::new(0),
            finished: AtomicBool::new(false),
            wake,
        }
    }

    pub fn notify(&self) {
        (self.wake)();
    }

    pub fn lock_next(&self) -> std::sync::MutexGuard<'_, Option<Track>> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop_with_fade(&self, seconds: f32) {
        let secs = if seconds.is_finite() { seconds.clamp(0.0, MAX_FADE_SECS) } else { DEFAULT_FADE_SECS };
        self.stop_fade_secs.store(secs.to_bits(), Ordering::Release);
        self.stop.store(true, Ordering::Release);
    }
}

struct Crossfade {
    outgoing: Track,
    out_norm: f32,
    pos: u64,
    total: u64,
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.95 { x } else { x.signum() * (0.95 + 0.05 * ((a - 0.95) / 0.05).tanh()) }
}

pub(crate) struct Playback {
    cur: Track,
    crossfade: Option<Crossfade>,
    ctl: Arc<SourceCtl>,
    shared: Arc<Shared>,
    frame: [f32; MAX_CHANNELS],
    out_idx: usize,
    frame_ctr: u32,

    fade: f32,
    fade_target: f32,
    fade_step: f32,
    gain: f32,
    gain_alpha: f32,
    volume_target: f32,
    norm_gain: f32,
    norm_target: f32,
    stopping: bool,
    buffering: bool,
    pending_seek: Option<u64>,

    base_us: u64,
    frames: u64,
    publish_every: u32,
    until_publish: u32,

    tap_block: [f32; TAP_BLOCK],
    tap_len: usize,
}

impl Playback {
    pub fn new(track: Track, ctl: Arc<SourceCtl>, shared: Arc<Shared>, start: Duration, fade_in_secs: f32) -> Playback {
        let rate = track.rate as f32;
        let step = fade_step(fade_in_secs, rate);
        shared.tap.set_rate(track.rate);
        let volume = f32::from_bits(shared.volume.load(Ordering::Relaxed));
        let norm_gain = f32::from_bits(shared.track_gain.load(Ordering::Relaxed));
        let start = if start.is_zero() { Duration::ZERO } else { track.duration.map_or(start, |d| start.min(d.saturating_sub(Duration::from_millis(50)))) };
        let mut p = Playback {
            out_idx: track.channels,
            cur: track,
            crossfade: None,
            ctl,
            shared,
            frame: [0.0; MAX_CHANNELS],
            frame_ctr: 0,
            fade: 0.0,
            fade_target: 1.0,
            fade_step: step,
            gain: volume,
            gain_alpha: 1.0 - (-1.0 / (VOLUME_SECS * rate)).exp(),
            volume_target: volume,
            norm_gain,
            norm_target: norm_gain,
            stopping: false,
            buffering: false,
            pending_seek: None,
            base_us: start.as_micros() as u64,
            frames: 0,
            publish_every: (rate as u32 / 100).max(1),
            until_publish: (rate as u32 / 100).max(1),
            tap_block: [0.0; TAP_BLOCK],
            tap_len: 0,
        };
        p.cur.eq.refresh(&p.shared.eq);
        p.publish_position();
        p
    }

    #[cfg(target_os = "android")]
    pub(super) fn restart_output(&mut self) {
        self.out_idx = self.cur.channels;
        self.frame_ctr = 0;
        self.fade = 0.0;
        self.fade_step = fade_step(self.shared.fade_secs(), self.cur.rate.max(1) as f32);
    }

    fn publish_position(&self) {
        let seeking = self.pending_seek.is_some() || self.shared.seek_us.load(Ordering::Relaxed) != NO_SEEK;
        if !self.stopping && !seeking {
            let us = self.base_us + self.frames * 1_000_000 / u64::from(self.cur.rate.max(1));
            self.shared.pos_us.store(us, Ordering::Relaxed);
        }
    }

    fn poll(&mut self) {
        self.cur.eq.refresh(&self.shared.eq);
        if let Some(cf) = &mut self.crossfade {
            cf.outgoing.eq.refresh(&self.shared.eq);
        }
        self.volume_target = f32::from_bits(self.shared.volume.load(Ordering::Relaxed));
        self.norm_target = f32::from_bits(self.shared.track_gain.load(Ordering::Relaxed));
        if self.ctl.stop.load(Ordering::Acquire) {
            self.stopping = true;
            let seconds = f32::from_bits(self.ctl.stop_fade_secs.load(Ordering::Acquire));
            self.fade_step = fade_step(seconds, self.cur.rate.max(1) as f32);
        }
        if !self.stopping {
            let request = self.shared.seek_us.swap(NO_SEEK, Ordering::AcqRel);
            if request != NO_SEEK {
                self.pending_seek = Some(request);
            }
        }
        let paused = self.shared.paused.load(Ordering::Relaxed);
        let target = if self.stopping || paused || self.pending_seek.is_some() || self.buffering { 0.0 } else { 1.0 };
        if !self.stopping && target != self.fade_target {
            self.fade_step = fade_step(self.shared.fade_secs(), self.cur.rate.max(1) as f32);
        }
        self.fade_target = target;
    }

    fn do_seek(&mut self, us: u64) {
        self.crossfade = None;
        let mut target = Duration::from_micros(us);
        if let Some(d) = self.cur.duration {
            target = target.min(d.saturating_sub(Duration::from_millis(50)));
        }
        self.cur.seek(target);
        self.base_us = target.as_micros() as u64;
        self.frames = 0;
        self.buffering = true;
        self.shared.tap.clear();
        self.publish_position();
    }

    fn promote_next_gain(&mut self) {
        let next_bits = self.shared.next_track_gain.load(Ordering::Relaxed);
        self.shared.track_gain.store(next_bits, Ordering::Relaxed);
        let g = f32::from_bits(next_bits);
        self.norm_target = g;
        self.norm_gain = g;
    }

    fn join_next(&mut self) -> bool {
        let mut next = {
            let mut slot = self.ctl.lock_next();
            match slot.take() {
                Some(next) if next.channels == self.cur.channels && next.rate == self.cur.rate => next,
                other => {
                    *slot = other;
                    return false;
                }
            }
        };
        next.eq.refresh(&self.shared.eq);
        self.crossfade = None;
        self.cur = next;
        self.base_us = 0;
        self.frames = 0;
        self.buffering = false;
        self.promote_next_gain();
        self.shared.token.store(self.cur.token, Ordering::Release);
        self.shared.dur_us.store(self.cur.duration.map_or(0, |d| d.as_micros() as u64), Ordering::Relaxed);
        self.publish_position();
        self.ctl.joins.fetch_add(1, Ordering::Release);
        self.ctl.notify();
        true
    }

    fn maybe_start_crossfade(&mut self) {
        if self.crossfade.is_some() || self.stopping {
            return;
        }
        let secs = self.shared.crossfade_secs.load(Ordering::Relaxed);
        if secs == 0 {
            return;
        }
        let Some(dur) = self.cur.duration else {
            return;
        };
        let dur_us = dur.as_micros() as u64;
        let cf_us = u64::from(secs) * 1_000_000;
        if dur_us <= cf_us.saturating_mul(2) {
            return;
        }
        let pos_us = self.base_us + self.frames * 1_000_000 / u64::from(self.cur.rate.max(1));
        let rem_us = dur_us.saturating_sub(pos_us);
        if rem_us > cf_us || rem_us < 100_000 {
            return;
        }
        let mut slot = self.ctl.lock_next();
        let next = match slot.take() {
            Some(next) if next.channels == self.cur.channels && next.rate == self.cur.rate => next,
            other => {
                *slot = other;
                return;
            }
        };
        drop(slot);
        let total = (rem_us * u64::from(self.cur.rate.max(1)) / 1_000_000).max(1);
        let out_norm = self.norm_gain;
        let mut incoming = next;
        incoming.eq.refresh(&self.shared.eq);
        let outgoing = std::mem::replace(&mut self.cur, incoming);
        self.crossfade = Some(Crossfade { outgoing, out_norm, pos: 0, total });
        self.base_us = 0;
        self.frames = 0;
        self.buffering = false;
        self.promote_next_gain();
        self.shared.token.store(self.cur.token, Ordering::Release);
        self.shared.dur_us.store(self.cur.duration.map_or(0, |d| d.as_micros() as u64), Ordering::Relaxed);
        self.publish_position();
        self.ctl.joins.fetch_add(1, Ordering::Release);
        self.ctl.notify();
    }

    fn fill_frame(&mut self) -> bool {
        if self.frame_ctr.is_multiple_of(POLL_FRAMES) {
            self.poll();
        }
        self.frame_ctr = self.frame_ctr.wrapping_add(1);

        if self.fade < self.fade_target {
            self.fade = (self.fade + self.fade_step).min(self.fade_target);
        } else if self.fade > self.fade_target {
            self.fade = (self.fade - self.fade_step).max(self.fade_target);
        }

        let ch = self.cur.channels;
        if self.fade <= 0.0 {
            if self.stopping {
                return false;
            }
            if let Some(us) = self.pending_seek.take() {
                self.do_seek(us);
            }
            if self.buffering {
                match self.cur.poll_ready() {
                    FrameRead::Ready => {
                        self.buffering = false;
                        self.fade_step = fade_step(self.shared.fade_secs(), self.cur.rate.max(1) as f32);
                        let paused = self.shared.paused.load(Ordering::Relaxed);
                        self.fade_target = if self.stopping || paused || self.pending_seek.is_some() { 0.0 } else { 1.0 };
                    }
                    FrameRead::Buffering => {
                        self.frame[..ch].fill(0.0);
                        return true;
                    }
                    FrameRead::Eof => {
                        if !self.join_next() {
                            self.ctl.finished.store(true, Ordering::Release);
                            self.ctl.notify();
                            return false;
                        }
                        self.buffering = false;
                    }
                }
            }
            if self.fade_target <= 0.0 {
                self.frame[..ch].fill(0.0);
                return true;
            }
        }

        loop {
            match self.cur.read_frame(&mut self.frame) {
                FrameRead::Ready => break,
                FrameRead::Buffering => {
                    self.buffering = true;
                    self.fade = 0.0;
                    self.fade_target = 0.0;
                    self.frame[..ch].fill(0.0);
                    return true;
                }
                FrameRead::Eof => {
                    if !self.join_next() {
                        self.ctl.finished.store(true, Ordering::Release);
                        self.ctl.notify();
                        return false;
                    }
                }
            }
        }

        self.frames += 1;
        self.until_publish -= 1;
        if self.until_publish == 0 {
            self.until_publish = self.publish_every;
            self.publish_position();
            self.maybe_start_crossfade();
        }

        self.gain += (self.volume_target - self.gain) * self.gain_alpha;
        self.norm_gain += (self.norm_target - self.norm_gain) * self.gain_alpha;

        let ch = self.cur.channels;
        let mut mixed_norm = false;
        if let Some(cf) = &mut self.crossfade {
            let mut out_frame = [0.0f32; MAX_CHANNELS];
            let done = match cf.outgoing.read_frame(&mut out_frame) {
                FrameRead::Ready | FrameRead::Buffering => false,
                FrameRead::Eof => true,
            };
            if done {
                self.crossfade = None;
            } else {
                let t = (cf.pos as f32 / cf.total.max(1) as f32).clamp(0.0, 1.0);
                let angle = t * std::f32::consts::FRAC_PI_2;
                let in_w = angle.sin() * self.norm_gain;
                let out_w = angle.cos() * cf.out_norm;
                for c in 0..ch {
                    self.frame[c] = self.frame[c] * in_w + out_frame[c] * out_w;
                }
                mixed_norm = true;
                cf.pos += 1;
                if cf.pos >= cf.total {
                    self.crossfade = None;
                }
            }
        }

        self.tap_block[self.tap_len] = self.frame[..ch].iter().sum::<f32>() / ch as f32;
        self.tap_len += 1;
        if self.tap_len == TAP_BLOCK {
            self.shared.tap.push(&self.tap_block);
            self.tap_len = 0;
        }

        let f = self.fade;
        let norm = if mixed_norm { 1.0 } else { self.norm_gain };
        let gain = self.gain * norm * f * f * (3.0 - 2.0 * f);
        for s in &mut self.frame[..ch] {
            *s = soft_limit(*s * gain).clamp(-1.0, 1.0);
        }
        true
    }
}

impl Iterator for Playback {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.out_idx >= self.cur.channels {
            if !self.fill_frame() {
                return None;
            }
            self.out_idx = 0;
        }
        let s = self.frame[self.out_idx];
        self.out_idx += 1;
        Some(s)
    }
}

impl Source for Playback {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        NonZero::new(self.cur.channels as u16).unwrap_or(NonZero::<u16>::MIN)
    }

    fn sample_rate(&self) -> SampleRate {
        NonZero::new(self.cur.rate).unwrap_or(NonZero::<u32>::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        self.cur.duration
    }
}
