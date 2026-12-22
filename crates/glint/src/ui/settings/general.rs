use rune::{Align, Color, Cursor, El, Tx, col, icon, row};

use super::{ROW_PAD, figure, found_mark, group, is_desktop_ui, item, item_enabled, item_key, item_responsive, segmented, toggle, toggle_enabled};
use crate::app::State;
use crate::i18n::{Lang, S};
use crate::keys::{self, Act};
use crate::store::{SnowDensity, SnowStyle, ThemeMode};
use crate::theme::{self as th, veil};
use crate::ui::{
    design as ds, dock, icons,
    kit::{self, GlowPress as _, Hover as _, label},
};

fn account_card(s: &State) -> El {
    let lang = s.lang;
    let (name, login) = match &s.account {
        Some(a) => {
            let shown = if a.display_name.is_empty() { a.login.clone() } else { a.display_name.clone() };
            (shown, Some(a.login.clone()))
        }
        None => (String::new(), None),
    };
    let first = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let title = row().gap(8.0).items_center().child(label(name, ds::row_title(), th::text()).truncate().min_w(0.0));
    let mut info = col().grow(1.0).min_w(0.0).gap(2.5).child(title);
    if let Some(login) = login {
        let peek = s.id_peek;
        let shown = if peek { login } else { "•".repeat(login.chars().count().clamp(6, 10)) };
        info = info.child(
            label(shown, ds::row_sub(), if peek { th::text2() } else { th::text3() })
                .key("set-login")
                .truncate()
                .min_w(0.0)
                .cursor(Cursor::Default)
                .help(if peek { "" } else { S::IdHidden.get(lang) })
                .on_hover_change(|s: &mut State, on: bool, _tx: &mut Tx| s.id_peek = on),
        );
    }
    let mobile = kit::is_mobile();
    let sign_out = if mobile {
        let sh = ds::btn_sm_h();
        let sr = sh * 0.5;
        row()
            .key("set-signout")
            .role("button")
            .label(S::SignOutAccount.get(lang))
            .help(S::SignOutAccount.get(lang))
            .w(sh)
            .h(sh)
            .radius(sr)
            .center()
            .cursor(Cursor::Pointer)
            .fill(th::chip_fill(1.0))
            .border(1.0, th::chip_border(1.0))
            .hov(th::chip_hover())
            .glow_press(sr)
            .on_press(|s: &mut State| s.sign_out())
            .child(icon(&icons::SIGN_OUT, 16.0).color(th::text2()))
    } else {
        kit::btn_small("set-signout", S::SignOutAccount.get(lang), Some(&icons::SIGN_OUT)).on_press(|s: &mut State| s.sign_out())
    };
    ds::block_surface(row().key("set-account").w_full().px(ds::row_pad_x()).py(if mobile { 14.0 } else { 13.0 }).gap(14.0).items_center(), ds::card_r())
        .children(found_mark("set-account"))
        .child(dock::account_picture(s, if mobile { 42.0 } else { 44.0 }, &first))
        .child(info)
        .child(sign_out)
}

fn holiday_card(s: &State, k: &rune_kit::Kit) -> El {
    let lang = s.lang;
    let on = s.settings.winter_fx;
    let mobile = kit::is_mobile();

    let copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.5)
        .child(label(S::HolidayMode.get(lang).to_owned(), ds::row_title(), th::text()))
        .child(label(S::HolidayModeHint.get(lang).to_owned(), ds::row_sub(), th::text2()).wrap().align(Align::Start));

    let sw = toggle(k, on, S::HolidayMode.get(lang), |s| {
        s.settings.winter_fx = !s.settings.winter_fx;
        s.mark_settings_dirty();
    });

    let preview_btn = on.then(|| {
        kit::btn_small("set-ny-preview", S::NewYearPreview.get(lang), Some(&icons::SPARKLE)).on_press(|s: &mut State| {
            s.close_settings();
            s.open_new_year_greeting(None);
        })
    });

    let clear_btn = on.then(|| {
        kit::btn_small("set-snow-clear", S::ClearSnow.get(lang), None).on_press(|_s: &mut State| {
            crate::fx::trigger_snow_clear();
        })
    });

    let styles = [SnowStyle::Flakes, SnowStyle::Mixed, SnowStyle::Snow];
    let style_ctrl = segmented(
        k,
        &[S::SnowFlakes.get(lang), S::SnowMixed.get(lang), S::SnowDots.get(lang)],
        styles.iter().position(|m| *m == s.settings.snow_style).unwrap_or(0),
        move |s, i| {
            s.settings.snow_style = styles[i];
            s.mark_settings_dirty();
        },
    );

    let densities = [SnowDensity::Light, SnowDensity::Normal, SnowDensity::Heavy];
    let density_ctrl = segmented(
        k,
        &[S::SnowLight.get(lang), S::SnowNormal.get(lang), S::SnowHeavy.get(lang)],
        densities.iter().position(|m| *m == s.settings.snow_density).unwrap_or(1),
        move |s, i| {
            s.settings.snow_density = densities[i];
            s.mark_settings_dirty();
        },
    );

    let mut inner = col().key("set-holiday").w_full().px(ds::row_pad_x()).py(if mobile { 14.0 } else { 13.0 }).gap(12.0);
    if mobile {
        inner = inner.child(row().w_full().gap(12.0).items_center().child(copy).child(sw));
        if preview_btn.is_some() || clear_btn.is_some() {
            let mut actions = row().w_full().gap(8.0);
            if let Some(btn) = preview_btn {
                actions = actions.child(btn.grow(1.0).justify_center());
            }
            if let Some(btn) = clear_btn {
                actions = actions.child(btn.grow(1.0).justify_center());
            }
            inner = inner.child(actions);
        }
    } else {
        inner = inner.child(row().w_full().gap(10.0).items_center().child(copy).children(clear_btn).children(preview_btn).child(sw));
    }

    if on {
        let sep = || rune::el().w_full().h(1.0).fill(veil(0.07));
        let sub_row = |title: &str, ctrl: El| {
            if mobile {
                col().w_full().gap(8.0).child(label(title.to_owned(), ds::row_sub(), th::text2())).child(ctrl)
            } else {
                row().w_full().gap(12.0).items_center().justify_between().child(label(title.to_owned(), ds::row_sub(), th::text2())).child(ctrl)
            }
        };
        inner = inner.child(sep()).child(sub_row(S::SnowStyleLabel.get(lang), style_ctrl)).child(sub_row(S::SnowDensityLabel.get(lang), density_ctrl));
    }

    ds::block_surface(inner, ds::card_r()).children(found_mark("set-holiday"))
}

pub(super) fn general(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let desktop = is_desktop_ui();
    let mobile = kit::is_mobile();

    let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
    let current = if s.settings.oled && s.settings.theme == ThemeMode::Dark { 3 } else { modes.iter().position(|m| *m == s.settings.theme).unwrap_or(0) };
    let theme_names = [S::ThemeDark.get(lang), S::ThemeLight.get(lang), S::ThemeSystem.get(lang), S::ThemeOled.get(lang)];
    let theme_ctrl = rune_kit::SegmentedControl::new(&theme_names, Some(current));
    let theme_ctrl = if kit::is_mobile() { theme_ctrl.width(None) } else { theme_ctrl.fit() };
    let theme = theme_ctrl
        .on_pick(move |s: &mut State, i, _tx| {
            s.settings.theme = match i {
                0 | 3 => ThemeMode::Dark,
                1 => ThemeMode::Light,
                _ => ThemeMode::System,
            };
            s.settings.oled = i == 3;
            s.mark_settings_dirty();
        })
        .build(k);
    let langs = [Lang::En, Lang::Ru];
    let language = segmented(k, &["English", "Русский"], langs.iter().position(|l| *l == s.lang).unwrap_or(0), move |s, i| s.set_lang(langs[i]));

    let bugs_ok = !s.settings.reduce_motion;
    let butterflies = toggle_enabled(k, s.settings.butterflies && bugs_ok, bugs_ok, S::Butterflies.get(lang), |s| {
        s.settings.butterflies = !s.settings.butterflies;
        s.mark_settings_dirty();
    });
    let motion = toggle(k, s.settings.reduce_motion, S::ReduceMotion.get(lang), |s| {
        s.settings.reduce_motion = !s.settings.reduce_motion;
        s.mark_settings_dirty();
    });

    let mut appearance_rows = vec![
        item_responsive(S::Theme.get(lang), None, theme),
        item_responsive(S::Language.get(lang), None, language),
        item_enabled(S::Butterflies.get(lang), None, butterflies, bugs_ok),
    ];
    if s.settings.butterflies && bugs_ok {
        let count = s.settings.butterfly_count.clamp(1, 10);
        if mobile {
            let step_btn = |key: &'static str, glyph: &'static str, enabled: bool, delta: i8| {
                let mut b =
                    row().key(key).role("button").label(glyph).w(32.0).h(32.0).radius(16.0).center().fill(th::chip_fill(1.0)).border(1.0, th::chip_border(1.0)).child(label(
                        glyph,
                        rune::TextStyle::new(15.5, 600.0).family(th::SANS).lh(16.0),
                        if enabled { th::text() } else { th::fade(th::text3(), 0.55) },
                    ));
                if enabled {
                    b = b.cursor(Cursor::Pointer).hov(th::chip_hover()).glow_press(16.0).on_press(move |s: &mut State| {
                        let cur = s.settings.butterfly_count.clamp(1, 10) as i8;
                        let next = (cur + delta).clamp(1, 10) as u8;
                        if s.settings.butterfly_count != next {
                            s.settings.butterfly_count = next;
                            s.mark_settings_dirty();
                        }
                    });
                }
                b
            };
            let val_pill = row().min_w(44.0).h(32.0).px(12.0).radius(16.0).center().fill(th::glass_fill()).border(1.0, th::glass_border()).child(figure(count.to_string()));
            let ctl = row().gap(6.0).items_center().child(step_btn("set-bug-dec", "−", count > 1, -1)).child(val_pill).child(step_btn("set-bug-inc", "+", count < 10, 1));
            appearance_rows.push(item(S::ButterflyCount.get(lang), None, ctl));
        } else {
            let frac = f32::from(count - 1) / 9.0;
            let ctl = row().gap(10.0).items_center().child(figure(count.to_string())).child(super::level_w("set-bug-count", frac, 110.0, |s, f| {
                let next = (1.0 + f.clamp(0.0, 1.0) * 9.0).round() as u8;
                let next = next.clamp(1, 10);
                if s.settings.butterfly_count != next {
                    s.settings.butterfly_count = next;
                    s.mark_settings_dirty();
                }
            }));
            appearance_rows.push(item(S::ButterflyCount.get(lang), None, ctl));
        }
    }
    appearance_rows.push(item(S::ReduceMotion.get(lang), None, motion));

    let offline = toggle(k, s.settings.offline_mode, S::OfflineMode.get(lang), |s| s.set_offline_mode(!s.settings.offline_mode));

    let mut groups = vec![account_card(s)];
    if crate::app::is_holiday_season() {
        groups.push(holiday_card(s, k));
    }
    groups.push(group("set-appearance", Some(S::SetAppearance.get(lang)), appearance_rows, None));

    if desktop {
        let rpc = toggle(k, s.settings.discord_rpc, S::DiscordRpc.get(lang), |s| s.set_discord_rpc(!s.settings.discord_rpc));
        let tray = s.settings.show_tray;
        let auto = s.settings.autostart;
        let mut sys_rows = vec![
            item(S::OfflineMode.get(lang), Some(S::OfflineModeNote.get(lang)), offline),
            item(S::DiscordRpc.get(lang), Some(S::DiscordRpcNote.get(lang)), rpc),
            item(S::Autostart.get(lang), None, toggle(k, auto, S::Autostart.get(lang), |s| s.set_autostart(!s.settings.autostart))),
        ];
        if auto && tray {
            sys_rows.push(item(
                S::AutostartHidden.get(lang),
                None,
                toggle(k, s.settings.autostart_hidden, S::AutostartHidden.get(lang), |s| {
                    s.settings.autostart_hidden = !s.settings.autostart_hidden;
                    s.mark_settings_dirty();
                }),
            ));
        }
        sys_rows.push(item(S::TrayIcon.get(lang), None, toggle(k, tray, S::TrayIcon.get(lang), |s| s.set_show_tray(!s.settings.show_tray))));
        if tray {
            sys_rows.push(item(S::CloseToTray.get(lang), None, toggle(k, s.settings.close_to_tray, S::CloseToTray.get(lang), |s| s.set_close_to_tray(!s.settings.close_to_tray))));
        }
        groups.push(group("set-system", Some(S::SetSystemAndSync.get(lang)), sys_rows, None));
    } else {
        groups.push(group("set-offline-m", None, vec![item(S::OfflineMode.get(lang), Some(S::OfflineModeNote.get(lang)), offline)], None));
    }

    groups
}

pub(super) fn history(s: &State) -> El {
    let lang = s.lang;
    let clear = |key: &str, empty: bool, f: fn(&mut State)| -> El {
        if empty {
            return figure(S::HistoryEmpty.get(lang).to_owned());
        }
        kit::btn_small(key.to_owned(), S::ClearShort.get(lang), None).on_press(move |s: &mut State| {
            f(s);
            let text = s.tr(S::HistoryCleared);
            s.toast(text);
        })
    };
    group(
        "set-history",
        Some(S::SetHistory.get(lang)),
        vec![
            item(S::SearchHistory.get(lang), None, clear("set-clear-searches", s.settings.search_history.is_empty(), State::clear_search_history)),
            item(S::ListeningHistory.get(lang), None, clear("set-clear-played", s.listening_history.is_empty(), State::clear_listening_history)),
        ],
        None,
    )
}

fn key_cap(text: &str) -> El {
    row().h(22.0).min_w(22.0).px(6.5).radius(5.5).center().fill(veil(0.065)).border(1.0, veil(0.09)).child(label(text.to_owned(), th::LABEL, th::text2()))
}

fn shortcut_row(s: &State, act: Act) -> El {
    let lang = s.lang;
    let waiting = s.rebind == Some(act);
    let name = act.name().get(lang);
    let mut caps = row().gap(6.0).items_center();
    if waiting {
        caps = caps.child(label(S::KeyPress.get(lang).to_owned(), th::SMALL, th::text()));
    } else {
        let all = keys::keycaps(&s.settings, act);
        if all.is_empty() {
            caps = caps.child(label(S::KeyNone.get(lang).to_owned(), th::SMALL, th::text3()));
        }
        for (i, chord) in all.iter().enumerate() {
            if i > 0 {
                caps = caps.child(label("/".to_owned(), th::SMALL, th::text3()));
            }
            caps = caps.child(row().gap(3.5).items_center().children(chord.iter().map(|c| key_cap(c))));
        }
    }
    let button = row()
        .key(format!("key-{}", act.id()))
        .role("button")
        .label(name)
        .h(30.0)
        .px(7.0)
        .radius(7.5)
        .items_center()
        .cursor(Cursor::Pointer)
        .fill(if waiting { veil(0.10) } else { Color::TRANSPARENT })
        .border(1.0, if waiting { th::text().alpha(0.4) } else { Color::TRANSPARENT })
        .hov(veil(0.055))
        .press(veil(0.095))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.blur();
            s.rebind = if s.rebind == Some(act) { None } else { Some(act) };
        })
        .child(caps);
    let key = item_key(name);
    row()
        .key(key.clone())
        .w_full()
        .h(40.0)
        .px(ROW_PAD)
        .gap(12.0)
        .items_center()
        .children(found_mark(&key))
        .child(label(name.to_owned(), th::BODY, th::text()).grow(1.0).min_w(0.0))
        .child(button)
}

pub(super) fn shortcuts(s: &State) -> Vec<El> {
    let lang = s.lang;
    let mut rows: Vec<El> = Act::ALL.into_iter().map(|act| shortcut_row(s, act)).collect();
    let back = item_key(S::ScBack.get(lang));
    rows.push(
        row()
            .key(back.clone())
            .w_full()
            .h(40.0)
            .px(ROW_PAD)
            .gap(12.0)
            .items_center()
            .children(found_mark(&back))
            .child(label(S::ScBack.get(lang).to_owned(), th::BODY, th::text()).grow(1.0).min_w(0.0))
            .child(key_cap("Esc")),
    );
    vec![group("set-keys", None, rows, Some(S::KeyHint.get(lang)))]
}
