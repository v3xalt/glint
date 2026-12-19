use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use ym_api::Track;

use crate::i18n::{Lang, S};
use crate::store::Repeat;

macro_rules! dlog {
    ($($t:tt)*) => {
        if $crate::platform::debug_on() {
            eprintln!("[desktop] {}", format_args!($($t)*));
        }
    };
}

pub mod bridge;
#[cfg(not(target_os = "android"))]
mod discord;
mod icon;
pub mod sys;
pub mod window_placement;
pub use window_placement as place;

#[cfg(target_os = "android")]
pub(crate) use sys::android;
#[cfg(windows)]
pub use sys::attach_parent_console;
#[cfg(windows)]
pub use sys::resize;
#[cfg(windows)]
pub use sys::smtc::set_app_id;

#[cfg(target_os = "android")]
use sys::android::AndroidSession as Session;
#[cfg(target_os = "linux")]
use sys::linux::Mpris as Session;
#[cfg(target_os = "macos")]
use sys::macos::NowPlaying as Session;
#[cfg(windows)]
use sys::smtc::Smtc as Session;

#[allow(dead_code)]
pub fn set_window_icon() {
    let Some(png) = icon::window_icon() else { return };
    let started = Instant::now();
    match rune::set_app_icon(png) {
        Ok(()) => dlog!("window icon set in {:?}", started.elapsed()),
        Err(e) => dlog!("window icon: {e}"),
    }
}

pub use icon::cover_png;

pub fn debug_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("GLINT_DEBUG").is_some())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Prev,
    /// Toggle like on the playing track.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Like,
    /// Toggle dislike on the playing track.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Dislike,
    /// Cycle repeat mode: Off, All, One.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    CycleRepeat,
    Stop,
    Seek(u64),
    MiniPlayer,
    ToggleWindow,
    CheckUpdates,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    OpenUrl(String),
    Show,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Closed,
    Changing,
    Paused,
    Playing,
}

#[derive(Clone, Copy)]
pub struct Playback<'a> {
    pub track: Option<&'a Track>,
    pub playing: bool,
    pub loading: bool,
    pub pos_ms: u64,
    pub dur_ms: u64,
    pub has_next: bool,
    pub has_prev: bool,
    pub liked: bool,
    pub disliked: bool,
    pub repeat: Repeat,
    pub window_visible: bool,
    pub mini_open: bool,
}

impl Playback<'_> {
    fn menu(&self) -> MenuState {
        MenuState {
            has_track: self.track.is_some(),
            playing: self.playing,
            has_next: self.has_next,
            has_prev: self.has_prev,
            window_visible: self.window_visible,
            mini_open: self.mini_open,
        }
    }

    pub fn status(&self) -> Status {
        match (self.track, self.loading, self.playing) {
            (None, ..) => Status::Closed,
            (_, true, playing) if playing || !cfg!(target_os = "android") => Status::Changing,
            (_, _, true) => Status::Playing,
            _ => Status::Paused,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Timeline {
    pos_ms: u64,
    dur_ms: u64,
    at: Instant,
}

#[derive(Clone, Debug)]
struct Sent {
    track: Option<String>,
    status: Status,
    can_next: bool,
    liked: bool,
    disliked: bool,
    repeat: Repeat,
    timeline: Option<Timeline>,
    lang: Lang,
    menu: MenuState,
    tip: String,
    head: String,
}

impl Sent {
    fn new(lang: Lang) -> Sent {
        Sent {
            track: None,
            status: Status::Closed,
            can_next: false,
            liked: false,
            disliked: false,
            repeat: Repeat::Off,
            timeline: None,
            lang,
            menu: MenuState::default(),
            tip: tooltip(None),
            head: heading(None),
        }
    }

    fn record(&mut self, plan: Plan, now: &Playback<'_>, lang: Lang, at: Instant) {
        if plan.meta {
            self.track = now.track.map(|t| t.id.clone());
            self.tip = tooltip(now.track);
            self.head = heading(now.track);
            self.timeline = None;
        }
        self.status = now.status();
        self.can_next = now.has_next;
        self.liked = now.liked;
        self.disliked = now.disliked;
        self.repeat = now.repeat;
        if plan.timeline {
            self.timeline = Some(Timeline { pos_ms: now.pos_ms, dur_ms: now.dur_ms, at });
        }
        if plan.tray {
            self.lang = lang;
            self.menu = now.menu();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Plan {
    meta: bool,
    status: bool,
    buttons: bool,
    /// The like state and repeat mode for the Android media session and notification.
    extras: bool,
    timeline: bool,
    tray: bool,
}

const SEEK_SLACK_MS: u64 = 1500;

fn plan(sent: &Sent, now: &Playback<'_>, lang: Lang, at: Instant) -> Plan {
    let meta = sent.track.as_deref() != now.track.map(|t| t.id.as_str());
    let status = now.status();
    let timeline = now.track.is_some()
        && now.dur_ms > 0
        && match sent.timeline {
            None => true,
            Some(tl) => meta || status != sent.status || tl.dur_ms != now.dur_ms || drifted(tl, now.pos_ms, status == Status::Playing, at),
        };
    Plan {
        meta,
        status: status != sent.status,
        buttons: now.track.is_some() && (meta || sent.can_next != now.has_next),
        extras: meta || sent.liked != now.liked || sent.disliked != now.disliked || sent.repeat != now.repeat,
        timeline,
        tray: meta || lang != sent.lang || now.menu() != sent.menu,
    }
}

fn drifted(tl: Timeline, pos_ms: u64, playing: bool, at: Instant) -> bool {
    let elapsed = if playing { at.saturating_duration_since(tl.at).as_millis() as u64 } else { 0 };
    pos_ms.abs_diff(tl.pos_ms + elapsed) > SEEK_SLACK_MS
}

const ID_WINDOW: &str = "window";
const ID_MINI: &str = "mini";
const ID_UPDATES: &str = "updates";
const ID_TOGGLE: &str = "toggle";
const ID_PREV: &str = "prev";
const ID_NEXT: &str = "next";
const ID_QUIT: &str = "quit";
const ID_HEAD: &str = "head";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct MenuState {
    has_track: bool,
    playing: bool,
    has_next: bool,
    has_prev: bool,
    window_visible: bool,
    mini_open: bool,
}

fn menu(lang: Lang, head: &str, m: MenuState) -> Vec<TrayItem> {
    let window_label = if m.window_visible { S::TrayHide } else { S::TrayShow };
    let toggle = if m.playing { S::TrayPause } else { S::TrayPlayTrack };
    let mut items = Vec::with_capacity(11);
    if m.has_track && !head.is_empty() {
        items.push(TrayItem::action(ID_HEAD, menu_label(head)).enabled(false));
        items.push(TrayItem::Separator);
    }
    items.push(TrayItem::action(ID_WINDOW, window_label.get(lang)));
    items.push(TrayItem::action(ID_MINI, S::MiniPlayer.get(lang)));
    items.push(TrayItem::action(ID_UPDATES, S::TrayCheckUpdates.get(lang)));
    items.push(TrayItem::Separator);
    items.push(TrayItem::action(ID_TOGGLE, toggle.get(lang)).enabled(m.has_track));
    items.push(TrayItem::action(ID_PREV, S::TrayPrevTrack.get(lang)).enabled(m.has_track && m.has_prev));
    items.push(TrayItem::action(ID_NEXT, S::TrayNextTrack.get(lang)).enabled(m.has_track && m.has_next));
    items.push(TrayItem::Separator);
    items.push(TrayItem::action(ID_QUIT, S::TrayQuitApp.get(lang)));
    items
}

fn menu_label(text: &str) -> String {
    let mark = if cfg!(windows) { "&" } else { "_" };
    text.replace(mark, &mark.repeat(2))
}

const HEADING_MAX: usize = 20;

fn heading(track: Option<&Track>) -> String {
    let Some(t) = track else { return String::new() };
    clip_utf16(&t.full_title(), HEADING_MAX)
}

fn command_for_menu(id: &str) -> Option<Command> {
    Some(match id {
        ID_WINDOW => Command::ToggleWindow,
        ID_MINI => Command::MiniPlayer,
        ID_UPDATES => Command::CheckUpdates,
        ID_TOGGLE => Command::Toggle,
        ID_PREV => Command::Prev,
        ID_NEXT => Command::Next,
        ID_QUIT => Command::Quit,
        _ => return None,
    })
}

fn tooltip(track: Option<&Track>) -> String {
    let Some(t) = track else { return "Glint".into() };
    let artists = t.artists_line();
    let text = if artists.is_empty() { t.full_title() } else { format!("{} — {artists}", t.full_title()) };
    clip_utf16(&text, 120)
}

fn clip_utf16(s: &str, max: usize) -> String {
    if s.encode_utf16().count() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut units = 0;
    for ch in s.chars() {
        if units + ch.len_utf16() > max - 1 {
            break;
        }
        out.push(ch);
        units += ch.len_utf16();
    }
    format!("{}…", out.trim_end())
}

pub struct Desktop {
    on_command: Arc<dyn Fn(Command) + Send + Sync>,
    tray: Option<Tray>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android"))]
    session: Option<Session>,
    #[cfg(not(target_os = "android"))]
    discord: Option<discord::DiscordRpc>,
    #[cfg(not(target_os = "android"))]
    discord_dirty: bool,
    sent: Sent,
}

impl Desktop {
    pub fn start(lang: Lang, want_tray: bool, want_discord: bool, on_command: impl Fn(Command) + Send + Sync + 'static) -> Desktop {
        let on_command: Arc<dyn Fn(Command) + Send + Sync> = Arc::new(on_command);
        let mut d = Desktop {
            #[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android"))]
            session: Session::start(on_command.clone()),
            #[cfg(not(target_os = "android"))]
            discord: None,
            #[cfg(not(target_os = "android"))]
            discord_dirty: false,
            on_command,
            tray: None,
            sent: Sent::new(lang),
        };
        d.set_tray(want_tray);
        d.set_discord_rpc(want_discord);
        d
    }

    pub fn set_discord_rpc(&mut self, on: bool) {
        #[cfg(not(target_os = "android"))]
        match (on, self.discord.is_some()) {
            (true, false) => {
                self.discord = Some(discord::DiscordRpc::start());
                self.discord_dirty = true;
            }
            (false, true) => {
                self.discord = None;
                self.discord_dirty = false;
            }
            _ => {}
        }
        #[cfg(target_os = "android")]
        let _ = on;
    }

    pub fn set_tray(&mut self, on: bool) {
        if cfg!(target_os = "android") {
            return;
        }
        match (on, self.tray.is_some()) {
            (true, false) => self.tray = self.make_tray(),
            (false, true) => {
                self.tray = None;
                dlog!("tray icon removed");
            }
            _ => {}
        }
    }

    pub fn tray_alive(&self) -> bool {
        self.tray.is_some()
    }

    fn make_tray(&self) -> Option<Tray> {
        let cb = self.on_command.clone();
        let icon = TrayIcon::rgba(icon::TRAY_PX, icon::TRAY_PX, icon::app_icon(icon::TRAY_PX));
        let spec = TraySpec::new("glint", "Glint", icon).tooltip(self.sent.tip.clone()).menu(menu(self.sent.lang, &self.sent.head, self.sent.menu));
        let made = Tray::new(spec, move |event| {
            let command = match event {
                TrayEvent::Activate { .. } => Some(Command::Show),
                TrayEvent::Menu(id) => command_for_menu(&id),
                _ => None,
            };
            if let Some(c) = command {
                cb(c);
            }
        });
        match made {
            Ok(tray) => {
                dlog!("tray icon added");
                Some(tray)
            }
            Err(e) => {
                dlog!("tray icon failed: {e}");
                None
            }
        }
    }

    pub fn sync(&mut self, now: &Playback<'_>, lang: Lang, at: Instant) -> bool {
        let plan = plan(&self.sent, now, lang, at);
        #[cfg(not(target_os = "android"))]
        let flush_discord = self.discord_dirty;
        #[cfg(target_os = "android")]
        let flush_discord = false;
        if plan == Plan::default() && !flush_discord {
            return false;
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android"))]
        if let Some(session) = &mut self.session {
            if plan.meta {
                match now.track {
                    Some(t) => session.track(t),
                    None => session.clear(),
                }
            }
            if plan.status {
                session.status(now.status());
            }
            if plan.buttons {
                session.buttons(now.has_next);
            }
            #[cfg(target_os = "android")]
            if plan.extras {
                session.like_repeat(now.liked, now.disliked, now.repeat);
            }
            if plan.timeline {
                session.timeline(now.pos_ms, now.dur_ms);
            }
        }
        #[cfg(not(target_os = "android"))]
        if let Some(rpc) = &mut self.discord
            && (plan.meta || plan.status || plan.timeline || self.discord_dirty)
        {
            self.discord_dirty = false;
            let presence = now.track.map(|t| discord::Presence::from_track(t, now.playing && !now.loading, now.pos_ms, now.dur_ms));
            rpc.update(presence);
        }
        self.sent.record(plan, now, lang, at);
        if plan.tray
            && let Some(tray) = &self.tray
        {
            tray.set_menu(menu(lang, &self.sent.head, self.sent.menu));
            tray.set_tooltip(self.sent.tip.clone());
        }
        cfg!(any(windows, target_os = "macos", target_os = "android")) && plan.meta && now.track.is_some()
    }

    pub fn set_cover(&mut self, track_id: &str, png: Vec<u8>) {
        #[cfg(any(windows, target_os = "macos", target_os = "android"))]
        if let Some(session) = &mut self.session {
            session.cover(track_id, png);
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
        let _ = (track_id, png);
    }

    pub fn shutdown(self) {
        let (done, wait) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("desktop-shutdown".into()).spawn(move || {
            drop(self);
            let _ = done.send(());
        });
        if spawned.is_ok() {
            match wait.recv_timeout(Duration::from_millis(700)) {
                Ok(()) => dlog!("tray icon and media card taken down"),
                Err(_) => dlog!("tray icon and media card still going down after 700 ms; leaving them to the exit"),
            }
        }
    }
}
