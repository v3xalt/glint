use rune::{Align, Cursor, El, Icon, Tx, col, el, row};

use super::{app_mark, danger_btn, figure, found_mark, group, item, item_below, item_responsive, toggle};
use crate::app::State;
use crate::i18n::{Lang, S};
use crate::theme::{self as th, veil};
use crate::ui::{
    icons,
    kit::{self, Hover as _, label},
};

const TOTAL: rune::TextStyle = rune::TextStyle::new(26.0, 620.0).family(th::SANS).tracking(-0.5).lh(32.0).features("'tnum' 1");
const STORE_HUES: [u32; 3] = [0x5e5ce6, 0x30b158, 0xff9f0a];
const CACHE_LIMITS_MB: [u64; 5] = [0, 512, 1024, 2048, 4096];
const REPO: &str = "https://github.com/orphytype/glint";

fn limit_label(mb: u64, lang: Lang) -> String {
    if mb == 0 {
        return S::CacheLimitUnlimited.get(lang).to_owned();
    }
    let ru = lang == Lang::Ru;
    if mb >= 1024 && mb.is_multiple_of(1024) { format!("{}\u{a0}{}", mb / 1024, if ru { "ГБ" } else { "GB" }) } else { format!("{mb}\u{a0}{}", if ru { "МБ" } else { "MB" }) }
}

fn size(bytes: u64, lang: Lang) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let ru = lang == Lang::Ru;
    let b = bytes as f64;
    let (n, unit) = if b >= GB {
        (format!("{:.1}", b / GB), if ru { "ГБ" } else { "GB" })
    } else if b >= MB {
        (format!("{:.1}", b / MB), if ru { "МБ" } else { "MB" })
    } else if b >= KB {
        (format!("{:.0}", b / KB), if ru { "КБ" } else { "KB" })
    } else {
        (bytes.to_string(), if ru { "Б" } else { "B" })
    };
    let n = if ru { n.replace('.', ",") } else { n };
    format!("{n}\u{a0}{unit}")
}

fn delete_content(s: &mut State) {
    if let Some(d) = &s.cache {
        let _ = d.clear();
    }
    s.art.clear_raw();
    s.wipe_downloads();
    s.disk_usage.set((0, 0, 0, f64::NEG_INFINITY));
    s.disk_usage_busy.set(false);
}

pub(super) fn storage(s: &State, _k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let (images, audio, metadata) = {
        let (images, audio, metadata, at) = s.disk_usage.get();
        if s.now - at < 5.0 || s.disk_usage_busy.get() {
            (images, audio, metadata)
        } else if let Some(app) = s.app.clone() {
            s.disk_usage_busy.set(true);
            let cache = s.cache.clone();
            let downloads = s.download_store.clone();
            let spawned = std::thread::Builder::new().name("glint-disk-usage".into()).spawn(move || {
                let images = cache.as_ref().map_or(0, |d| d.total_bytes());
                let (audio, metadata) = downloads.as_ref().map_or((0, 0), |d| d.usage());
                app.update(move |s, _tx| {
                    s.disk_usage.set((images, audio, metadata, s.now));
                    s.disk_usage_busy.set(false);
                });
            });
            if spawned.is_err() {
                s.disk_usage_busy.set(false);
            }
            (images, audio, metadata)
        } else {
            let images = s.cache.as_ref().map_or(0, |d| d.total_bytes());
            let (audio, metadata) = s.download_store.as_ref().map_or((0, 0), |d| d.usage());
            s.disk_usage.set((images, audio, metadata, s.now));
            (images, audio, metadata)
        }
    };
    let total = images + audio + metadata;
    let kinds = [(S::CacheImages, images), (S::CacheAudio, audio), (S::CacheMetadata, metadata)];

    let mut bar = row().key("store-bar").w_full().h(10.0).radius(5.0).gap(2.0).fill(veil(0.06));
    if total > 0 {
        let nonzero: Vec<(usize, u64)> = kinds.iter().enumerate().filter(|(_, (_, b))| *b > 0).map(|(i, (_, b))| (i, *b)).collect();
        let last = nonzero.len().saturating_sub(1);
        for (pos, (i, bytes)) in nonzero.into_iter().enumerate() {
            let l = if pos == 0 { 5.0 } else { 0.0 };
            let r = if pos == last { 5.0 } else { 0.0 };
            bar = bar.child(el().key(format!("store-bar-{i}")).h_full().min_w(5.0).grow(bytes as f32 / total as f32).corners([l, r, r, l]).fill(th::rgb(STORE_HUES[i])));
        }
    }
    let legend = row().w_full().gap(16.0).flex_wrap().children(kinds.iter().enumerate().map(|(i, (name, bytes))| {
        row()
            .gap(6.0)
            .items_center()
            .child(el().w(7.0).h(7.0).radius(3.5).fill(th::rgb(STORE_HUES[i])))
            .child(label(name.get(lang).to_owned(), th::SMALL, th::text2()))
            .child(figure(size(*bytes, lang)))
    }));
    let delete = if total > 0 {
        danger_btn("content-delete", S::DeleteContent.get(lang)).on_press(|s: &mut State| {
            delete_content(s);
            let text = s.tr(S::ContentDeleted);
            s.toast(text);
        })
    } else {
        figure(S::HistoryEmpty.get(lang).to_owned())
    };
    let used = crate::ui::design::block_surface(col().key("store-used").w_full().padding(crate::ui::design::row_pad_x()).gap(14.0), crate::ui::design::card_r())
        .children(found_mark("store-used"))
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(col().gap(2.0).child(label(S::StorageUsed.get(lang).to_owned(), crate::ui::design::row_sub(), th::text3())).child(label(
                    size(total, lang),
                    TOTAL,
                    th::text(),
                )))
                .child(delete),
        )
        .child(bar)
        .child(legend);

    let used_block = if kit::is_mobile() {
        col().key("store-used-wrap").w_full().child(label(S::Storage.get(lang).to_owned(), crate::ui::design::section_cap(), th::text3()).pl(12.0).pb(8.0)).child(used)
    } else {
        used
    };
    let mut out = vec![used_block];
    if super::is_desktop_ui() {
        let cur_path = s.settings.custom_cache_dir.clone().unwrap_or_else(|| S::DefaultFolder.get(lang).to_owned());
        let choose = kit::btn_small("cache-dir-pick", S::ChooseFolder.get(lang), Some(&icons::FOLDER)).on_press(|s: &mut State, tx: &mut Tx| {
            let mut opts = rune::FileDialogOptions { title: S::CacheFolder.get(s.lang).into(), ..Default::default() };
            if let Some(dir) = s.store.cache_root() {
                opts.directory = Some(dir.to_path_buf());
            }
            tx.open_folder(opts, |s: &mut State, res, _| {
                if let Ok(Some(path)) = res {
                    s.set_custom_cache_dir(Some(path.to_string_lossy().into_owned()));
                }
            });
        });
        let mut ctls = row().gap(8.0).items_center().child(choose);
        if s.settings.custom_cache_dir.is_some() {
            ctls = ctls.child(kit::btn_small("cache-dir-reset", S::ResetFolder.get(lang), None).on_press(|s: &mut State| s.set_custom_cache_dir(None)));
        }
        out.push(group("set-cache-dir", None, vec![item_responsive(S::CacheFolder.get(lang), Some(&cur_path), ctls)], None));
    }
    let limit = s.settings.audio_cache_limit_mb;
    let mut limits = CACHE_LIMITS_MB.to_vec();
    if !limits.contains(&limit) {
        limits.push(limit);
    }
    let accent = s.pal().accent;
    let mut limit_list = col().key("cache-limit-list").w_full().gap(4.0);
    for mb in limits {
        let selected = mb == limit;
        let text_label = limit_label(mb, lang);
        let row_bg = if selected { veil(0.08) } else { veil(0.0) };
        let text_col = if selected { th::text() } else { th::text2() };
        let option = row()
            .key(format!("cache-limit-{mb}"))
            .role("radio")
            .label(&text_label)
            .checked(selected)
            .w_full()
            .min_h(if crate::ui::design::is_touch() { 40.0 } else { 32.0 })
            .px(10.0)
            .radius(8.0)
            .items_center()
            .justify_between()
            .fill(row_bg)
            .hov(veil(0.06))
            .press(veil(0.09))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| {
                if mb != s.settings.audio_cache_limit_mb {
                    s.settings.audio_cache_limit_mb = mb;
                    s.mark_settings_dirty();
                }
            })
            .child(label(text_label, if selected { th::BODY_M } else { th::BODY }, text_col))
            .children(selected.then(|| rune::icon(&icons::CHECK, 14.0).color(accent)));
        limit_list = limit_list.child(option);
    }
    out.push(group("set-cache", (!kit::is_mobile()).then(|| S::Storage.get(lang)), vec![item_below(S::CacheLimit.get(lang), Some(S::CacheLimitNote.get(lang)), limit_list)], None));
    out.push(super::general::history(s));
    out
}

fn updates(s: &State, k: &rune_kit::Kit) -> El {
    use crate::update::Ui;
    let lang = s.lang;
    let mobile = kit::is_mobile();
    let check = || kit::btn_small("update-check", S::CheckNow.get(lang), None).on_press(|s: &mut State| s.check_updates(true));
    let page = |url: String| {
        kit::btn_small("update-page", S::UpdateReleasePage.get(lang), Some(&icons::EXTERNAL)).on_press(move |_s: &mut State, tx: &mut Tx| {
            let _ = tx.open_url(&url);
        })
    };
    let installable = s.update_method.can_install();
    let (status, note, control): (String, Option<&str>, El) = match &s.update {
        Ui::Idle => (S::UpdateIdleNote.get(lang).to_owned(), None, check()),
        Ui::Checking => (S::UpdateChecking.get(lang).to_owned(), None, kit::btn_small_disabled("update-check", S::CheckNow.get(lang), None)),
        Ui::Latest => (S::UpToDate.get(lang).to_owned(), None, check()),
        Ui::Failed(why) => (why.get(lang).to_owned(), None, check()),
        Ui::Available(r) => {
            let mut buttons = row().gap(8.0).items_center().flex_wrap();
            if cfg!(target_os = "android") && installable {
                buttons = buttons
                    .child(page(r.page_url.clone()))
                    .child(kit::btn_small("update-install", S::UpdateDownload.get(lang), Some(&icons::DOWNLOAD)).on_press(|s: &mut State| s.install_update()));
            } else {
                buttons = buttons.child(page(r.page_url.clone()));
            }
            let note = (!cfg!(target_os = "android") || !installable).then(|| S::UpdateManual.get(lang));
            (format!("{} {}", S::UpdateAvailable.get(lang), r.version), note, buttons)
        }
        Ui::Ready(r) => {
            let mut buttons = row().gap(8.0).items_center().child(page(r.page_url.clone()));
            if cfg!(target_os = "android") && installable {
                buttons = buttons.child(kit::btn_small("update-install", S::UpdateInstallApk.get(lang), Some(&icons::UPDATE_RING)).on_press(|s: &mut State| s.install_update()));
                (format!("{} {}", S::UpdateDownloaded.get(lang), r.version), None, buttons)
            } else {
                buttons = buttons.child(kit::btn_small("update-install", S::UpdateRestart.get(lang), Some(&icons::UPDATE_RING)).on_press(|s: &mut State| s.install_update()));
                (format!("{} {}", S::UpdateReady.get(lang), r.version), Some(S::UpdateReadySub.get(lang)), buttons)
            }
        }
        Ui::Downloading { release, done, total, verifying } => {
            let text = if *verifying {
                format!("{} {} · {}", S::UpdateDownloading.get(lang), release.version, S::UpdateVerifying.get(lang))
            } else {
                let pct = if *total > 0 { (done * 100 / total).min(100) } else { 0 };
                format!("{} {} · {pct}%", S::UpdateDownloading.get(lang), release.version)
            };
            (text, None, kit::btn_small_disabled("update-wait", S::UpdateRestart.get(lang), None))
        }
        Ui::Installing => (S::UpdateInstalling.get(lang).to_owned(), None, el()),
    };
    let mut says = col().min_w(0.0).gap(2.5).child(label(status, crate::ui::design::row_title(), th::text()).wrap().align(Align::Start));
    if !mobile {
        says = says.grow(1.0);
    }
    if let Some(n) = note {
        says = says.child(label(n.to_owned(), crate::ui::design::row_sub(), th::text2()).wrap().align(Align::Start));
    }
    let pad_y = if crate::ui::design::is_touch() { 13.0 } else { 10.0 };
    let now = if mobile {
        col()
            .key("set-version")
            .w_full()
            .px(crate::ui::design::row_pad_x())
            .py(pad_y)
            .gap(10.0)
            .children(found_mark("set-version"))
            .child(says)
            .child(row().w_full().min_w(0.0).child(control))
    } else {
        row()
            .key("set-version")
            .w_full()
            .min_h(crate::ui::design::row_min_h())
            .px(crate::ui::design::row_pad_x())
            .py(pad_y)
            .gap(14.0)
            .items_center()
            .children(found_mark("set-version"))
            .child(says)
            .child(control)
    };
    let auto = toggle(k, s.settings.auto_update, S::AutoUpdate.get(lang), |s| {
        s.set_auto_update(!s.settings.auto_update);
    });
    group("set-update", Some(S::Updates.get(lang)), vec![now, item(S::AutoUpdate.get(lang), None, auto)], None)
}

fn link_row(key: &str, ic: &'static Icon, name: &str, url: &'static str) -> El {
    row()
        .key(key.to_owned())
        .role("link")
        .label(name)
        .w_full()
        .min_h(crate::ui::design::row_min_h())
        .px(crate::ui::design::row_pad_x())
        .gap(12.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hov(veil(0.04))
        .press(veil(0.07))
        .hov_group()
        .on_press(move |_s: &mut State, tx: &mut Tx| {
            let _ = tx.open_url(url);
        })
        .children(found_mark(key))
        .child(rune::icon(ic, if crate::ui::design::is_touch() { 17.0 } else { 15.0 }).color(th::text2()))
        .child(label(name.to_owned(), crate::ui::design::row_title(), th::text()).grow(1.0).min_w(0.0))
        .child(rune::icon(&icons::EXTERNAL, 14.0).color(th::text3()).gcol(th::text2()))
}

pub(super) fn about(s: &State, k: &rune_kit::Kit) -> Vec<El> {
    let lang = s.lang;
    let version = row().h(20.0).px(8.0).radius(10.0).center().fill(veil(0.07)).child(label(format!("v{}", env!("CARGO_PKG_VERSION")), th::MONO, th::text2()));
    let hero = crate::ui::design::block_surface(row().key("set-about").w_full().px(crate::ui::design::row_pad_x()).py(16.0).gap(14.0).items_center(), crate::ui::design::card_r())
        .child(app_mark(48.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(row().gap(8.0).items_center().child(label("Glint".to_owned(), crate::ui::design::row_title(), th::text())).child(version))
                .child(label(S::AboutText.get(lang).to_owned(), crate::ui::design::row_sub(), th::text2()).truncate()),
        );
    let fps_toggle = toggle(k, s.settings.show_fps, S::ShowFps.get(lang), |s| {
        s.settings.show_fps = !s.settings.show_fps;
        if s.settings.show_fps {
            s.fps_samples.clear();
            s.fps_avg = 0.0;
            s.fps_low1 = 0.0;
        }
        s.mark_settings_dirty();
    });
    let log_toggle = toggle(k, s.settings.logging, S::DiagLogs.get(lang), |s| {
        s.settings.logging = !s.settings.logging;
        crate::diag_log::set_enabled(s.settings.logging);
        if s.settings.logging {
            crate::diag_log::write_system(&s.settings, s.update_method, s.win_size.get());
        }
        s.mark_settings_dirty();
    });
    let log_bytes = crate::diag_log::total_bytes();
    let mut diag_rows = vec![item(S::ShowFps.get(lang), None, fps_toggle), item(S::DiagLogs.get(lang), None, log_toggle)];
    if s.settings.logging || log_bytes > 0 {
        let sz_txt = size(log_bytes, lang);
        let view_lbl = if s.log_viewer_open { S::HideLogs.get(lang) } else { S::ViewLogs.get(lang) };
        let view_btn = kit::btn_small("logs-view", view_lbl, Some(&icons::EYE)).on_press(|s: &mut State| {
            s.log_viewer_open = !s.log_viewer_open;
            if s.log_viewer_open {
                s.refresh_log_preview();
            }
        });
        let copy_btn = (log_bytes > 0).then(|| {
            kit::btn_small("logs-copy", S::CopyLogs.get(lang), Some(&icons::COPY)).on_press(|s: &mut State, tx: &mut Tx| {
                let text = crate::diag_log::read_full_export();
                if !text.is_empty() {
                    tx.copy(text);
                    let msg = s.tr(S::LogsCopied);
                    s.toast(msg);
                }
            })
        });
        let export_btn = (log_bytes > 0 && !cfg!(target_os = "android")).then(|| {
            kit::btn_small("logs-export", S::ExportLogs.get(lang), Some(&icons::DOWNLOAD)).on_press(|s: &mut State, tx: &mut Tx| {
                s.export_logs(tx);
            })
        });
        let open_btn = (!cfg!(target_os = "android"))
            .then(|| kit::btn_small("logs-open", S::OpenLogs.get(lang), Some(&icons::FOLDER)).on_press(|s: &mut State, tx: &mut Tx| s.open_logs_folder(tx)));
        let clear_btn = (log_bytes > 0).then(|| {
            kit::btn_small("logs-clear", S::ClearShort.get(lang), Some(&icons::TRASH)).on_press(|s: &mut State| {
                crate::diag_log::clear();
                s.log_preview.clear();
                let text = s.tr(S::LogsCleared);
                s.toast(text);
            })
        });
        let log_actions = row().w_full().gap(8.0).items_center().flex_wrap().child(view_btn).children(copy_btn).children(export_btn).children(open_btn).children(clear_btn);
        diag_rows.push(item_below(S::DiagLogFiles.get(lang), Some(&sz_txt), log_actions));
        if s.log_viewer_open {
            let preview_text = if s.log_preview.is_empty() { S::LogsEmpty.get(lang).to_owned() } else { s.log_preview.clone() };
            let refresh_btn = kit::btn_small("logs-refresh", S::RefreshLogs.get(lang), None).on_press(|s: &mut State| s.refresh_log_preview());
            let viewer = col()
                .key("logs-viewer")
                .w_full()
                .px(crate::ui::design::row_pad_x())
                .pb(12.0)
                .gap(8.0)
                .child(
                    col()
                        .key("logs-viewer-scroll")
                        .w_full()
                        .max_h(220.0)
                        .padding(10.0)
                        .radius(10.0)
                        .fill(veil(0.05))
                        .border(1.0, veil(0.07))
                        .scroll(rune::ScrollSpec { stick_bottom: true })
                        .child(
                            label(preview_text, rune::TextStyle::new(11.0, 450.0).family(th::SANS).tracking(0.2).lh(15.0).features("'tnum' 1"), th::text2())
                                .wrap()
                                .align(Align::Start),
                        ),
                )
                .child(row().w_full().justify_end().child(refresh_btn));
            diag_rows.push(viewer);
        }
    }
    let diagnostics = group("set-diag", Some(S::Diagnostics.get(lang)), diag_rows, None);
    let links = group(
        "set-links",
        Some(S::Links.get(lang)),
        vec![
            link_row("set-source", &icons::CODE, S::SourceCode.get(lang), REPO),
            link_row("set-issues", &icons::BUG, S::ReportIssue.get(lang), "https://github.com/orphytype/glint/issues"),
            link_row("set-license", &icons::LICENSE, S::License.get(lang), "https://github.com/orphytype/glint/blob/main/LICENSE"),
        ],
        None,
    );
    vec![hero, updates(s, k), diagnostics, links]
}
