use rune::{Align, Cursor, Drag, El, Tx, col, el, icon, row};
use ym_audio::{BANDS, MAX_GAIN_DB};

use super::{ROW_PAD, figure, group, is_desktop_ui, item, item_below, item_responsive, segmented, toggle, toggle_enabled};
use crate::app::{Popover, State};
use crate::i18n::{Lang, S};
use crate::store::{MiniStyle, PlayerLayout, QualityPref};
use crate::theme::{self as th, veil};
use crate::ui::{
    icons,
    kit::{self, GlowPress as _, Hover as _, label},
    menu,
};

const LEVEL_W: f32 = 160.0;
const EQ_H: f32 = 122.0;
const EQ_PAD: f32 = 10.0;
const EQ_W: f32 = 34.0;
const HZ_LABELS: [&str; BANDS] = ["31.5", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
const FADE_MAX_MS: u32 = 1000;
const FADE_STEP_MS: u32 = 10;

pub(super) fn sound(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let desktop = is_desktop_ui();
    let qs = [QualityPref::Saver, QualityPref::Balanced, QualityPref::Best];
    let q = segmented(
        k,
        &[S::QualitySaver.get(lang), S::QualityBalanced.get(lang), S::QualityBest.get(lang)],
        qs.iter().position(|q| *q == s.settings.quality).unwrap_or(2),
        move |s, i| s.set_quality(qs[i]),
    );
    let norm = toggle(k, s.settings.normalize_volume, S::NormalizeVolume.get(lang), |s| s.set_normalize_volume(!s.settings.normalize_volume));
    let cf_vals: [u8; 6] = [0, 2, 4, 6, 8, 12];
    let cf_idx = cf_vals
        .iter()
        .position(|&v| v == s.settings.crossfade_secs)
        .unwrap_or_else(|| cf_vals.iter().enumerate().min_by_key(|(_, v)| v.abs_diff(s.settings.crossfade_secs)).map_or(0, |(i, _)| i));
    let cf_labels: [&str; 6] =
        if lang == Lang::Ru { [S::CrossfadeOff.get(lang), "2с", "4с", "6с", "8с", "12с"] } else { [S::CrossfadeOff.get(lang), "2s", "4s", "6s", "8s", "12s"] };
    let crossfade = segmented(k, &cf_labels, cf_idx, move |s, i| s.set_crossfade_secs(cf_vals[i]));

    let mut audio_rows = vec![item_responsive(S::Quality.get(lang), None, q)];
    if desktop {
        let cur_dev = s.settings.output_device.as_deref().unwrap_or_else(|| S::SystemDefault.get(lang));
        let open = s.popover_open && matches!(s.popover, Some(Popover::OutputDevice { .. }));
        let picker = kit::btn_select("out-dev", cur_dev, 200.0, open).on_press(|s: &mut State| s.open_popover(Popover::OutputDevice { anchor: "out-dev".into() }));
        audio_rows.push(item(S::OutputDevice.get(lang), None, picker));
    }
    audio_rows.push(item(S::NormalizeVolume.get(lang), Some(S::NormalizeVolumeNote.get(lang)), norm));
    audio_rows.push(item_responsive(S::Crossfade.get(lang), None, crossfade));
    audio_rows.push(fade_row(s));

    let censor = toggle(k, s.settings.fkcensor, S::FckCensor.get(lang), |s| s.set_fkcensor(!s.settings.fkcensor));
    let launch = toggle(k, s.settings.play_on_launch, S::PlayOnLaunch.get(lang), |s| {
        s.settings.play_on_launch = !s.settings.play_on_launch;
        s.mark_settings_dirty();
    });
    let behavior_rows = vec![item(S::FckCensor.get(lang), Some(S::FckCensorNote.get(lang)), censor), item(S::PlayOnLaunch.get(lang), None, launch)];

    vec![group("set-sound", Some(S::SetAudio.get(lang)), audio_rows, None), group("set-behavior", Some(S::SetBehavior.get(lang)), behavior_rows, None), equalizer(s, k)]
}

fn home_player_group(s: &State, k: &rune_kit::Kit) -> El {
    let ru = s.lang == Lang::Ru;
    let mobile = kit::is_mobile();
    let sizes: [&str; 3] = if ru { ["Малая", "Средняя", "Крупная"] } else { ["Small", "Medium", "Large"] };
    let styles: [&str; 3] = if ru { ["Стекло", "Минимал", "Плотный"] } else { ["Glass", "Minimal", "Solid"] };

    let size_ctl = segmented(k, &sizes, usize::from(s.settings.home_look.cover_size.min(2)), |s, i| {
        s.settings.home_look.cover_size = i as u8;
        s.mark_settings_dirty();
    });
    let style_ctl = segmented(k, &styles, usize::from(s.settings.home_look.bar_style.min(2)), |s, i| {
        s.settings.home_look.bar_style = i as u8;
        s.mark_settings_dirty();
    });

    let mut rows = vec![item_responsive(if ru { "Размер обложки" } else { "Cover size" }, None, size_ctl)];
    if mobile {
        rows.push(item_responsive(if ru { "Стиль кнопок" } else { "Controls style" }, None, style_ctl));
        rows.push(item(
            if ru { "Соседние обложки" } else { "Side cover peek" },
            None,
            toggle(k, s.settings.home_look.show_peek, if ru { "Соседние обложки" } else { "Side cover peek" }, |s| {
                s.settings.home_look.show_peek = !s.settings.home_look.show_peek;
                s.mark_settings_dirty();
            }),
        ));
        rows.push(item(
            if ru { "Прогресс трека" } else { "Track progress" },
            None,
            toggle(k, s.settings.home_look.show_progress, if ru { "Прогресс трека" } else { "Track progress" }, |s| {
                s.settings.home_look.show_progress = !s.settings.home_look.show_progress;
                s.mark_settings_dirty();
            }),
        ));
        rows.push(item(
            if ru { "Лента Моих волн" } else { "My Waves strip" },
            None,
            toggle(k, s.settings.home_look.show_waves, if ru { "Лента Моих волн" } else { "My Waves strip" }, |s| {
                s.settings.home_look.show_waves = !s.settings.home_look.show_waves;
                s.mark_settings_dirty();
            }),
        ));
    }
    group("set-home-player", Some(if ru { "Главная и Моя волна" } else { "Home & My Wave" }), rows, None)
}

fn fade_row(s: &State) -> El {
    let lang = s.lang;
    let value = s.settings.fade_ms.clamp(0, FADE_MAX_MS);
    let frac = value as f32 / FADE_MAX_MS as f32;
    let readout = if value == 0 { S::FadeOff.get(lang).to_owned() } else { format!("{value} {}", S::FadeMs.get(lang)) };
    // Fixed readout width keeps the slider track still as the label switches between Off, 50 ms and 1000 ms.
    let readout = figure(readout).w(60.0).align(Align::End);
    let control = row().gap(10.0).items_center().child(readout).child(level_w("set-fade-ms", frac, 110.0, |s, f| {
        let steps = (f * FADE_MAX_MS as f32 / FADE_STEP_MS as f32).round() as u32;
        s.settings.fade_ms = (steps * FADE_STEP_MS).min(FADE_MAX_MS);
        s.mark_settings_dirty();
    }));
    item_responsive(S::FadeTitle.get(lang), Some(S::FadeNote.get(lang)), control)
}

pub(super) fn player(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let desktop = is_desktop_ui();
    let mut screen = Vec::new();
    if desktop {
        let layouts = [PlayerLayout::Auto, PlayerLayout::Comfortable, PlayerLayout::Compact, PlayerLayout::Cover];
        let layout = segmented(
            k,
            &[S::PlayerLayoutAuto.get(lang), S::PlayerLayoutComfortable.get(lang), S::PlayerLayoutCompact.get(lang), S::PlayerLayoutCover.get(lang)],
            layouts.iter().position(|l| *l == s.settings.player_layout).unwrap_or(0),
            move |s, i| {
                s.settings.player_layout = layouts[i];
                s.mark_settings_dirty();
            },
        );
        screen.push(item_responsive(S::PlayerLayout.get(lang), None, layout));
    }
    let stage_fx = toggle(k, s.settings.stage.effects > 0, S::Effects.get(lang), |s| {
        s.settings.stage.effects = u8::from(s.settings.stage.effects == 0);
        s.mark_settings_dirty();
    });
    screen.push(item(S::Effects.get(lang), None, stage_fx));
    screen.extend(backdrop_rows(s, k));

    let mut out = vec![home_player_group(s, k), group("set-screen", Some(S::SetPlayerScreen.get(lang)), screen, None), lyrics(s, k)];
    if desktop {
        out.push(mini_section(s, k));
    }
    out
}

fn look_choice(s: &State, k: &rune_kit::Kit, i: usize, opts: [S; 3]) -> El {
    let names = opts.map(|o| o.get(s.lang));
    segmented(k, &names, usize::from(menu::stage_value(s, i)), move |s, v| menu::set_stage_value(s, i, v as u8))
}

fn backdrop_rows(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let look = s.settings.backdrop;
    let pick = |key: &str, name: &str| kit::btn_small(key.to_owned(), name, None).on_press(|s: &mut State, tx: &mut Tx| s.pick_backdrop(tx));
    if !look.on {
        return vec![item(S::Backdrop.get(lang), None, pick("bd-pick", S::BdPick.get(lang)))];
    }
    let remove = row()
        .key("bd-remove")
        .role("button")
        .label(S::BdRemove.get(lang))
        .help(S::BdRemove.get(lang))
        .w(30.0)
        .h(30.0)
        .radius(15.0)
        .center()
        .fill(th::chip_fill(1.0))
        .border(1.0, th::chip_border(1.0))
        .cursor(Cursor::Pointer)
        .hov(th::chip_hover())
        .glow_press(15.0)
        .on_press(|s: &mut State| s.drop_backdrop())
        .child(icon(&icons::CLOSE, 13.0).color(th::text2()));
    let buttons = row().gap(6.0).items_center().child(pick("bd-change", S::BdChange.get(lang))).child(remove);
    let effect = segmented(k, &crate::backdrop::EFFECTS.map(|e| e.get(lang)), usize::from(look.effect), |s, i| {
        s.settings.backdrop.effect = i as u8;
        s.mark_settings_dirty();
    });
    vec![
        item(S::Backdrop.get(lang), None, buttons),
        item(
            S::BdBlur.get(lang),
            None,
            level("bd-blur", look.blur, |s, f| {
                s.settings.backdrop.blur = f;
                s.mark_settings_dirty();
            }),
        ),
        item(
            S::BdDim.get(lang),
            None,
            level("bd-dim", look.dim, |s, f| {
                s.settings.backdrop.dim = f;
                s.mark_settings_dirty();
            }),
        ),
        item_below(S::BdEffect.get(lang), None, effect),
    ]
}

fn level(key: &str, value: f32, set: impl Fn(&mut State, f32) + 'static) -> El {
    level_w(key, value, LEVEL_W, set)
}

pub(in crate::ui) fn level_w(key: &str, value: f32, lw: f32, set: impl Fn(&mut State, f32) + 'static) -> El {
    let v = value.clamp(0.0, 1.0);
    let ink = th::text();
    el().key(key.to_owned())
        .role("slider")
        .w(lw)
        .h(22.0)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let f = if d.w > 0.0 { (d.x / d.w).clamp(0.0, 1.0) } else { 0.0 };
            set(s, (f * 100.0).round() / 100.0);
        })
        .child(el().absolute(0.0, 9.5).w(lw).h(3.0).radius(1.5).fill(veil(0.12)))
        .child(el().absolute(0.0, 9.5).w((lw * v).max(3.0)).h(3.0).radius(1.5).fill(ink))
        .child(el().absolute((lw * v - 6.5).clamp(0.0, lw - 13.0), 4.5).w(13.0).h(13.0).radius(6.5).fill(ink))
}

pub(super) fn lyrics(s: &State, k: &rune_kit::Kit) -> El {
    let lang = s.lang;
    let word_lyrics = toggle(k, s.settings.word_lyrics, S::WordLyrics.get(lang), |s| s.set_word_lyrics(!s.settings.word_lyrics));
    let prefer_word = toggle(k, s.settings.prefer_word_synced, S::PreferWordSynced.get(lang), |s| s.set_prefer_word_synced(!s.settings.prefer_word_synced));
    let font = s.settings.lyric_look.font;
    let faces = segmented(k, &["Commissioner", "Onest", "Cormorant"], usize::from(font), |s, i| {
        s.settings.lyric_look.font = i as u8;
        s.mark_settings_dirty();
    });
    let mut rows = vec![item(S::WordLyrics.get(lang), None, word_lyrics), item_responsive(S::LyricsFont.get(lang), None, faces)];
    for (j, (name, opts)) in menu::lyric_rows().into_iter().enumerate() {
        rows.push(item_responsive(name.get(lang), None, look_choice(s, k, 1 + j, opts)));
    }
    rows.push(item(S::PreferWordSynced.get(lang), Some(S::PreferWordSyncedNote.get(lang)), prefer_word));
    rows.extend(lyrics_source_rows(s, k));
    // The provider order only decides the winner while the sources are asked one by one.
    let foot = (!s.settings.prefer_word_synced).then(|| S::LyricsSourcesNote.get(lang));
    group("set-lyrics", Some(S::SetLyrics.get(lang)), rows, foot)
}

fn provider_name(provider: ym_api::LyricsProvider, lang: Lang) -> &'static str {
    let name = match provider {
        ym_api::LyricsProvider::Yandex => S::ProviderYandex,
        ym_api::LyricsProvider::LrcRed => S::ProviderLrcRed,
        ym_api::LyricsProvider::SpicyLyrics => S::ProviderSpicyLyrics,
        ym_api::LyricsProvider::Musixmatch => S::ProviderMusixmatch,
        ym_api::LyricsProvider::NetEase => S::ProviderNetEase,
        ym_api::LyricsProvider::Lrclib => S::ProviderLrclib,
        ym_api::LyricsProvider::Unknown => S::ProviderUnknown,
    };
    name.get(lang)
}

fn change_lyrics_sources(s: &mut State) {
    s.lyrics.for_track = None;
    s.apply_lrc();
    s.load_lyrics_for_current();
    s.mark_settings_dirty();
}

fn lyrics_source_rows(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let count = s.settings.lyrics_providers.len();
    let size = if kit::is_mobile() { 36.0 } else { 30.0 };
    let mut rows = Vec::with_capacity(count);
    for idx in 0..count {
        let pref = s.settings.lyrics_providers[idx];
        let name = provider_name(pref.provider, lang);
        let off = pref.provider == ym_api::LyricsProvider::LrcRed && !s.settings.word_lyrics;
        let enabled = toggle_enabled(k, pref.enabled, !off, name, move |s| {
            if let Some(p) = s.settings.lyrics_providers.get_mut(idx) {
                p.enabled = !p.enabled;
            }
            change_lyrics_sources(s);
        });
        let up_label = S::LyricsMoveUp.get(lang);
        let down_label = S::LyricsMoveDown.get(lang);
        let up = if idx > 0 && !off {
            kit::quiet_btn(format!("lyrics-up-{idx}"), &icons::TREND_UP, 12.0, size, th::text2(), up_label).on_press(move |s: &mut State| {
                s.settings.lyrics_providers.swap(idx, idx - 1);
                change_lyrics_sources(s);
            })
        } else {
            kit::quiet_off(format!("lyrics-up-{idx}"), &icons::TREND_UP, 12.0, size, up_label)
        };
        let down = if idx + 1 < count && !off {
            kit::quiet_btn(format!("lyrics-down-{idx}"), &icons::TREND_DOWN, 12.0, size, th::text2(), down_label).on_press(move |s: &mut State| {
                s.settings.lyrics_providers.swap(idx, idx + 1);
                change_lyrics_sources(s);
            })
        } else {
            kit::quiet_off(format!("lyrics-down-{idx}"), &icons::TREND_DOWN, 12.0, size, down_label)
        };
        let controls = row().gap(6.0).items_center().child(up).child(down).child(enabled);
        rows.push(item_responsive(name, None, controls));
    }
    rows
}

fn mini_section(s: &State, k: &rune_kit::Kit) -> El {
    let lang = s.lang;
    let mini_styles = [MiniStyle::Compact, MiniStyle::Standard, MiniStyle::Cover];
    let mini_style_idx = mini_styles.iter().position(|st| *st == s.settings.mini_style).unwrap_or(1);
    let mini_style_ctl = segmented(k, &[S::MiniCompact.get(lang), S::MiniStandard.get(lang), S::MiniCover.get(lang)], mini_style_idx, move |s, i| s.set_mini_style(mini_styles[i]));
    let op_frac = ((s.settings.mini_opacity.clamp(0.65, 1.0) - 0.65) / 0.35).clamp(0.0, 1.0);
    let op_pct = format!("{}%", (s.settings.mini_opacity.clamp(0.65, 1.0) * 100.0).round() as i32);
    let op_ctl = row().gap(10.0).items_center().child(figure(op_pct)).child(level_w("set-mini-opacity", op_frac, 110.0, |s, f| {
        s.set_mini_opacity(0.65 + f * 0.35);
    }));
    let mut rows = vec![
        item(S::MiniStyle.get(lang), None, mini_style_ctl),
        item(
            S::MiniAlwaysOnTop.get(lang),
            None,
            toggle(k, s.settings.mini_always_on_top, S::MiniAlwaysOnTop.get(lang), |s| s.set_mini_always_on_top(!s.settings.mini_always_on_top)),
        ),
        item(S::MiniOpacity.get(lang), None, op_ctl),
    ];
    if s.settings.show_tray && s.settings.close_to_tray {
        rows.push(item(
            S::MiniOnClose.get(lang),
            None,
            toggle(k, s.settings.mini_on_close, S::MiniOnClose.get(lang), |s| {
                s.settings.mini_on_close = !s.settings.mini_on_close;
                s.mark_settings_dirty();
            }),
        ));
    }
    group("set-mini", Some(S::MiniPlayer.get(lang)), rows, None)
}

pub(crate) fn preset_label(name: &str, lang: Lang) -> String {
    match (name, lang) {
        ("flat", _) => S::Flat.get(lang).to_owned(),
        ("bass", _) => S::BassBoost.get(lang).to_owned(),
        ("treble", _) => S::Bright.get(lang).to_owned(),
        ("vocal", _) => S::Vocal.get(lang).to_owned(),
        ("rock", Lang::Ru) => "Рок".to_owned(),
        ("pop", Lang::Ru) => "Поп".to_owned(),
        ("electronic", Lang::Ru) => "Электроника".to_owned(),
        ("acoustic", Lang::Ru) => "Акустика".to_owned(),
        ("classical", Lang::Ru) => "Классика".to_owned(),
        ("loudness", Lang::Ru) => "Громкость".to_owned(),
        (other, _) => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

const HZ_LABELS_COMPACT: [&str; BANDS] = ["32", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

fn eq_band(s: &State, i: usize, mobile: bool) -> El {
    let g = s.player.eq.gains_db[i];
    let eq_h = if mobile { 132.0 } else { EQ_H };
    let band_w = if mobile { 28.0 } else { EQ_W };
    let usable = eq_h - 2.0 * EQ_PAD;
    let knob_y = EQ_PAD + (0.5 - g / (2.0 * MAX_GAIN_DB)) * usable;
    let mid_y = EQ_PAD + 0.5 * usable;
    let (top, height) = if knob_y < mid_y { (knob_y, mid_y - knob_y) } else { (mid_y, knob_y - mid_y) };
    let color = th::text();
    let rail = veil(0.12);
    let tick = veil(0.22);
    let value = if g.abs() < 0.05 {
        "0".to_owned()
    } else if mobile && (g - g.round()).abs() < 0.05 {
        format!("{:+.0}", g.round())
    } else {
        format!("{g:+.1}")
    };
    let mx = band_w * 0.5;
    let hz = if mobile { HZ_LABELS_COMPACT[i] } else { HZ_LABELS[i] };
    let mono = if mobile { rune::TextStyle::new(10.0, 500.0).family(th::SANS).lh(12.0).features("'tnum' 1") } else { th::MONO };

    let slider = el()
        .key(format!("eq-{i}"))
        .role("slider")
        .label(format!("{hz} Hz"))
        .w(band_w)
        .h(eq_h)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            if d.cancelled() {
                return;
            }
            let f = ((d.y - EQ_PAD) / usable).clamp(0.0, 1.0);
            let mut gain = ((0.5 - f) * 2.0 * MAX_GAIN_DB * 2.0).round() / 2.0;
            if gain.abs() <= 0.5 {
                gain = 0.0;
            }
            if (s.player.eq.gains_db[i] - gain).abs() > f32::EPSILON {
                s.player.eq.gains_db[i] = gain;
                s.apply_eq();
            }
        })
        .touch_drags_at_once()
        .child(el().absolute(mx - 1.0, EQ_PAD).w(2.0).h(usable).radius(1.0).fill(rail))
        .child(el().absolute(mx - 5.0, mid_y - 0.5).w(10.0).h(1.0).fill(tick))
        .child(el().absolute(mx - 1.5, top).w(3.0).h(height.max(0.5)).radius(1.5).fill(color))
        .child(el().absolute(mx - 5.5, knob_y - 5.5).w(11.0).h(11.0).radius(5.5).fill(color));

    let mut c = col().key(format!("eq-col-{i}")).gap(4.0).items_center();
    c = if mobile { c.grow(1.0).min_w(0.0) } else { c.w(EQ_W) };
    c.child(label(value, mono, th::text2())).child(slider).child(label(hz, mono, th::text3()))
}

fn equalizer(s: &State, k: &rune_kit::Kit) -> El {
    let lang = s.lang;
    let enabled = s.player.eq.enabled;
    let on = toggle(k, enabled, S::EqEnabled.get(lang), |s| {
        s.player.eq.enabled = !s.player.eq.enabled;
        s.apply_eq();
    });
    let mut rows = vec![item(S::EqEnabled.get(lang), None, on)];
    if enabled {
        let current = s.player.eq.preset_name().map_or_else(|| "—".to_owned(), |n| preset_label(n, lang));
        let open = s.popover_open && matches!(s.popover, Some(Popover::EqPreset { .. }));
        let presets = kit::btn_select("eq-preset", &current, 152.0, open).on_press(|s: &mut State| s.open_popover(Popover::EqPreset { anchor: "eq-preset".into() }));
        let reset = kit::btn_small("eq-reset", S::EqReset.get(lang), None).on_press(|s: &mut State| {
            s.player.eq.gains_db = [0.0; BANDS];
            s.player.eq.preamp_db = 0.0;
            s.apply_eq();
        });
        let mobile = kit::is_mobile();
        let bands = if mobile {
            row().w_full().px(8.0).pt(12.0).pb(12.0).children((0..BANDS).map(|i| eq_band(s, i, true)))
        } else {
            row().w_full().px(ROW_PAD - 4.0).pt(12.0).pb(10.0).justify_between().children((0..BANDS).map(|i| eq_band(s, i, false)))
        };
        rows.push(item_responsive(S::EqPreset.get(lang), None, row().gap(8.0).items_center().child(presets).child(reset)));
        rows.push(bands);
    }
    group("set-eq", Some(S::Equalizer.get(lang)), rows, None)
}
