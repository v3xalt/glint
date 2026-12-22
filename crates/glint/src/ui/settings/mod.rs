#[cfg(feature = "dev-tools")]
mod dev;
mod general;
mod playback;
mod storage;

use std::sync::{Mutex, OnceLock};

use rune::{Align, Color, Cursor, El, Transition, Tx, col, el, row, text_input};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, SegmentedControl, Switch};

use super::design as ds;
use super::icons;
use super::kit::{self, GlowPress as _, Hover as _, label};
use super::menu;
use crate::app::State;
use crate::i18n::S;
use crate::keys;
use crate::theme::{self as th, veil};

pub(super) use playback::level_w;
pub(crate) use playback::preset_label;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetTab {
    #[default]
    General,
    Sound,
    Player,
    Keys,
    Storage,
    About,
    #[cfg(feature = "dev-tools")]
    Dev,
}

#[cfg(not(feature = "dev-tools"))]
const DESKTOP_TABS: [SetTab; 6] = [SetTab::General, SetTab::Sound, SetTab::Player, SetTab::Keys, SetTab::Storage, SetTab::About];
#[cfg(feature = "dev-tools")]
const DESKTOP_TABS: [SetTab; 7] = [SetTab::General, SetTab::Sound, SetTab::Player, SetTab::Keys, SetTab::Storage, SetTab::About, SetTab::Dev];
#[cfg(not(feature = "dev-tools"))]
const MOBILE_TABS: [SetTab; 5] = [SetTab::General, SetTab::Sound, SetTab::Player, SetTab::Storage, SetTab::About];
#[cfg(feature = "dev-tools")]
const MOBILE_TABS: [SetTab; 6] = [SetTab::General, SetTab::Sound, SetTab::Player, SetTab::Storage, SetTab::About, SetTab::Dev];

impl SetTab {
    fn name(self) -> S {
        match self {
            SetTab::General => S::SetGeneral,
            SetTab::Sound => S::SetSound,
            SetTab::Player => S::SetPlayer,
            SetTab::Keys => S::SetKeys,
            SetTab::Storage => S::Storage,
            SetTab::About => S::AboutApp,
            #[cfg(feature = "dev-tools")]
            SetTab::Dev => S::SetDev,
        }
    }

    fn mobile_name(self) -> S {
        match self {
            SetTab::Player => S::SetScreen,
            other => other.name(),
        }
    }

    fn starts_set(self) -> bool {
        matches!(self, SetTab::Storage)
    }
}

pub(super) fn is_desktop_ui() -> bool {
    !cfg!(target_os = "android") && !kit::is_mobile()
}

impl State {
    pub fn open_settings(&mut self) {
        self.menu_open = false;
        self.close_popover();
        self.blur_edits();
        if !is_desktop_ui() && self.settings_tab == SetTab::Keys {
            self.settings_tab = SetTab::General;
        }
        self.settings_open = true;
        if self.settings.reduce_motion {
            self.settings_pop = crate::app::Pop { t: 1.0, v: 0.0 };
        }
        crate::diag_log::event("ui", &format!("settings open tab={:?}", self.settings_tab));
        self.log_mem("settings:open");
    }

    pub fn close_settings(&mut self) {
        self.settings_open = false;
        if self.settings.reduce_motion {
            self.settings_pop = crate::app::Pop::default();
        }
        self.settings_find.clear();
        self.settings_find.focused = false;
        self.settings_found = None;
        self.rebind = None;
        self.close_popover();
        crate::diag_log::event("ui", "settings close");
        self.log_mem("settings:close");
    }
}

pub(super) const PANE_PAD: f32 = 28.0;
pub(super) const ROW_PAD: f32 = 16.0;
pub(super) const GROUP_R: f32 = 14.0;
const MODAL_R: f32 = 20.0;

const TILE: u32 = 0x121212;
const PAPER: u32 = 0xf4f2ee;

pub(super) fn surface_shell() -> Color {
    if kit::is_mobile() { th::bg() } else { th::sheet_fill(1.0) }
}

fn surface_rail() -> Color {
    if th::light() { th::rgba(0x000000, 0.03) } else { th::rgba(0xffffff, 0.03) }
}

pub fn modal(s: &State, w: f32, h: f32) -> El {
    let k = ds::kit(s);
    let lang = s.lang;
    let light = th::light();
    let mobile = kit::is_mobile();
    let tablet = kit::is_tablet();
    let tab = if !is_desktop_ui() && s.settings_tab == SetTab::Keys { SetTab::General } else { s.settings_tab };

    let cw = if mobile {
        w
    } else if tablet {
        (w - 32.0).clamp(320.0, 820.0)
    } else {
        (w - 48.0).clamp(320.0, 868.0)
    };
    let ch = if mobile {
        h
    } else if tablet {
        (h - 48.0).clamp(320.0, 660.0)
    } else {
        (h - 72.0).clamp(320.0, 648.0)
    };
    let narrow = !mobile && cw < 680.0;

    if let Ok(mut f) = FOUND.lock() {
        *f = s.settings_found.as_ref().map(|(key, _)| (key.clone(), s.pal().accent));
    }

    let active_pill_bg = if light { th::rgb(0xffffff) } else { th::block_raised() };
    let groups: Vec<El> = match tab {
        SetTab::General => general::general(s, &k),
        SetTab::Sound => playback::sound(s, &k),
        SetTab::Player => playback::player(s, &k),
        SetTab::Keys => general::shortcuts(s),
        SetTab::Storage => storage::storage(s, &k),
        SetTab::About => storage::about(s, &k),
        #[cfg(feature = "dev-tools")]
        SetTab::Dev => dev::dev(s, &k),
    };

    let reset_action = match tab {
        SetTab::General if general_changed(s) => Some(reset_icon(&k, "set-general-reset", S::StageReset.get(lang), reset_general)),
        SetTab::Sound if sound_changed(s) => Some(reset_icon(&k, "set-sound-reset", S::StageReset.get(lang), reset_sound)),
        SetTab::Player if player_changed(s) => Some(reset_icon(&k, "set-player-reset", S::StageReset.get(lang), reset_player)),
        SetTab::Keys if !s.settings.keys.is_empty() => Some(reset_icon(&k, "keys-reset", S::StageReset.get(lang), State::reset_keys)),
        SetTab::Storage if s.settings.custom_cache_dir.is_some() || s.settings.audio_cache_limit_mb != 0 => {
            Some(reset_icon(&k, "set-storage-reset", S::StageReset.get(lang), reset_storage))
        }
        SetTab::About if about_changed(s) => Some(reset_icon(&k, "set-about-reset", S::StageReset.get(lang), reset_about)),
        _ => None,
    };

    let t = if s.headless && s.settings_open && s.settings_pop.t == 0.0 { 1.0 } else { s.settings_pop.t.clamp(0.0, 1.0) };
    let e = t * t * (3.0 - 2.0 * t);
    let shell_shadow = th::rgba(0x000000, (if light { 0.16 } else { 0.62 }) * e);

    let head_pl = if mobile {
        16.0 + kit::chrome_leading()
    } else if tablet {
        20.0
    } else {
        PANE_PAD
    };
    let head_pr = if mobile { 16.0 + kit::chrome_trailing() } else { 16.0 };

    let mut card = if mobile {
        let m_head = row()
            .key("set-head")
            .w_full()
            .h(52.0)
            .pl(head_pl)
            .pr(head_pr)
            .gap(10.0)
            .items_center()
            .child(label(S::Settings.get(lang).to_owned(), rune::TextStyle::new(24.0, 780.0).family(th::SANS).tracking(-0.5).lh(28.0), th::text()).grow(1.0).min_w(0.0).truncate())
            .children(reset_action)
            .child(
                row()
                    .key("set-close")
                    .role("button")
                    .label(S::Close.get(lang))
                    .help(S::Close.get(lang))
                    .w(ds::btn_sm_h())
                    .h(ds::btn_sm_h())
                    .radius(ds::btn_sm_h() * 0.5)
                    .center()
                    .fill(th::chip_fill(1.0))
                    .border(1.0, th::chip_border(1.0))
                    .hov(th::chip_hover())
                    .cursor(Cursor::Pointer)
                    .glow_press(ds::btn_sm_h() * 0.5)
                    .on_press(|s: &mut State| s.close_settings())
                    .child(rune::icon(&icons::CLOSE, 16.0).color(th::text().alpha(0.88))),
            );

        let mut pills = row().key("set-m-pills").px(16.0).py(6.0).gap(8.0).items_center();
        for mt in MOBILE_TABS {
            let on = mt == tab;
            let text_col = if on { if light { th::rgb(0xffffff) } else { th::rgb(0x111216) } } else { th::text2() };
            let bg = if on { if light { th::rgb(0x14161c) } else { th::rgb(0xf4f2ee) } } else { th::chip_fill(1.0) };
            let border_c = if on { Color::TRANSPARENT } else { th::chip_border(1.0) };
            let pill = row()
                .key(format!("set-mtab-{mt:?}"))
                .role("tab")
                .label(mt.mobile_name().get(lang))
                .checked(on)
                .h(36.0)
                .px(14.0)
                .gap(7.0)
                .radius(18.0)
                .items_center()
                .fill(bg)
                .border(1.0, border_c)
                .cursor(Cursor::Pointer)
                .glow_press(18.0)
                .on_press(move |s: &mut State| {
                    s.settings_tab = mt;
                    s.rebind = None;
                    s.close_popover();
                })
                .child(label(mt.mobile_name().get(lang).to_owned(), if on { th::BODY_M } else { th::BODY }, text_col));
            pills = pills.child(pill);
        }
        let pill_strip = kit::wheel_to_page(row().key("set-m-strip").w_full().min_w(0.0).scroll_x().scroll_edge_fade(18.0).child(pills));

        let m_list = col().key(format!("set-mobile-{tab:?}")).w_full().px(16.0).pt(10.0).pb(44.0).gap(18.0).children(groups);
        let m_scroll = col().key(format!("set-scroll-{tab:?}")).w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(m_list);

        col()
            .key("set-card")
            .role("dialog")
            .label(S::Settings.get(lang))
            .w(cw)
            .h(ch)
            .pt(kit::safe_top())
            .pb(kit::safe_bottom().max(kit::keyboard_inset()))
            .fill(surface_shell())
            .offset(0.0, (1.0 - e) * 20.0)
            .transition(Transition::none())
            .animated_changes()
            .on_press(|_s: &mut State| {})
            .child(m_head)
            .child(pill_strip)
            .child(m_scroll)
    } else {
        let mut nav = col()
            .key("set-nav")
            .w(if narrow {
                60.0
            } else if tablet {
                188.0
            } else {
                222.0
            })
            .h_full()
            .corners([MODAL_R, 0.0, 0.0, MODAL_R])
            .continuous_corners()
            .padding(14.0)
            .gap(4.0)
            .fill(surface_rail())
            .focusable(true)
            .tab_index(-1);
        nav = nav.pt(if narrow { 56.0 } else { 16.0 });
        let finding = !narrow && !s.settings_find.text.trim().is_empty();
        if !narrow {
            nav = nav.child(find_field(s)).child(el().h(10.0));
        }
        if finding {
            nav = nav.child(found_list(s));
        }
        let tabs: &[SetTab] = if is_desktop_ui() { &DESKTOP_TABS } else { &MOBILE_TABS };
        for &t_item in tabs.iter().filter(|_| !finding) {
            let on = t_item == tab;
            let tab_r = 18.0;
            let mut item = row()
                .key(format!("set-tab-{t_item:?}"))
                .role("tab")
                .label(t_item.name().get(lang))
                .checked(on)
                .w_full()
                .h(38.0)
                .px(if narrow { 0.0 } else { 12.0 })
                .gap(10.0)
                .radius(tab_r)
                .items_center()
                .cursor(Cursor::Pointer)
                .hov(veil(if on { 0.0 } else { 0.05 }))
                .glow_press(tab_r)
                .on_press(move |s: &mut State| {
                    s.settings_tab = t_item;
                    s.settings_find.focused = false;
                    s.rebind = None;
                    s.close_popover();
                });
            if on {
                item = item.child(
                    el().key("set-tab-pill")
                        .matched("set-tab-pill")
                        .matched_in_place()
                        .animated_changes()
                        .motion(th::SLIDE)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(tab_r)
                        .fill(active_pill_bg),
                );
            }
            item = item.child(tab_tile(t_item, on));
            if narrow {
                item = item.justify_center().help(t_item.name().get(lang));
            } else {
                item =
                    item.child(label(t_item.name().get(lang).to_owned(), if on { th::BODY_M } else { th::BODY }, if on { th::text() } else { th::text2() }).truncate().min_w(0.0));
            }
            if t_item.starts_set() {
                nav = nav.child(row().w_full().h(14.0).px(8.0).items_center().child(el().w_full().h(1.0).fill(th::block_sep())));
            }
            nav = nav.child(item);
        }
        if !narrow && !finding {
            nav = nav.child(el().grow(1.0)).child(row().w_full().px(10.0).pb(2.0).items_center().child(label(
                format!("Glint {}{}", env!("CARGO_PKG_VERSION"), if cfg!(feature = "dev-tools") { "-dev" } else { "" }),
                th::MONO,
                th::fade(th::text3(), 0.80),
            )));
        }

        let list = col().key(format!("set-groups-{tab:?}")).w_full().gap(20.0).animated_changes().transition(Transition::none()).children(groups);
        let close = IconButton::new(&icons::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Regular)
            .label(S::Close.get(lang))
            .help(S::Close.get(lang))
            .on_press(|s: &mut State| s.close_settings())
            .build(&k)
            .key("set-close");
        let pane_px = if tablet { 20.0 } else { PANE_PAD };
        let head = row()
            .key("set-head")
            .w_full()
            .h(58.0)
            .pl(head_pl)
            .pr(head_pr)
            .gap(10.0)
            .items_center()
            .child(label(tab.name().get(lang).to_owned(), th::H1, th::text()).grow(1.0).min_w(0.0).truncate())
            .children(reset_action)
            .child(close);
        let scroll = col()
            .key(format!("set-scroll-{tab:?}"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(col().w_full().px(pane_px).pt(16.0).pb(28.0).child(list));

        let pane = col()
            .key("set-pane")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .focusable(true)
            .tab_index(-1)
            .autofocus()
            .child(head)
            .child(el().w_full().h(1.0).fill(th::block_sep()))
            .child(scroll);
        ds::sheet_surface(row().key("set-card").role("dialog").label(S::Settings.get(lang)).w(cw).h(ch).offset(0.0, (1.0 - e) * 14.0), MODAL_R, 1.0)
            .shadow(20.0, 56.0, shell_shadow)
            .transition(Transition::none())
            .animated_changes()
            .on_press(|_s: &mut State| {})
            .child(nav.instant_changes())
            .child(el().w(1.0).h_full().fill(th::block_sep()))
            .child(pane.instant_changes())
    };
    if e < 0.999 {
        card = card.opacity(e);
    }
    if s.settings_open {
        card = card.modal(true, |s: &mut State| s.close_settings());
    }
    let mut backdrop = el().key("settings-modal").absolute(0.0, 0.0).w_full().h_full().center().fill(th::scrim(e)).transition(Transition::none()).instant_changes();
    if s.settings_open {
        backdrop = backdrop.on_press(|s: &mut State| s.close_settings());
    }
    backdrop.child(card)
}

fn reset_icon(k: &rune_kit::Kit, key: &str, text: &str, f: fn(&mut State)) -> El {
    IconButton::new(&icons::RESET).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Regular).label(text).help(text).on_press(f).build(k).key(key.to_owned())
}

static FOUND: Mutex<Option<(String, Color)>> = Mutex::new(None);

pub(crate) fn item_key(name: &str) -> String {
    format!("set-item-{name}")
}

pub(super) fn found_mark(key: &str) -> Option<El> {
    let accent = FOUND.lock().ok().and_then(|f| f.as_ref().filter(|(k, _)| k == key).map(|(_, c)| *c))?;
    Some(
        el().key(format!("{key}-found"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(GROUP_R - 1.0)
            .fill(accent.alpha(0.16))
            .animated_changes()
            .transition(Transition::opacity().springs(th::SWAP)),
    )
}

struct Entry {
    tab: SetTab,
    name: S,
    also: Option<S>,
    key: Option<String>,
}

fn entries(s: &State) -> Vec<Entry> {
    let lang = s.lang;
    let desktop = is_desktop_ui();
    let page = |tab: SetTab| Entry { tab, name: tab.name(), also: None, key: None };
    let set = |tab: SetTab, name: S, also: Option<S>| Entry { tab, name, also, key: Some(item_key(name.get(lang))) };
    let at = |tab: SetTab, name: S, key: &str| Entry { tab, name, also: None, key: Some(key.to_owned()) };

    let mut v = vec![
        page(SetTab::General),
        at(SetTab::General, S::Account, "set-account"),
        at(SetTab::General, S::SignOut, "set-account"),
        at(SetTab::General, S::HolidayMode, "set-holiday"),
        at(SetTab::General, S::WinterFx, "set-holiday"),
        set(SetTab::General, S::Theme, Some(S::SetAppearance)),
        Entry { tab: SetTab::General, name: S::ThemeOled, also: Some(S::SetAppearance), key: Some(item_key(S::Theme.get(lang))) },
        set(SetTab::General, S::Language, Some(S::SetAppearance)),
        set(SetTab::General, S::Butterflies, Some(S::SetAppearance)),
        set(SetTab::General, S::ReduceMotion, Some(S::SetAppearance)),
        set(SetTab::General, S::OfflineMode, Some(S::SetSystemAndSync)),
    ];
    if s.settings.butterflies && !s.settings.reduce_motion {
        v.push(set(SetTab::General, S::ButterflyCount, Some(S::SetAppearance)));
    }
    if desktop {
        v.push(set(SetTab::General, S::DiscordRpc, Some(S::SetSystemAndSync)));
        v.push(set(SetTab::General, S::Autostart, Some(S::SetSystemAndSync)));
        v.push(set(SetTab::General, S::TrayIcon, Some(S::SetSystemAndSync)));
        if s.settings.show_tray {
            v.push(set(SetTab::General, S::CloseToTray, Some(S::SetSystemAndSync)));
            if s.settings.autostart {
                v.push(set(SetTab::General, S::AutostartHidden, Some(S::SetSystemAndSync)));
            }
        }
    }

    v.extend([
        page(SetTab::Sound),
        set(SetTab::Sound, S::Quality, Some(S::SetAudio)),
        set(SetTab::Sound, S::NormalizeVolume, Some(S::SetAudio)),
        set(SetTab::Sound, S::Crossfade, Some(S::SetAudio)),
        set(SetTab::Sound, S::FadeTitle, Some(S::SetAudio)),
        set(SetTab::Sound, S::FckCensor, Some(S::SetBehavior)),
        set(SetTab::Sound, S::PlayOnLaunch, Some(S::SetBehavior)),
        set(SetTab::Sound, S::EqEnabled, Some(S::Equalizer)),
    ]);
    if desktop {
        v.push(set(SetTab::Sound, S::OutputDevice, Some(S::SetAudio)));
    }
    if s.player.eq.enabled {
        v.push(set(SetTab::Sound, S::EqPreset, Some(S::Equalizer)));
    }

    v.extend([page(SetTab::Player), set(SetTab::Player, S::Effects, Some(S::SetPlayerScreen)), set(SetTab::Player, S::Backdrop, Some(S::SetPlayerScreen))]);
    if desktop {
        v.push(set(SetTab::Player, S::PlayerLayout, Some(S::SetPlayerScreen)));
    }
    if s.settings.backdrop.on {
        v.extend([
            set(SetTab::Player, S::BdBlur, Some(S::SetPlayerScreen)),
            set(SetTab::Player, S::BdDim, Some(S::SetPlayerScreen)),
            set(SetTab::Player, S::BdEffect, Some(S::SetPlayerScreen)),
        ]);
    }
    v.extend([
        set(SetTab::Player, S::WordLyrics, Some(S::SetLyrics)),
        set(SetTab::Player, S::PreferWordSynced, Some(S::PreferWordSyncedNote)),
        set(SetTab::Player, S::LyricsFont, Some(S::SetLyrics)),
        set(SetTab::Player, S::LyricSize, Some(S::SetLyrics)),
        set(SetTab::Player, S::LyricAlign, Some(S::SetLyrics)),
    ]);
    if desktop {
        v.extend([
            set(SetTab::Player, S::MiniStyle, Some(S::MiniPlayer)),
            set(SetTab::Player, S::MiniAlwaysOnTop, Some(S::MiniPlayer)),
            set(SetTab::Player, S::MiniOpacity, Some(S::MiniPlayer)),
        ]);
        if s.settings.show_tray && s.settings.close_to_tray {
            v.push(set(SetTab::Player, S::MiniOnClose, Some(S::MiniPlayer)));
        }
        v.push(page(SetTab::Keys));
        v.extend(keys::Act::ALL.into_iter().map(|a| set(SetTab::Keys, a.name(), Some(S::SetKeys))));
        v.push(set(SetTab::Keys, S::ScBack, Some(S::SetKeys)));
    }

    v.extend([page(SetTab::Storage), at(SetTab::Storage, S::StorageUsed, "store-used")]);
    if desktop {
        v.push(set(SetTab::Storage, S::CacheFolder, Some(S::Storage)));
    }
    v.extend([
        set(SetTab::Storage, S::CacheLimit, Some(S::Storage)),
        set(SetTab::Storage, S::SearchHistory, Some(S::SetHistory)),
        set(SetTab::Storage, S::ListeningHistory, Some(S::SetHistory)),
        page(SetTab::About),
        at(SetTab::About, S::Updates, "set-version"),
        set(SetTab::About, S::AutoUpdate, Some(S::Updates)),
        set(SetTab::About, S::ShowFps, Some(S::Diagnostics)),
        set(SetTab::About, S::DiagLogs, Some(S::Diagnostics)),
        at(SetTab::About, S::SourceCode, "set-source"),
        at(SetTab::About, S::ReportIssue, "set-issues"),
        at(SetTab::About, S::License, "set-license"),
    ]);
    v
}

fn found(s: &State) -> Vec<Entry> {
    let Some(q) = crate::fuzzy_match::Query::new(&s.settings_find.text) else { return Vec::new() };
    let lang = s.lang;
    let mut all: Vec<Option<Entry>> = entries(s).into_iter().map(Some).collect();
    let tiers = all.iter().flatten().map(|e| q.tier(&[e.name.get(lang)]).or_else(|| e.also.filter(|a| q.exact(&[a.get(lang)])).map(|_| 0)));
    crate::fuzzy_match::best(tiers.collect::<Vec<_>>()).into_iter().filter_map(|i| all[i].take()).collect()
}

fn open_found(s: &mut State, tab: SetTab, key: Option<String>, tx: &mut Tx) {
    s.settings_tab = tab;
    s.rebind = None;
    s.close_popover();
    s.settings_found = None;
    if let Some(key) = key {
        tx.scroll_center_in(format!("set-scroll-{tab:?}"), key.clone());
        s.settings_found = Some((key, s.now + 1.6));
    }
}

fn find_field(s: &State) -> El {
    let p = s.pal();
    let lang = s.lang;
    let input = text_input(&s.settings_find, th::BODY)
        .key("set-find")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(th::text())
        .placeholder(S::FindSetting.get(lang), th::text3())
        .caret(s.caret_color(s.settings_find.focused, p.accent), p.accent.alpha(0.30))
        .on_edit(|s: &mut State| &mut s.settings_find)
        .on_submit(|s: &mut State, tx: &mut Tx| {
            if let Some(first) = found(s).into_iter().next() {
                open_found(s, first.tab, first.key, tx);
            }
        });
    let clear = (!s.settings_find.text.is_empty()).then(|| kit::search_clear("set-find-clear", lang).on_press(|s: &mut State| s.settings_find.clear()));
    kit::search_field("set-find-field", 32.0, input, clear).w_full()
}

fn found_list(s: &State) -> El {
    let lang = s.lang;
    let hits = found(s);
    if hits.is_empty() {
        return label(S::NoResults.get(lang).to_owned(), th::SMALL, th::text3()).px(8.0).pt(6.0);
    }
    let mut list = col().key("set-found").w_full().gap(2.0);
    for (i, e) in hits.into_iter().take(12).enumerate() {
        let on = e.key.is_none() && e.tab == s.settings_tab;
        let lit = e.key.is_some() && e.key == s.settings_found.as_ref().map(|(k, _)| k.clone());
        let name = e.name.get(lang);
        let mut words = col().grow(1.0).min_w(0.0).gap(1.0).child(label(name.to_owned(), th::BODY, if on || lit { th::text() } else { th::text2() }).truncate().min_w(0.0));
        if e.key.is_some() {
            words = words.child(label(e.tab.name().get(lang).to_owned(), th::SMALL, th::text3()).truncate().min_w(0.0));
        }
        let (tab, key) = (e.tab, e.key);
        list = list.child(
            row()
                .key(format!("set-hit-{i}"))
                .role("button")
                .label(name)
                .w_full()
                .min_h(34.0)
                .px(8.0)
                .py(5.0)
                .gap(10.0)
                .radius(8.0)
                .items_center()
                .cursor(Cursor::Pointer)
                .fill(if on || lit { veil(0.08) } else { Color::TRANSPARENT })
                .hov(veil(0.045))
                .press(veil(0.08))
                .on_press(move |s: &mut State, tx: &mut Tx| open_found(s, tab, key.clone(), tx))
                .child(tab_tile(tab, on || lit))
                .child(words),
        );
    }
    list
}

fn tab_tile(t: SetTab, active: bool) -> El {
    row().w(22.0).h(22.0).center().child(super::shapes::settings_icon(t, active))
}

pub(super) fn group(key: &str, title: Option<&str>, rows: Vec<El>, foot: Option<&str>) -> El {
    let mobile = kit::is_mobile();
    let rad = ds::card_r();
    let row_pad = ds::row_pad_x();
    let mut plate = ds::block_surface(col().key(format!("{key}-plate")).w_full().instant_changes(), rad);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            plate = plate.child(row().w_full().h(1.0).px(row_pad).child(el().grow(1.0).h(1.0).fill(th::block_sep())));
        }
        plate = plate.child(r);
    }
    let mut g = col().key(key.to_owned()).w_full();
    if let Some(t) = title {
        g = g.child(label(t.to_owned(), ds::section_cap(), th::text3()).pl(if mobile { 12.0 } else { 6.0 }).pb(8.0));
    }
    g = g.child(plate);
    if let Some(f) = foot {
        g = g.child(label(f.to_owned(), ds::row_sub(), th::text3()).wrap().align(Align::Start).px(if mobile { 12.0 } else { 6.0 }).pt(8.0));
    }
    g
}

fn words_dim(name: &str, note: Option<&str>, dim: bool) -> El {
    let title_c = if dim { th::fade(th::text(), 0.42) } else { th::text() };
    let note_c = if dim { th::fade(th::text2(), 0.45) } else { th::text2() };
    let mut text = col().grow(1.0).min_w(0.0).gap(2.5).child(label(name.to_owned(), ds::row_title(), title_c));
    if let Some(n) = note {
        text = text.child(label(n.to_owned(), ds::row_sub(), note_c).wrap().align(Align::Start));
    }
    text
}

pub(super) fn item(name: &str, note: Option<&str>, control: El) -> El {
    item_enabled(name, note, control, true)
}

pub(super) fn item_responsive(name: &str, note: Option<&str>, control: El) -> El {
    if kit::is_mobile() { item_below(name, note, control) } else { item(name, note, control) }
}

pub(super) fn item_enabled(name: &str, note: Option<&str>, control: El, enabled: bool) -> El {
    let key = item_key(name);
    row()
        .key(key.clone())
        .w_full()
        .min_h(ds::row_min_h())
        .px(ds::row_pad_x())
        .py(if ds::is_touch() { 13.0 } else { 10.0 })
        .gap(14.0)
        .items_center()
        .children(found_mark(&key))
        .child(words_dim(name, note, !enabled))
        .child(control)
}

pub(super) fn item_below(name: &str, note: Option<&str>, control: El) -> El {
    let key = item_key(name);
    col()
        .key(key.clone())
        .w_full()
        .px(ds::row_pad_x())
        .py(if ds::is_touch() { 14.0 } else { 11.0 })
        .gap(if ds::is_touch() { 11.0 } else { 9.0 })
        .children(found_mark(&key))
        .child(words_dim(name, note, false))
        .child(row().w_full().child(control))
}

pub(super) fn segmented(k: &rune_kit::Kit, names: &[&str], current: usize, pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let mobile = kit::is_mobile();
    let ctrl = SegmentedControl::new(names, Some(current)).on_pick(move |s: &mut State, idx, _tx| pick(s, idx));
    if mobile && names.len() >= 4 {
        return kit::wheel_to_page(row().w_full().min_w(0.0).scroll_x().scroll_edge_fade(18.0).child(ctrl.fit().build(k)));
    }
    let ctrl = if mobile { ctrl.width(None) } else { ctrl.fit() };
    ctrl.build(k)
}

pub(super) fn toggle(k: &rune_kit::Kit, on: bool, name: &str, f: impl Fn(&mut State) + 'static) -> El {
    let sz = if kit::is_mobile() { ControlSize::Regular } else { ControlSize::Small };
    Switch::new(on).label(name).hide_label().control_size(sz).on_toggle(f).build(k)
}

pub(super) fn toggle_enabled(k: &rune_kit::Kit, on: bool, enabled: bool, name: &str, f: impl Fn(&mut State) + 'static) -> El {
    let sz = if kit::is_mobile() { ControlSize::Regular } else { ControlSize::Small };
    Switch::new(on).label(name).hide_label().control_size(sz).disabled(!enabled).on_toggle(f).build(k)
}

pub(super) fn danger_btn(key: &str, name: &str) -> El {
    let red = th::rgb(if th::light() { 0xd93a2b } else { 0xff6b5e });
    let h = ds::btn_sm_h();
    let r = h * 0.5;
    row()
        .key(key.to_owned())
        .role("button")
        .label(name)
        .h(h)
        .px(14.0)
        .gap(7.0)
        .radius(r)
        .items_center()
        .cursor(Cursor::Pointer)
        .fill(red.alpha(0.12))
        .hov(red.alpha(0.19))
        .glow_press(r)
        .child(rune::icon(&icons::TRASH, 15.0).color(red))
        .child(label(name.to_owned(), ds::btn_sm_text(), red))
}

pub(super) fn figure(text: String) -> El {
    label(text, th::TIME, th::text3())
}

pub(crate) fn app_mark(size: f32) -> El {
    type MarkOutline = (Vec<[f32; 2]>, Vec<[f32; 2]>);
    static MARK: OnceLock<MarkOutline> = OnceLock::new();
    let (pebble, glint) = MARK.get_or_init(|| (crate::brand_mark::pebble(160), crate::brand_mark::glint(160)));
    let (tile, paper) = (th::rgb(TILE), th::rgb(PAPER));
    let k = size * 0.78 / crate::brand_mark::GRID;
    let at = size * 0.11;
    let place = |pts: &[[f32; 2]]| pts.iter().map(|&[x, y]| [at + x * k, at + y * k]).collect::<Vec<_>>();
    let shape = rune::Shape::new().fill(place(pebble), paper).fill(place(glint), tile);
    el().w(size).h(size).radius(size * 0.27).fill(tile).border(1.0, Color::WHITE.alpha(0.08)).child(rune::canvas(shape).absolute(0.0, 0.0).w(size).h(size))
}

fn general_changed(s: &State) -> bool {
    let d = crate::store::Settings::default();
    let st = &s.settings;
    st.theme != d.theme
        || st.accent != d.accent
        || st.butterflies != d.butterflies
        || st.butterfly_count != d.butterfly_count
        || st.reduce_motion != d.reduce_motion
        || st.winter_fx != d.winter_fx
        || st.snow_style != d.snow_style
        || st.snow_density != d.snow_density
        || st.offline_mode != d.offline_mode
        || st.discord_rpc != d.discord_rpc
        || st.autostart != d.autostart
        || st.autostart_hidden != d.autostart_hidden
        || st.show_tray != d.show_tray
        || st.close_to_tray != d.close_to_tray
}

fn reset_general(s: &mut State) {
    let d = crate::store::Settings::default();
    s.settings.theme = d.theme;
    s.settings.accent = d.accent;
    s.settings.butterflies = d.butterflies;
    s.settings.butterfly_count = d.butterfly_count;
    s.settings.reduce_motion = d.reduce_motion;
    s.settings.winter_fx = d.winter_fx;
    s.settings.snow_style = d.snow_style;
    s.settings.snow_density = d.snow_density;
    s.set_offline_mode(d.offline_mode);
    s.set_discord_rpc(d.discord_rpc);
    s.set_autostart(d.autostart);
    s.settings.autostart_hidden = d.autostart_hidden;
    s.set_show_tray(d.show_tray);
    s.set_close_to_tray(d.close_to_tray);
    s.mark_settings_dirty();
}

fn sound_changed(s: &State) -> bool {
    let d = crate::store::Settings::default();
    let st = &s.settings;
    let eq = &s.player.eq;
    let out_changed = cfg!(not(target_os = "android")) && st.output_device.is_some();
    st.quality != d.quality
        || out_changed
        || st.normalize_volume != d.normalize_volume
        || st.crossfade_secs != d.crossfade_secs
        || st.fkcensor != d.fkcensor
        || st.play_on_launch != d.play_on_launch
        || eq.enabled != d.eq_enabled
        || (eq.preamp_db - d.eq_preamp).abs() > 0.001
        || eq.gains_db.iter().zip(d.eq_gains.iter()).any(|(a, b)| (a - b).abs() > 0.001)
}

fn reset_sound(s: &mut State) {
    let d = crate::store::Settings::default();
    s.set_quality(d.quality);
    #[cfg(not(target_os = "android"))]
    s.set_output_device(None);
    s.set_normalize_volume(d.normalize_volume);
    s.set_crossfade_secs(d.crossfade_secs);
    s.set_fkcensor(d.fkcensor);
    s.settings.play_on_launch = d.play_on_launch;
    s.player.eq.enabled = d.eq_enabled;
    s.player.eq.preamp_db = d.eq_preamp;
    s.player.eq.gains_db = d.eq_gains;
    s.apply_eq();
    s.mark_settings_dirty();
}

fn player_changed(s: &State) -> bool {
    let d = crate::store::Settings::default();
    let st = &s.settings;
    menu::look_changed(s)
        || st.home_look != d.home_look
        || st.wave_look != d.wave_look
        || st.player_layout != d.player_layout
        || st.word_lyrics != d.word_lyrics
        || st.mini_style != d.mini_style
        || st.mini_always_on_top != d.mini_always_on_top
        || (st.mini_opacity - d.mini_opacity).abs() > 0.001
        || st.mini_on_close != d.mini_on_close
        || st.mini_pos != d.mini_pos
}

fn reset_player(s: &mut State) {
    let d = crate::store::Settings::default();
    menu::reset_look(s);
    s.settings.home_look = d.home_look;
    s.settings.wave_look = d.wave_look;
    s.settings.player_layout = d.player_layout;
    s.settings.word_lyrics = d.word_lyrics;
    s.settings.mini_style = d.mini_style;
    s.settings.mini_always_on_top = d.mini_always_on_top;
    s.settings.mini_opacity = d.mini_opacity;
    s.settings.mini_on_close = d.mini_on_close;
    s.settings.mini_pos = d.mini_pos;
    s.mark_settings_dirty();
}

fn reset_storage(s: &mut State) {
    s.set_custom_cache_dir(None);
    if s.settings.audio_cache_limit_mb != 0 {
        s.settings.audio_cache_limit_mb = 0;
        s.mark_settings_dirty();
    }
}

fn about_changed(s: &State) -> bool {
    let d = crate::store::Settings::default();
    let st = &s.settings;
    st.auto_update != d.auto_update || st.logging != d.logging || st.show_fps != d.show_fps
}

fn reset_about(s: &mut State) {
    let d = crate::store::Settings::default();
    s.set_auto_update(d.auto_update);
    s.settings.logging = d.logging;
    crate::diag_log::set_enabled(d.logging);
    s.settings.show_fps = d.show_fps;
    s.mark_settings_dirty();
}
