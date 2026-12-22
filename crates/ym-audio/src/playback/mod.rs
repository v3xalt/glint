pub(crate) mod backing;
pub(crate) mod decoder;
pub(crate) mod source;

#[cfg(target_os = "android")]
mod android;

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rodio::{DeviceSinkBuilder, MixerDeviceSink};

use self::source::{AudioData, NO_SEEK, Playback, SWITCH_FADE_SECS, Shared, SourceCtl, Track};
use crate::analyzer::Analyzer;
use crate::eq::EqSettings;
use crate::{AudioError, Event, LoadHint, PlaybackState};

enum Cmd {
    Load {
        token: u64,
        audio: AudioData,
        hint: LoadHint,
        play: bool,
        start: Duration,
    },
    Enqueue {
        token: u64,
        audio: AudioData,
        hint: LoadHint,
    },
    Unqueue,
    Stop,
    Wake,
    #[cfg(not(target_os = "android"))]
    SetOutputDevice(Option<String>),
    #[cfg(target_os = "android")]
    RefreshOutput,
    #[cfg(target_os = "android")]
    SinkDied(u64),
    #[cfg(target_os = "android")]
    EnsureOutput,
    Shutdown,
}

#[derive(Default)]
struct ActiveStreams {
    current: Option<(u64, AudioData, LoadHint)>,
    next: Option<(u64, AudioData, LoadHint)>,
}

pub struct Engine {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    analyzer: Mutex<Analyzer>,
    streams: Arc<Mutex<ActiveStreams>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    pub fn new(on_event: impl Fn(Event) + Send + Sync + 'static) -> Result<Engine, AudioError> {
        Self::new_with_device(None, on_event)
    }

    pub fn new_with_device(device_name: Option<String>, on_event: impl Fn(Event) + Send + Sync + 'static) -> Result<Engine, AudioError> {
        let shared = Arc::new(Shared::default());
        let streams = Arc::new(Mutex::new(ActiveStreams::default()));
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let on_event: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(on_event);
        let wake_tx = tx.clone();
        let thread = thread::Builder::new()
            .name("ym-audio".into())
            .spawn({
                let shared = shared.clone();
                let streams = streams.clone();
                move || run(device_name, rx, wake_tx, shared, streams, on_event, ready_tx)
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        match ready_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(Ok(())) => Ok(Engine { tx, shared, analyzer: Mutex::new(Analyzer::new()), streams, thread: Mutex::new(Some(thread)) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(RecvTimeoutError::Timeout) => Err(AudioError::Device("audio device initialization timed out".into())),
            Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
                Err(AudioError::Device("the audio thread stopped unexpectedly".into()))
            }
        }
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn load(&self, token: u64, audio: impl Into<AudioData>, hint: LoadHint, play: bool, start: Duration) {
        let token = token.max(1);
        let audio = audio.into();
        {
            let mut st = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, prev, _)) = st.current.replace((token, audio.clone(), hint.clone())) {
                prev.cancel();
            }
            if let Some((_, prev_next, _)) = st.next.take() {
                prev_next.cancel();
            }
        }
        #[cfg(target_os = "android")]
        self.set_paused(!play);
        self.send(Cmd::Load { token, audio, hint, play, start });
    }

    pub fn enqueue(&self, token: u64, audio: impl Into<AudioData>, hint: LoadHint) {
        let token = token.max(1);
        let audio = audio.into();
        {
            let mut st = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((prev_tok, prev, _)) = st.next.replace((token, audio.clone(), hint.clone()))
                && self.shared.token.load(Ordering::Acquire) != prev_tok
            {
                prev.cancel();
            }
        }
        self.send(Cmd::Enqueue { token, audio, hint });
    }

    pub fn unqueue(&self) {
        {
            let mut st = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((prev_tok, prev, _)) = st.next.take()
                && self.shared.token.load(Ordering::Acquire) != prev_tok
            {
                prev.cancel();
            }
        }
        self.send(Cmd::Unqueue);
    }

    pub fn stop(&self) {
        {
            let mut st = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, prev, _)) = st.current.take() {
                prev.cancel();
            }
            if let Some((_, prev, _)) = st.next.take() {
                prev.cancel();
            }
        }
        self.send(Cmd::Stop);
    }

    #[cfg(target_os = "android")]
    pub fn refresh_output(&self) {
        self.send(Cmd::RefreshOutput);
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
        #[cfg(target_os = "android")]
        if !paused {
            self.send(Cmd::EnsureOutput);
        }
    }

    pub fn play(&self) {
        self.set_paused(false);
    }

    pub fn pause(&self) {
        self.set_paused(true);
    }

    pub fn seek(&self, to: Duration) {
        let us = u64::try_from(to.as_micros()).unwrap_or(u64::MAX - 1).min(NO_SEEK - 1);
        self.shared.pos_us.store(us, Ordering::Relaxed);
        self.shared.seek_us.store(us, Ordering::Relaxed);
    }

    pub fn set_volume(&self, gain: f32) {
        let gain = if gain.is_finite() { gain.clamp(0.0, 1.5) } else { 1.0 };
        self.shared.volume.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Ordering::Relaxed))
    }

    pub fn set_eq(&self, settings: &EqSettings) {
        self.shared.eq.set(settings);
    }

    /// Fade duration for play, pause, seek and stop, in milliseconds (`0` is instant, clamped to `0..=1000`).
    pub fn set_fade_ms(&self, ms: u32) {
        let secs = ms.min(1000) as f32 / 1000.0;
        self.shared.fade_secs.store(secs.to_bits(), Ordering::Relaxed);
    }

    pub fn eq(&self) -> EqSettings {
        self.shared.eq.get()
    }

    pub fn set_track_gain(&self, gain: f32) {
        let gain = if gain.is_finite() { gain.clamp(0.25, 2.0) } else { 1.0 };
        self.shared.track_gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn set_next_track_gain(&self, gain: f32) {
        let gain = if gain.is_finite() { gain.clamp(0.25, 2.0) } else { 1.0 };
        self.shared.next_track_gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn set_crossfade(&self, secs: u8) {
        self.shared.crossfade_secs.store(u32::from(secs.min(12)), Ordering::Relaxed);
    }

    #[cfg(not(target_os = "android"))]
    pub fn set_output_device(&self, name: Option<String>) {
        self.send(Cmd::SetOutputDevice(name));
    }

    pub fn state(&self) -> PlaybackState {
        let token = self.shared.token.load(Ordering::Acquire);
        let duration = self.shared.dur_us.load(Ordering::Relaxed);
        PlaybackState {
            token: (token != 0).then_some(token),
            paused: self.shared.paused.load(Ordering::Relaxed),
            position: Duration::from_micros(self.shared.pos_us.load(Ordering::Relaxed)),
            duration: (duration != 0).then(|| Duration::from_micros(duration)),
        }
    }

    pub fn is_playing(&self) -> bool {
        let s = self.state();
        s.token.is_some() && !s.paused
    }

    pub fn spectrum(&self, out: &mut [f32]) {
        let playing = self.is_playing();
        self.analyzer.lock().unwrap_or_else(PoisonError::into_inner).bands(&self.shared.tap, playing, out);
    }

    pub fn tone(&self) -> crate::Tone {
        self.analyzer.lock().unwrap_or_else(PoisonError::into_inner).tone()
    }

    pub fn drive(&self) -> crate::Drive {
        self.analyzer.lock().unwrap_or_else(PoisonError::into_inner).drive()
    }

    pub fn level(&self) -> f32 {
        self.analyzer.lock().unwrap_or_else(PoisonError::into_inner).level()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Cmd::Shutdown);
        if let Some(t) = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = t.join();
        }
    }
}

struct Live {
    #[cfg(target_os = "android")]
    route: android::Route,
    ctl: Arc<SourceCtl>,
    token: u64,
    seen_joins: u32,
}

pub fn list_output_devices() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        Vec::new()
    }
    #[cfg(not(target_os = "android"))]
    {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let host = rodio::cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for dev in devices {
            if let Ok(desc) = dev.description() {
                let name = desc.name().to_owned();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }
}

fn open_sink(device_name: Option<&str>, callback: impl FnMut(rodio::CpalError) + Clone + Send + 'static) -> Result<MixerDeviceSink, AudioError> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let device_err = |e: &dyn std::fmt::Display| AudioError::Device(e.to_string());
    let chosen = device_name.and_then(|wanted| rodio::cpal::default_host().output_devices().ok()?.find(|d| d.description().ok().is_some_and(|desc| desc.name() == wanted)));
    let builder = match chosen {
        Some(dev) => DeviceSinkBuilder::from_device(dev).or_else(|_| DeviceSinkBuilder::from_default_device()),
        None => DeviceSinkBuilder::from_default_device(),
    }
    .map_err(|e| device_err(&e))?
    .with_error_callback(callback);
    let mut sink = builder.open_sink_or_fallback().map_err(|e| device_err(&e))?;
    sink.log_on_drop(false);
    Ok(sink)
}

fn start_playback(sink: &MixerDeviceSink, wake: &Arc<dyn Fn() + Send + Sync>, shared: &Arc<Shared>, live: &mut Option<Live>, track: Track, start: Duration, play: bool) {
    let old = live.take();
    let fade_in = if old.is_some() { SWITCH_FADE_SECS } else { shared.fade_secs() };
    if !cfg!(target_os = "android") {
        shared.paused.store(!play, Ordering::Relaxed);
    }
    shared.seek_us.store(NO_SEEK, Ordering::Relaxed);
    shared.tap.clear();
    shared.token.store(track.token, Ordering::Release);
    shared.dur_us.store(track.duration.map_or(0, |d| d.as_micros() as u64), Ordering::Relaxed);
    let (token, ctl) = (track.token, Arc::new(SourceCtl::new(wake.clone())));
    let playback = Playback::new(track, ctl.clone(), shared.clone(), start, fade_in);
    #[cfg(target_os = "android")]
    let route = android::attach(sink, Box::new(playback));
    #[cfg(not(target_os = "android"))]
    sink.mixer().add(playback);
    if let Some(old) = old {
        old.ctl.stop_with_fade(SWITCH_FADE_SECS);
    }
    *live = Some(Live {
        #[cfg(target_os = "android")]
        route,
        ctl,
        token,
        seen_joins: 0,
    });
}

fn run(
    device_name: Option<String>,
    rx: mpsc::Receiver<Cmd>,
    wake_tx: Sender<Cmd>,
    shared: Arc<Shared>,
    streams: Arc<Mutex<ActiveStreams>>,
    on_event: Arc<dyn Fn(Event) + Send + Sync>,
    ready: mpsc::SyncSender<Result<(), AudioError>>,
) {
    #[cfg(target_os = "android")]
    let _ = device_name;
    #[cfg(target_os = "android")]
    let initial = android::Output::new(wake_tx.clone());
    #[cfg(not(target_os = "android"))]
    let initial = open_sink(device_name.as_deref(), {
        let on_event = on_event.clone();
        move |err| on_event(Event::DeviceError(err.to_string()))
    });
    let mut output = match initial {
        Ok(sink) => sink,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    if ready.send(Ok(())).is_err() {
        return;
    }
    let emit = |e: Event| on_event(e);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_tx.send(Cmd::Wake);
    });
    let mut live: Option<Live> = None;

    loop {
        #[cfg(target_os = "android")]
        let Some(cmd) = output.receive(&rx, &mut live, &emit) else { break };
        #[cfg(not(target_os = "android"))]
        let Ok(cmd) = rx.recv() else { break };
        #[cfg(not(target_os = "android"))]
        if let Cmd::SetOutputDevice(name) = cmd {
            match open_sink(name.as_deref(), {
                let on_event = on_event.clone();
                move |err| on_event(Event::DeviceError(err.to_string()))
            }) {
                Ok(new_sink) => {
                    let was_paused = shared.paused.load(Ordering::Relaxed);
                    let pos = Duration::from_micros(shared.pos_us.load(Ordering::Relaxed));
                    if let Some(old) = live.take() {
                        old.ctl.stop_with_fade(0.012);
                    }
                    output = new_sink;
                    let (cur, next) = {
                        let st = streams.lock().unwrap_or_else(PoisonError::into_inner);
                        (st.current.clone(), st.next.clone())
                    };
                    if let Some((tok, audio, hint)) = cur
                        && !audio.is_cancelled()
                        && let Ok(track) = Track::open(tok, audio, &hint, pos)
                    {
                        start_playback(&output, &wake, &shared, &mut live, track, pos, !was_paused);
                        if let Some((ntok, naudio, nhint)) = next
                            && !naudio.is_cancelled()
                            && let Some(l) = &live
                            && let Ok(ntrack) = Track::open(ntok, naudio, &nhint, Duration::ZERO)
                        {
                            *l.ctl.lock_next() = Some(ntrack);
                        }
                    }
                }
                Err(e) => emit(Event::DeviceError(e.to_string())),
            }
            continue;
        }
        #[cfg(target_os = "android")]
        let sink = &output.sink;
        #[cfg(not(target_os = "android"))]
        let sink = &output;
        match cmd {
            #[cfg(not(target_os = "android"))]
            Cmd::SetOutputDevice(_) => continue,
            #[cfg(target_os = "android")]
            Cmd::RefreshOutput | Cmd::EnsureOutput | Cmd::SinkDied(_) => continue,
            Cmd::Shutdown => break,
            Cmd::Wake => {}
            Cmd::Load { token, audio, hint, play, start } => {
                if audio.is_cancelled() {
                    continue;
                }
                let check = audio.clone();
                match Track::open(token, audio, &hint, start) {
                    Ok(track) => start_playback(sink, &wake, &shared, &mut live, track, start, play),
                    Err(_) if check.is_cancelled() => {}
                    Err(e) => {
                        if let Some(old) = live.take() {
                            old.ctl.stop_with_fade(shared.fade_secs());
                        }
                        shared.token.store(0, Ordering::Release);
                        shared.pos_us.store(0, Ordering::Relaxed);
                        emit(Event::Error { token, message: e.to_string() });
                    }
                }
            }
            Cmd::Enqueue { token, audio, hint } => {
                if audio.is_cancelled() {
                    continue;
                }
                let check = audio.clone();
                match &live {
                    None => emit(Event::Error { token, message: "nothing is playing to queue a track after".into() }),
                    Some(l) => match Track::open(token, audio, &hint, Duration::ZERO) {
                        Ok(track) => *l.ctl.lock_next() = Some(track),
                        Err(_) if check.is_cancelled() => {}
                        Err(e) => emit(Event::Error { token, message: e.to_string() }),
                    },
                }
            }
            Cmd::Unqueue => {
                if let Some(l) = &live {
                    l.ctl.lock_next().take();
                }
            }
            Cmd::Stop => {
                if let Some(old) = live.take() {
                    old.ctl.stop_with_fade(shared.fade_secs());
                }
                shared.token.store(0, Ordering::Release);
                shared.pos_us.store(0, Ordering::Relaxed);
            }
        }

        let Some(l) = live.as_mut() else { continue };
        let joins = l.ctl.joins.load(Ordering::Acquire);
        if joins != l.seen_joins {
            l.seen_joins = joins;
            l.token = shared.token.load(Ordering::Acquire);
            {
                let mut st = streams.lock().unwrap_or_else(PoisonError::into_inner);
                if st.next.as_ref().is_some_and(|(t, _, _)| *t == l.token) {
                    st.current = st.next.take();
                }
            }
            emit(Event::Advanced { token: l.token });
        }
        if l.ctl.finished.load(Ordering::Acquire) {
            let ended = l.token;
            let leftover = l.ctl.lock_next().take();
            live = None;
            match leftover {
                Some(track) => {
                    let token = track.token;
                    let play = !shared.paused.load(Ordering::Relaxed);
                    {
                        let mut st = streams.lock().unwrap_or_else(PoisonError::into_inner);
                        if st.next.as_ref().is_some_and(|(t, _, _)| *t == token) {
                            st.current = st.next.take();
                        }
                    }
                    start_playback(sink, &wake, &shared, &mut live, track, Duration::ZERO, play);
                    emit(Event::Advanced { token });
                }
                None => {
                    {
                        let mut st = streams.lock().unwrap_or_else(PoisonError::into_inner);
                        if st.current.as_ref().is_some_and(|(t, _, _)| *t == ended) {
                            st.current = None;
                        }
                    }
                    shared.token.store(0, Ordering::Release);
                    emit(Event::Ended { token: ended });
                }
            }
        }
    }

    if let Some(l) = live {
        let fade = shared.fade_secs();
        l.ctl.stop_with_fade(fade);
        // Let the fade-out play so the stream does not end on a click.
        thread::sleep(Duration::from_secs_f32(fade) + Duration::from_millis(28));
    }
    drop(output);
}
