use eframe::egui::*;
use tt_engine::{
    format_logs_text, AddRssFeedRequest, AddRssRuleRequest, AddTorrentRequest,
    BulkTorrentRequest, CategoryConfig, SearchProvider, SearchProviderKind, SearchQueryRequest,
    TorrentState, UpdateTorrentOptions,
};

use crate::app::{
    AddModal, CreateModal, DeleteModal, DetailTab, Filter, MoveModal, Popup, Screen, TrackerModal,
    TurboApp,
};
use crate::backend::Cmd;
use crate::theme::*;

#[cfg(windows)]
fn pick_file(title: &str, ext_name: &str, exts: &[&str]) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter(ext_name, exts)
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(not(windows))]
fn pick_file(_title: &str, _ext_name: &str, _exts: &[&str]) -> Option<String> {
    None
}

#[cfg(windows)]
fn save_file(title: &str, default_name: &str, ext_name: &str, exts: &[&str]) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(default_name)
        .add_filter(ext_name, exts)
        .save_file()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(not(windows))]
fn save_file(_title: &str, _name: &str, _ext_name: &str, _exts: &[&str]) -> Option<String> {
    None
}

#[cfg(windows)]
fn pick_folder(title: &str) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .pick_folder()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(not(windows))]
fn pick_folder(_title: &str) -> Option<String> {
    None
}

pub fn render_main(app: &mut TurboApp, ui: &mut Ui, r: Rect) {
    let inner = r.shrink2(vec2(18.0, 6.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("tt-main-area")
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(inner);

    render_toolbar(app, &mut child);
    child.add_space(6.0);

    let screen = app.screen.clone();
    match screen {
        Screen::Transfers => render_transfers(app, &mut child),
        Screen::Details(id) => render_details(app, &mut child, &id),
        Screen::Search => render_search(app, &mut child),
        Screen::Rss => render_rss(app, &mut child),
        Screen::Diagnostics => render_diagnostics(app, &mut child),
        Screen::Settings => render_settings(app, &mut child),
    }
}

fn render_toolbar(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    let w = ui.available_width();
    let row = ui.allocate_space(vec2(w, 42.0)).1;

    // Przycisk Pełna prędkość / Oszczędzanie łącza
    let eco_w = 156.0;
    let eco_r = rc(row.left(), row.top(), eco_w, 40.0);
    let eco_resp = hit(ui, eco_r, "tt-eco-toggle");
    let eco_bg = if app.eco_mode {
        Color32::from_rgba_unmultiplied(255, 215, 64, 34)
    } else if eco_resp.hovered() {
        HOVER
    } else {
        TILE
    };
    let eco_border = if app.eco_mode {
        AMBER
    } else if eco_resp.hovered() {
        PRIMARY
    } else {
        LINE
    };
    card(ui.painter(), eco_r, 12, eco_bg, eco_border);
    glyph(
        ui.painter(),
        eco_r.left_center() + vec2(19.0, 0.0),
        if app.eco_mode { "eco" } else { "bolt" },
        if app.eco_mode { AMBER } else { ACCENT_GLOW },
    );
    tx(
        ui.painter(),
        eco_r.left() + 34.0,
        eco_r.center().y,
        if app.eco_mode {
            l.tr("Oszczędzanie", "Eco mode")
        } else {
            l.tr("Pełna prędkość", "Full speed")
        },
        12.5,
        true,
        FG,
    );
    if eco_resp.clicked() {
        app.toggle_eco_mode();
    }

    // Ikony nawigacji po prawej stronie paska
    let btn_sz = 40.0;
    let gap = 7.0;
    let btns_total = btn_sz * 6.0 + gap * 5.0;
    let bx = row.right() - btns_total;

    let search_w = (bx - (eco_r.right() + 10.0) - 10.0).max(120.0);
    let search_r = rc(eco_r.right() + 10.0, row.top(), search_w, 40.0);
    text_input(
        ui,
        search_r,
        "tt-filter-search",
        &mut app.search_text,
        l.tr("Szukaj torrenta lub hasha…", "Search torrent or hash…"),
    );

    if toolbar_icon_btn(
        ui,
        rc(bx, row.top(), btn_sz, btn_sz),
        "tb-add",
        "add",
        l.tr("Dodaj torrent", "Add torrent"),
        true,
        false,
    ) {
        app.open_add_modal(String::new());
    }
    if toolbar_icon_btn(
        ui,
        rc(bx + (btn_sz + gap), row.top(), btn_sz, btn_sz),
        "tb-create",
        "create",
        l.tr("Utwórz plik .torrent", "Create .torrent file"),
        false,
        false,
    ) {
        app.open_create_modal();
    }
    if toolbar_icon_btn(
        ui,
        rc(bx + (btn_sz + gap) * 2.0, row.top(), btn_sz, btn_sz),
        "tb-search",
        "search",
        l.tr("Wyszukiwarka torrentów", "Torrent search"),
        false,
        app.screen == Screen::Search,
    ) {
        let next = if app.screen == Screen::Search {
            Screen::Transfers
        } else {
            Screen::Search
        };
        app.open_screen(next);
    }
    if toolbar_icon_btn(
        ui,
        rc(bx + (btn_sz + gap) * 3.0, row.top(), btn_sz, btn_sz),
        "tb-rss",
        "rss",
        l.tr("Kanały RSS i reguły", "RSS feeds & rules"),
        false,
        app.screen == Screen::Rss,
    ) {
        let next = if app.screen == Screen::Rss {
            Screen::Transfers
        } else {
            Screen::Rss
        };
        app.open_screen(next);
    }
    if toolbar_icon_btn(
        ui,
        rc(bx + (btn_sz + gap) * 4.0, row.top(), btn_sz, btn_sz),
        "tb-logs",
        "logs",
        l.tr("Diagnostyka i logi", "Diagnostics & logs"),
        false,
        app.screen == Screen::Diagnostics,
    ) {
        let next = if app.screen == Screen::Diagnostics {
            Screen::Transfers
        } else {
            Screen::Diagnostics
        };
        app.open_screen(next);
    }
    if toolbar_icon_btn(
        ui,
        rc(bx + (btn_sz + gap) * 5.0, row.top(), btn_sz, btn_sz),
        "tb-cfg",
        "settings",
        l.tr("Ustawienia", "Settings"),
        false,
        app.screen == Screen::Settings,
    ) {
        let next = if app.screen == Screen::Settings {
            Screen::Transfers
        } else {
            Screen::Settings
        };
        app.open_screen(next);
    }
}

fn render_transfers(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;

    // Pasek filtrów i szybkich akcji
    ui.horizontal_wrapped(|ui| {
        for (f, label) in [
            (Filter::All, l.tr("Wszystkie", "All")),
            (Filter::Downloading, l.tr("Pobierane", "Downloading")),
            (Filter::Completed, l.tr("Ukończone", "Completed")),
            (Filter::Paused, l.tr("Wstrzymane", "Paused")),
            (Filter::Queued, l.tr("W kolejce", "Queued")),
        ] {
            let sel = app.filter == f;
            let text = format!("{label}  {}", app.count_for(f));
            let resp = ui
                .add(
                    Button::new(
                        RichText::new(text)
                            .font(font(12.0, sel))
                            .color(if sel { FG } else { MUTE }),
                    )
                    .fill(if sel { ACTIVE } else { TILE })
                    .stroke(Stroke::new(1.0_f32, if sel { PRIMARY } else { LINE }))
                    .corner_radius(10)
                    .min_size(vec2(0.0, 29.0)),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                app.filter = f;
            }
        }

        if !app.categories.is_empty() {
            ui.add_space(6.0);
            for cat in app.categories.clone() {
                let sel = app.category_filter.as_deref() == Some(cat.name.as_str());
                let resp = ui
                    .add(
                        Button::new(
                            RichText::new(&cat.name)
                                .font(font(11.5, sel))
                                .color(if sel { FG } else { ACCENT_GLOW }),
                        )
                        .fill(if sel { ACTIVE } else { INPUT })
                        .stroke(Stroke::new(1.0_f32, if sel { ACCENT_GLOW } else { LINE }))
                        .corner_radius(10)
                        .min_size(vec2(0.0, 27.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    app.category_filter = if sel { None } else { Some(cat.name) };
                }
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let pause_r = ui.allocate_space(vec2(30.0, 28.0)).1;
            if toolbar_icon_btn(
                ui,
                pause_r,
                "tt-pause-all",
                "pause",
                l.tr("Wstrzymaj wszystkie", "Pause all"),
                false,
                false,
            ) {
                app.send(Cmd::PauseAll);
            }
            let resume_r = ui.allocate_space(vec2(30.0, 28.0)).1;
            if toolbar_icon_btn(
                ui,
                resume_r,
                "tt-resume-all",
                "play",
                l.tr("Wznów wszystkie", "Resume all"),
                false,
                false,
            ) {
                app.send(Cmd::ResumeAll);
            }
            let chart_r = ui.allocate_space(vec2(30.0, 28.0)).1;
            if toolbar_icon_btn(
                ui,
                chart_r,
                "tt-chart-toggle",
                "logs",
                l.tr("Wykres prędkości", "Speed chart"),
                false,
                app.show_chart,
            ) {
                app.show_chart = !app.show_chart;
            }
        });
    });

    ui.add_space(6.0);

    // Pasek operacji zbiorczych dla zaznaczonych torrentów
    if !app.selected_ids.is_empty() {
        let count = app.selected_ids.len();
        let ids: Vec<String> = app.selected_ids.iter().cloned().collect();
        Frame::new()
            .fill(ACTIVE)
            .stroke(Stroke::new(1.0_f32, PRIMARY))
            .corner_radius(12)
            .inner_margin(vec2(12.0, 7.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {count}",
                            l.tr("Zaznaczono", "Selected")
                        ))
                        .font(font(12.5, true))
                        .color(FG),
                    );
                    ui.add_space(8.0);
                    let r1 = ui.allocate_space(vec2(92.0, 26.0)).1;
                    if button(ui, r1, "bk-resume", l.tr("Wznów", "Resume"), "play", false).clicked()
                    {
                        app.send(Cmd::BulkAction(BulkTorrentRequest {
                            ids: ids.clone(),
                            action: "resume".into(),
                            ..Default::default()
                        }));
                    }
                    let r2 = ui.allocate_space(vec2(108.0, 26.0)).1;
                    if button(ui, r2, "bk-pause", l.tr("Wstrzymaj", "Pause"), "pause", false)
                        .clicked()
                    {
                        app.send(Cmd::BulkAction(BulkTorrentRequest {
                            ids: ids.clone(),
                            action: "pause".into(),
                            ..Default::default()
                        }));
                    }
                    let r3 = ui.allocate_space(vec2(86.0, 26.0)).1;
                    if button(ui, r3, "bk-del", l.tr("Usuń", "Delete"), "trash", false).clicked() {
                        app.popup = Some(Popup::Delete(DeleteModal {
                            title: format!("{} ({count})", l.tr("Zaznaczone torrenty", "Selected torrents")),
                            ids: ids.clone(),
                            delete_files: false,
                        }));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let rc_btn = ui.allocate_space(vec2(84.0, 26.0)).1;
                        if button(ui, rc_btn, "bk-clr", l.tr("Wyczyść", "Clear"), "close", false)
                            .clicked()
                        {
                            app.selected_ids.clear();
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    // Wykres prędkości na żywo (jak fl_chart w wersji Flutter)
    if app.show_chart {
        let cw = ui.available_width();
        let ch = 76.0;
        let cr = ui.allocate_space(vec2(cw, ch)).1;
        draw_speed_chart(
            ui.painter(),
            cr,
            &app.speed_history,
            app.global_dl_bps,
            app.global_ul_bps,
            l,
        );
        ui.add_space(8.0);
    }

    // Lista kart torrentów
    let items: Vec<_> = app.filtered_torrents().into_iter().cloned().collect();
    if items.is_empty() {
        let avail = ui.available_rect_before_wrap();
        let empty_r = Rect::from_center_size(avail.center(), vec2(460.0, 175.0));
        card(ui.painter(), empty_r, 18, PANEL, LINE);
        glyph(ui.painter(), empty_r.center() - vec2(0.0, 44.0), "download", ACCENT_GLOW);
        center_tx(
            ui.painter(),
            empty_r.center() - vec2(0.0, 8.0),
            l.tr("Brak dodanych torrentów", "No torrents added"),
            18.0,
            true,
            FG,
        );
        center_tx(
            ui.painter(),
            empty_r.center() + vec2(0.0, 20.0),
            l.tr(
                "Kliknij + albo przeciągnij plik .torrent na okno aplikacji.",
                "Click + or drop a .torrent file onto the window.",
            ),
            12.5,
            false,
            MUTE,
        );
        let add_r = Rect::from_center_size(empty_r.center() + vec2(0.0, 56.0), vec2(168.0, 34.0));
        if button(
            ui,
            add_r,
            "tt-empty-add",
            l.tr("Dodaj torrent", "Add torrent"),
            "add",
            true,
        )
        .clicked()
        {
            app.open_add_modal(String::new());
        }
        return;
    }

    ScrollArea::vertical()
        .id_salt("tt-list-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for t in items {
                let is_sel = app.selected_ids.contains(&t.id);
                let cw = ui.available_width() - 4.0;
                let card_r = ui.allocate_space(vec2(cw, 92.0)).1;
                let bg = if is_sel { ACTIVE } else { PANEL };
                let border = if is_sel { ACCENT_GLOW } else { LINE };
                card(ui.painter(), card_r, 14, bg, border);

                let st_col = state_color(t.state);
                let cb_r = rc(card_r.left() + 14.0, card_r.top() + 16.0, 18.0, 18.0);
                let cb_resp = hit(ui, cb_r, ("cb", &t.id));
                card(
                    ui.painter(),
                    cb_r,
                    5,
                    if is_sel { PRIMARY } else { INPUT },
                    if is_sel { ACCENT_GLOW } else { LINE },
                );
                if is_sel {
                    glyph(ui.painter(), cb_r.center(), "check", FG);
                }
                if cb_resp.clicked() {
                    if is_sel {
                        app.selected_ids.remove(&t.id);
                    } else {
                        app.selected_ids.insert(t.id.clone());
                    }
                }

                // Tytuł + status
                let title_x = card_r.left() + 44.0;
                let btns_w = 186.0;
                let title_max_w = (card_r.width() - 44.0 - btns_w - 20.0).max(80.0);
                let title_r = rc(title_x, card_r.top() + 11.0, title_max_w, 24.0);
                let title_resp = hit(ui, title_r, ("open", &t.id));
                tx(
                    ui.painter(),
                    title_x,
                    card_r.top() + 23.0,
                    &cut(ui.painter(), &t.name, title_max_w, 14.0, true),
                    14.0,
                    true,
                    if title_resp.hovered() { ACCENT_GLOW } else { FG },
                );
                if title_resp.clicked() {
                    app.open_screen(Screen::Details(t.id.clone()));
                }

                // Pasek postępu
                let bar_y = card_r.top() + 44.0;
                let bar_w = card_r.width() - 58.0;
                let bar_r = rc(title_x, bar_y, bar_w, 8.0);
                ui.painter().rect_filled(bar_r, 4, INPUT);
                let frac = t.progress.clamp(0.0, 1.0) as f32;
                if frac > 0.0 {
                    let fill_r = rc(bar_r.left(), bar_r.top(), (bar_r.width() * frac).max(6.0), bar_r.height());
                    ui.painter().rect_filled(fill_r, 4, st_col);
                }

                // Linia statystyk
                let meta_y = card_r.top() + 69.0;
                ui.painter().circle_filled(pos2(title_x + 4.0, meta_y), 3.5, st_col);
                let pct = t.progress * 100.0;
                let meta = format!(
                    "{}  •  {pct:.1}%  •  {} / {}  •  ↓ {}  ↑ {}  •  ETA: {}  •  P: {}  S: {}  •  Ratio: {:.2}",
                    state_label(t.state, l),
                    format_bytes(t.downloaded_bytes),
                    format_bytes(t.total_bytes),
                    format_speed(t.download_bps),
                    format_speed(t.upload_bps),
                    format_eta(t.eta_seconds, l),
                    t.peers_connected,
                    t.seeds_connected,
                    t.ratio,
                );
                tx(
                    ui.painter(),
                    title_x + 14.0,
                    meta_y,
                    &cut(ui.painter(), &meta, card_r.width() - 78.0, 11.5, false),
                    11.5,
                    false,
                    MUTE,
                );

                // Przyciski akcji na karcie
                let ay = card_r.top() + 10.0;
                let mut ax = card_r.right() - 14.0 - 28.0;
                if toolbar_icon_btn(
                    ui,
                    rc(ax, ay, 28.0, 28.0),
                    &format!("del-{}", t.id),
                    "trash",
                    l.tr("Usuń", "Delete"),
                    false,
                    false,
                ) {
                    app.popup = Some(Popup::Delete(DeleteModal {
                        ids: vec![t.id.clone()],
                        title: t.name.clone(),
                        delete_files: false,
                    }));
                }
                ax -= 34.0;
                if toolbar_icon_btn(
                    ui,
                    rc(ax, ay, 28.0, 28.0),
                    &format!("det-{}", t.id),
                    "info",
                    l.tr("Szczegóły", "Details"),
                    false,
                    false,
                ) {
                    app.open_screen(Screen::Details(t.id.clone()));
                }
                ax -= 34.0;
                if toolbar_icon_btn(
                    ui,
                    rc(ax, ay, 28.0, 28.0),
                    &format!("dir-{}", t.id),
                    "folder",
                    l.tr("Otwórz folder", "Open folder"),
                    false,
                    false,
                ) {
                    crate::win_chrome::open_folder(&t.download_dir);
                }
                ax -= 34.0;
                if toolbar_icon_btn(
                    ui,
                    rc(ax, ay, 28.0, 28.0),
                    &format!("chk-{}", t.id),
                    "recheck",
                    l.tr("Sprawdź pliki", "Force recheck"),
                    false,
                    false,
                ) {
                    app.send(Cmd::Recheck(t.id.clone()));
                }
                ax -= 34.0;
                let is_paused = t.state == TorrentState::Paused;
                if toolbar_icon_btn(
                    ui,
                    rc(ax, ay, 28.0, 28.0),
                    &format!("pp-{}", t.id),
                    if is_paused { "play" } else { "pause" },
                    if is_paused {
                        l.tr("Wznów", "Resume")
                    } else {
                        l.tr("Wstrzymaj", "Pause")
                    },
                    false,
                    false,
                ) {
                    if is_paused {
                        app.send(Cmd::Resume(t.id.clone()));
                    } else {
                        app.send(Cmd::Pause(t.id.clone()));
                    }
                }

                ui.add_space(7.0);
            }
        });
}

fn draw_speed_chart(
    p: &Painter,
    r: Rect,
    hist: &std::collections::VecDeque<(u64, u64)>,
    dl_now: u64,
    ul_now: u64,
    lang: Lang,
) {
    card(p, r, 14, PANEL, LINE);
    let label = format!(
        "{}:   ↓ {}   ↑ {}",
        lang.tr("Prędkość na żywo", "Live speed"),
        format_speed(dl_now),
        format_speed(ul_now)
    );
    tx(p, r.left() + 14.0, r.top() + 15.0, &label, 11.5, true, MUTE);

    let plot = rc(r.left() + 12.0, r.top() + 26.0, r.width() - 24.0, r.height() - 34.0);
    let peak = hist
        .iter()
        .map(|&(d, u)| d.max(u))
        .max()
        .unwrap_or(1)
        .max(1024 * 64) as f32;

    for i in 1..3 {
        let gy = plot.top() + plot.height() * (i as f32 / 3.0);
        p.line_segment([pos2(plot.left(), gy), pos2(plot.right(), gy)], Stroke::new(1.0_f32, col(0x132240)));
    }

    if hist.len() >= 2 {
        let step = plot.width() / (hist.len() - 1).max(1) as f32;
        let dl_pts: Vec<Pos2> = hist
            .iter()
            .enumerate()
            .map(|(i, &(d, _))| {
                let y = plot.bottom() - (d as f32 / peak).clamp(0.0, 1.0) * plot.height();
                pos2(plot.left() + i as f32 * step, y)
            })
            .collect();
        let ul_pts: Vec<Pos2> = hist
            .iter()
            .enumerate()
            .map(|(i, &(_, u))| {
                let y = plot.bottom() - (u as f32 / peak).clamp(0.0, 1.0) * plot.height();
                pos2(plot.left() + i as f32 * step, y)
            })
            .collect();
        p.add(Shape::line(dl_pts, Stroke::new(2.0_f32, ACCENT_GLOW)));
        p.add(Shape::line(ul_pts, Stroke::new(1.6_f32, GREEN)));
    }
    right_tx(
        p,
        r.right() - 14.0,
        r.top() + 15.0,
        &format!("max {}", format_speed(peak as u64)),
        10.5,
        false,
        MUTE,
    );
}

fn render_details(app: &mut TurboApp, ui: &mut Ui, id: &str) {
    let l = app.lang;
    ui.horizontal(|ui| {
        let br = ui.allocate_space(vec2(96.0, 32.0)).1;
        if button(ui, br, "det-back", l.tr("Wróć", "Back"), "back", false).clicked() {
            app.open_screen(Screen::Transfers);
            return;
        }
        if let Some(ref d) = app.details {
            ui.add_space(8.0);
            ui.label(RichText::new(&d.summary.name).font(font(15.5, true)).color(FG));
        }
    });
    ui.add_space(8.0);

    let Some(det) = app.details.clone().filter(|d| d.summary.id == id) else {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(20)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(l.tr("Ładowanie szczegółów torrenta…", "Loading torrent details…"))
                        .color(MUTE),
                );
            });
        return;
    };

    ui.horizontal(|ui| {
        for (tab, label) in [
            (DetailTab::Overview, l.tr("Podsumowanie", "Overview")),
            (DetailTab::Files, l.tr("Pliki", "Files")),
            (DetailTab::Limits, l.tr("Kolejka i limity", "Queue & Limits")),
            (DetailTab::TrackersPeers, l.tr("Trackery i peerzy", "Trackers & Peers")),
        ] {
            let sel = app.detail_tab == tab;
            if ui
                .add(
                    Button::new(
                        RichText::new(label)
                            .font(font(12.5, sel))
                            .color(if sel { FG } else { MUTE }),
                    )
                    .fill(if sel { ACTIVE } else { TILE })
                    .stroke(Stroke::new(1.0_f32, if sel { PRIMARY } else { LINE }))
                    .corner_radius(10)
                    .min_size(vec2(0.0, 32.0)),
                )
                .clicked()
            {
                app.detail_tab = tab;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r_mv = ui.allocate_space(vec2(126.0, 30.0)).1;
            if button(ui, r_mv, "det-move", l.tr("Przenieś dane", "Move data"), "folder", false)
                .clicked()
            {
                app.popup = Some(Popup::Move(MoveModal {
                    id: det.summary.id.clone(),
                    new_dir: det.summary.download_dir.clone(),
                }));
            }
            let r_rc = ui.allocate_space(vec2(114.0, 30.0)).1;
            if button(ui, r_rc, "det-chk", l.tr("Sprawdź", "Recheck"), "recheck", false).clicked()
            {
                app.send(Cmd::Recheck(det.summary.id.clone()));
            }
        });
    });

    ui.add_space(8.0);
    ScrollArea::vertical()
        .id_salt("tt-det-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match app.detail_tab {
            DetailTab::Overview => {
                let hist: std::collections::VecDeque<(u64, u64)> = det
                    .speed_history
                    .iter()
                    .map(|p| (p.download_bps, p.upload_bps))
                    .collect();
                let cr = ui.allocate_space(vec2(ui.available_width() - 4.0, 110.0)).1;
                draw_speed_chart(
                    ui.painter(),
                    cr,
                    &hist,
                    det.summary.download_bps,
                    det.summary.upload_bps,
                    l,
                );
                ui.add_space(10.0);

                // Mapa kawałków (piece_states)
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} ({} / {} • {} {})",
                                l.tr("Mapa kawałków", "Piece map"),
                                det.pieces_completed,
                                det.piece_count,
                                format_bytes(det.piece_length as u64),
                                l.tr("/ kawałek", "/ piece")
                            ))
                            .font(font(13.0, true))
                            .color(FG),
                        );
                        ui.add_space(8.0);
                        let map_r = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
                        let p = ui.painter();
                        card(p, map_r, 6, INPUT, LINE);
                        let total = det.piece_states.len();
                        if total > 0 {
                            let bins = (map_r.width() as usize).clamp(1, 300);
                            let bw = (map_r.width() - 4.0) / bins as f32;
                            for i in 0..bins {
                                let start = i * total / bins;
                                let end = ((i + 1) * total / bins).max(start + 1).min(total);
                                let slice = &det.piece_states[start..end];
                                let done = slice.iter().filter(|&&v| v == 2).count();
                                let active = slice.iter().any(|&v| v == 1);
                                let color = if done == slice.len() {
                                    GREEN
                                } else if active {
                                    ACCENT_GLOW
                                } else if done > 0 {
                                    PRIMARY
                                } else {
                                    col(0x132240)
                                };
                                p.rect_filled(
                                    rc(map_r.left() + 2.0 + i as f32 * bw, map_r.top() + 3.0, (bw + 0.3).max(1.0), map_r.height() - 6.0),
                                    0,
                                    color,
                                );
                            }
                        }
                    });
                ui.add_space(10.0);

                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        Grid::new("det-stats").num_columns(2).spacing([28.0, 6.0]).show(ui, |ui| {
                            let kv = |ui: &mut Ui, k: &str, v: String| {
                                ui.label(RichText::new(k).color(MUTE).size(12.5));
                                ui.label(RichText::new(v).color(FG).size(12.5));
                                ui.end_row();
                            };
                            kv(ui, "Info Hash:", det.summary.info_hash.clone());
                            kv(ui, l.tr("Folder:", "Folder:"), det.summary.download_dir.clone());
                            kv(ui, l.tr("Stan:", "State:"), state_label(det.summary.state, l).into());
                            kv(ui, l.tr("Postęp:", "Progress:"), format!("{:.2}%", det.summary.progress * 100.0));
                            kv(ui, l.tr("Rozmiar:", "Size:"), format!("{} / {}", format_bytes(det.summary.downloaded_bytes), format_bytes(det.summary.total_bytes)));
                            kv(ui, l.tr("Wysłano:", "Uploaded:"), format_bytes(det.summary.uploaded_bytes));
                            kv(ui, "Ratio:", format!("{:.3}", det.summary.ratio));
                            kv(ui, l.tr("Szczyt pobierania:", "Peak download:"), format_speed(det.summary.peak_download_bps));
                            kv(ui, l.tr("Żądania w locie / Dysk:", "In-flight / Disk queue:"), format!("{} / {}", det.in_flight_requests, det.disk_queue_depth));
                            kv(ui, "DHT:", det.dht_nodes.to_string());
                        });
                        if !det.magnet_uri.is_empty() {
                            ui.add_space(10.0);
                            if ui.button(l.tr("Kopiuj link Magnet", "Copy Magnet URI")).clicked() {
                                ui.ctx().copy_text(det.magnet_uri.clone());
                                app.notify(l.tr("Skopiowano link magnet", "Magnet URI copied"), false);
                            }
                        }
                    });
            }
            DetailTab::Files => {
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{} ({})", l.tr("Pliki w torrencie", "Files"), det.files.len()))
                                    .font(font(13.5, true))
                                    .color(FG),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ar = ui.allocate_space(vec2(148.0, 28.0)).1;
                                if button(ui, ar, "files-apply", l.tr("Zastosuj priorytety", "Apply priorities"), "check", true).clicked() {
                                    let selected: Vec<usize> = app
                                        .file_priorities_draft
                                        .iter()
                                        .enumerate()
                                        .filter_map(|(i, &p)| (p > 0).then_some(i))
                                        .collect();
                                    app.send(Cmd::UpdateOptions(
                                        det.summary.id.clone(),
                                        UpdateTorrentOptions {
                                            selected_files: Some(selected),
                                            file_priorities: Some(app.file_priorities_draft.clone()),
                                            ..Default::default()
                                        },
                                    ));
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if app.file_priorities_draft.len() != det.files.len() {
                            app.file_priorities_draft = det.files.iter().map(|f| f.priority).collect();
                        }
                        for (idx, f) in det.files.iter().enumerate() {
                            let prio = &mut app.file_priorities_draft[idx];
                            ui.horizontal(|ui| {
                                let mut on = *prio > 0;
                                if ui.checkbox(&mut on, "").changed() {
                                    *prio = if on { 1 } else { 0 };
                                }
                                ui.label(
                                    RichText::new(format!("{} ({} • {:.0}%)", f.path, format_bytes(f.length), f.progress * 100.0))
                                        .color(if *prio > 0 { TEXT } else { MUTE })
                                        .size(12.5),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ComboBox::from_id_salt(("fprio", idx))
                                        .width(96.0)
                                        .selected_text(match *prio {
                                            0 => l.tr("Pomiń", "Skip"),
                                            7 => l.tr("Wysoki", "High"),
                                            _ => l.tr("Normalny", "Normal"),
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(prio, 0, l.tr("Pomiń", "Skip"));
                                            ui.selectable_value(prio, 1, l.tr("Normalny", "Normal"));
                                            ui.selectable_value(prio, 7, l.tr("Wysoki", "High"));
                                        });
                                });
                            });
                        }
                    });
            }
            DetailTab::Limits => {
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(16)
                    .show(ui, |ui| {
                        ui.label(RichText::new(l.tr("Kolejka", "Queue")).font(font(14.0, true)).color(FG));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            for (act, lbl) in [
                                ("top", l.tr("Na górę", "Top")),
                                ("up", l.tr("Wyżej", "Up")),
                                ("down", l.tr("Niżej", "Down")),
                                ("bottom", l.tr("Na dół", "Bottom")),
                            ] {
                                let rr = ui.allocate_space(vec2(92.0, 30.0)).1;
                                if button(ui, rr, ("q", act), lbl, "", false).clicked() {
                                    app.send(Cmd::QueueAction(det.summary.id.clone(), act.into()));
                                }
                            }
                        });
                        ui.add_space(14.0);
                        draw_toggle(ui, l.tr("Pobieranie sekwencyjne", "Sequential download"), &mut app.limit_seq_draft);
                        draw_toggle(ui, l.tr("Tryb super-seeding", "Super-seeding mode"), &mut app.limit_super_draft);
                        ui.add_space(10.0);
                        Grid::new("det-lim-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                            ui.label(l.tr("Limit pobierania (KB/s, 0=brak):", "Download limit (KB/s, 0=none):"));
                            ui.add(TextEdit::singleline(&mut app.limit_dl_draft).desired_width(120.0));
                            ui.end_row();
                            ui.label(l.tr("Limit wysyłania (KB/s, 0=brak):", "Upload limit (KB/s, 0=none):"));
                            ui.add(TextEdit::singleline(&mut app.limit_ul_draft).desired_width(120.0));
                            ui.end_row();
                            ui.label(l.tr("Limit ratio (0=brak):", "Ratio limit (0=none):"));
                            ui.add(TextEdit::singleline(&mut app.limit_ratio_draft).desired_width(120.0));
                            ui.end_row();
                            ui.label(l.tr("Limit seedowania (min, 0=brak):", "Seeding time limit (min, 0=none):"));
                            ui.add(TextEdit::singleline(&mut app.limit_time_draft).desired_width(120.0));
                            ui.end_row();
                        });
                        ui.add_space(12.0);
                        let sr = ui.allocate_space(vec2(170.0, 34.0)).1;
                        if button(ui, sr, "lim-save", l.tr("Zapisz limity", "Save limits"), "check", true).clicked() {
                            app.send(Cmd::UpdateOptions(
                                det.summary.id.clone(),
                                UpdateTorrentOptions {
                                    sequential: Some(app.limit_seq_draft),
                                    super_seeding: Some(app.limit_super_draft),
                                    max_download_kbps: app.limit_dl_draft.trim().parse().ok(),
                                    max_upload_kbps: app.limit_ul_draft.trim().parse().ok(),
                                    ratio_limit: app.limit_ratio_draft.trim().parse().ok(),
                                    seeding_time_limit_mins: app.limit_time_draft.trim().parse().ok(),
                                    ..Default::default()
                                },
                            ));
                        }
                    });
            }
            DetailTab::TrackersPeers => {
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("Trackery ({})", det.trackers.len())).font(font(13.5, true)).color(FG));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ar = ui.allocate_space(vec2(124.0, 28.0)).1;
                                if button(ui, ar, "tr-add", l.tr("Dodaj tracker", "Add tracker"), "add", false).clicked() {
                                    app.popup = Some(Popup::AddTracker(TrackerModal {
                                        id: det.summary.id.clone(),
                                        url: String::new(),
                                    }));
                                }
                                let rr = ui.allocate_space(vec2(114.0, 28.0)).1;
                                if button(ui, rr, "tr-reann", "Reannounce", "refresh", false).clicked() {
                                    app.send(Cmd::Reannounce(det.summary.id.clone()));
                                }
                            });
                        });
                        ui.add_space(6.0);
                        for tr in &det.trackers {
                            ui.label(
                                RichText::new(format!(
                                    "[{}] {}  •  {}  (S:{} L:{})",
                                    tr.kind, tr.url, tr.status, tr.seeders, tr.leechers
                                ))
                                .size(12.0)
                                .color(TEXT),
                            );
                        }
                    });
                ui.add_space(10.0);
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(14)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("{} ({})", l.tr("Peerzy", "Peers"), det.peers.len())).font(font(13.5, true)).color(FG));
                        ui.add_space(6.0);
                        for peer in det.peers.iter().take(120) {
                            ui.label(
                                RichText::new(format!(
                                    "{}  •  {}  •  {:.0}%  •  ↓ {}  ↑ {}  •  RTT {} ms  •  {}",
                                    peer.addr,
                                    peer.client,
                                    peer.progress * 100.0,
                                    format_speed(peer.download_bps),
                                    format_speed(peer.upload_bps),
                                    peer.rtt_ms,
                                    peer.source
                                ))
                                .size(11.5)
                                .color(MUTE),
                            );
                        }
                    });
            }
        });
}

fn render_search(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ui.horizontal(|ui| {
        let sr = ui.allocate_space(vec2((ui.available_width() - 340.0).max(160.0), 36.0)).1;
        let changed = text_input(ui, sr, "sq-box", &mut app.search_query, l.tr("Czego szukasz?", "Search query…"));
        let enter = changed && ui.input(|i| i.key_pressed(Key::Enter));
        let go_r = ui.allocate_space(vec2(124.0, 36.0)).1;
        if button(
            ui,
            go_r,
            "sq-go",
            if app.search_busy { l.tr("Szukam…", "Searching…") } else { l.tr("Szukaj", "Search") },
            "search",
            true,
        )
        .clicked()
            || enter
        {
            if !app.search_query.trim().is_empty() && !app.search_busy {
                app.search_busy = true;
                app.send(Cmd::Search(SearchQueryRequest {
                    query: app.search_query.trim().to_string(),
                    min_seeders: app.search_min_seeders.trim().parse().unwrap_or(0),
                    sort_by: match app.search_sort {
                        1 => "size",
                        2 => "date",
                        _ => "seeders",
                    }
                    .into(),
                    ..Default::default()
                }));
            }
        }
        let pr_r = ui.allocate_space(vec2(190.0, 36.0)).1;
        if button(
            ui,
            pr_r,
            "sq-provs",
            l.tr("Źródła wyszukiwania", "Search sources"),
            "settings",
            app.show_providers,
        )
        .clicked()
        {
            app.show_providers = !app.show_providers;
        }
    });

    ui.add_space(8.0);
    if app.show_providers {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(l.tr("Źródła wyszukiwania", "Search providers")).font(font(14.0, true)).color(FG));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(l.tr("Eksportuj JSON", "Export JSON")).clicked() {
                            if let Some(path) = save_file("Eksport źródeł", "providers.json", "JSON", &["json"]) {
                                app.send(Cmd::ExportProviders(path));
                            }
                        }
                        if ui.button(l.tr("Importuj JSON", "Import JSON")).clicked() {
                            if let Some(path) = pick_file("Import źródeł", "JSON", &["json"]) {
                                app.send(Cmd::ImportProviders(path));
                            }
                        }
                        if ui.button(l.tr("Wykryj Jackett / Prowlarr", "Detect Jackett / Prowlarr")).clicked() {
                            app.send(Cmd::DetectLocalIndexers);
                        }
                    });
                });
                ui.add_space(6.0);
                let mut changed = false;
                let mut remove_idx = None;
                let mut test_prov: Option<SearchProvider> = None;
                for (i, p) in app.providers.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut p.enabled, "").changed() {
                            changed = true;
                        }
                        ui.label(RichText::new(format!("{} ({:?}) — {}", p.name, p.kind, p.url)).size(12.0).color(TEXT));
                        if ui.button(l.tr("Testuj", "Test")).clicked() {
                            test_prov = Some(p.clone());
                        }
                        if let Some(res) = app.provider_tests.get(&p.id) {
                            ui.label(
                                RichText::new(format!("{} ({} ms)", if res.ok { "OK" } else { "ERR" }, res.latency_ms))
                                    .color(if res.ok { GREEN } else { RED })
                                    .size(11.5),
                            );
                        }
                        if !p.builtin && ui.button(l.tr("Usuń", "Delete")).clicked() {
                            remove_idx = Some(i);
                        }
                    });
                }
                if let Some(tp) = test_prov {
                    app.send(Cmd::TestProvider(tp));
                }
                if let Some(i) = remove_idx {
                    app.providers.remove(i);
                    changed = true;
                }
                if changed {
                    app.send(Cmd::UpdateProviders(app.providers.clone()));
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut app.new_prov_name).hint_text(l.tr("Nazwa", "Name")).desired_width(120.0));
                    ui.add(TextEdit::singleline(&mut app.new_prov_url).hint_text("URL").desired_width(240.0));
                    ui.add(TextEdit::singleline(&mut app.new_prov_key).hint_text("API key").desired_width(120.0));
                    ComboBox::from_id_salt("np-kind")
                        .selected_text(match app.new_prov_kind {
                            0 => "ArchiveOrg",
                            1 => "Torznab",
                            2 => "RSS",
                            _ => "JSON",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut app.new_prov_kind, 1, "Torznab");
                            ui.selectable_value(&mut app.new_prov_kind, 2, "RSS");
                            ui.selectable_value(&mut app.new_prov_kind, 3, "JSON");
                            ui.selectable_value(&mut app.new_prov_kind, 0, "ArchiveOrg");
                        });
                    if ui.button(l.tr("Dodaj źródło", "Add provider")).clicked()
                        && !app.new_prov_name.trim().is_empty()
                        && !app.new_prov_url.trim().is_empty()
                    {
                        let kind = match app.new_prov_kind {
                            0 => SearchProviderKind::ArchiveOrg,
                            1 => SearchProviderKind::Torznab,
                            2 => SearchProviderKind::Rss,
                            _ => SearchProviderKind::Json,
                        };
                        app.providers.push(SearchProvider {
                            id: format!("custom_{}", app.providers.len() + 1),
                            name: app.new_prov_name.trim().into(),
                            kind,
                            url: app.new_prov_url.trim().into(),
                            api_key: app.new_prov_key.trim().into(),
                            enabled: true,
                            builtin: false,
                        });
                        app.new_prov_name.clear();
                        app.new_prov_url.clear();
                        app.new_prov_key.clear();
                        app.send(Cmd::UpdateProviders(app.providers.clone()));
                    }
                });
                if !app.detected_indexers.is_empty() {
                    ui.add_space(6.0);
                    for idx in &app.detected_indexers {
                        ui.label(
                            RichText::new(format!("{} — {} ({})", idx.name, idx.url, idx.hint))
                                .size(11.5)
                                .color(if idx.reachable { GREEN } else { MUTE }),
                        );
                    }
                }
            });
        ui.add_space(8.0);
    }

    ScrollArea::vertical().id_salt("tt-search-scroll").show(ui, |ui| {
        if let Some(ref res) = app.search_result {
            ui.label(
                RichText::new(format!(
                    "{}: {} ({} ms)",
                    l.tr("Wyniki", "Results"),
                    res.results.len(),
                    res.elapsed_ms
                ))
                .size(12.0)
                .color(MUTE),
            );
            for err in &res.errors {
                ui.label(RichText::new(format!("{}: {}", err.provider_name, err.error)).size(11.5).color(RED));
            }
            ui.add_space(4.0);
            for item in res.results.clone() {
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(12)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&item.title).font(font(13.5, true)).color(FG));
                                ui.label(
                                    RichText::new(format!(
                                        "{}  •  {}  •  S:{}  L:{}  •  {}",
                                        item.provider_name,
                                        format_bytes(item.size_bytes),
                                        item.seeders,
                                        item.leechers,
                                        item.pub_date
                                    ))
                                    .size(11.5)
                                    .color(MUTE),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let br = ui.allocate_space(vec2(104.0, 30.0)).1;
                                if button(ui, br, ("sr-dl", &item.title), l.tr("Pobierz", "Download"), "download", true).clicked() {
                                    app.send(Cmd::AddTorrent(AddTorrentRequest {
                                        magnet_uri: Some(item.magnet_or_torrent.clone()),
                                        download_dir: Some(app.config.download_dir.clone()),
                                        ..Default::default()
                                    }));
                                }
                            });
                        });
                    });
                ui.add_space(5.0);
            }
        } else {
            ui.label(
                RichText::new(l.tr("Wpisz frazę i kliknij Szukaj.", "Enter a query and click Search."))
                    .color(MUTE),
            );
        }
    });
}

fn render_rss(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ScrollArea::vertical().id_salt("tt-rss-scroll").show(ui, |ui| {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(l.tr("Kanały RSS", "RSS feeds")).font(font(14.5, true)).color(FG));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let rr = ui.allocate_space(vec2(138.0, 28.0)).1;
                        if button(ui, rr, "rss-ref", l.tr("Odśwież teraz", "Refresh now"), "refresh", false).clicked() {
                            app.send(Cmd::RefreshRss);
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut app.new_feed_name).hint_text(l.tr("Nazwa kanału", "Feed name")).desired_width(150.0));
                    ui.add(TextEdit::singleline(&mut app.new_feed_url).hint_text("https://...").desired_width(340.0));
                    if ui.button(l.tr("Dodaj kanał", "Add feed")).clicked() && !app.new_feed_url.trim().is_empty() {
                        app.send(Cmd::AddRssFeed(AddRssFeedRequest {
                            url: app.new_feed_url.trim().into(),
                            name: (!app.new_feed_name.trim().is_empty()).then_some(app.new_feed_name.trim().into()),
                        }));
                        app.new_feed_url.clear();
                        app.new_feed_name.clear();
                    }
                });
                ui.add_space(8.0);
                for feed in app.rss.feeds.clone() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} — {} ({})", feed.name, feed.url, feed.items.len())).size(12.0).color(TEXT));
                        if ui.button(l.tr("Usuń", "Delete")).clicked() {
                            app.send(Cmd::RemoveRssFeed(feed.id.clone()));
                        }
                    });
                }
            });

        ui.add_space(10.0);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Reguły automatycznego pobierania", "Auto-download rules")).font(font(14.5, true)).color(FG));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut app.new_rule_name).hint_text(l.tr("Nazwa", "Name")).desired_width(110.0));
                    ui.add(TextEdit::singleline(&mut app.new_rule_contains).hint_text(l.tr("Zawiera", "Contains")).desired_width(120.0));
                    ui.add(TextEdit::singleline(&mut app.new_rule_regex).hint_text("Regex").desired_width(120.0));
                    ui.add(TextEdit::singleline(&mut app.new_rule_not).hint_text(l.tr("Wyklucz", "Exclude")).desired_width(110.0));
                    ui.add(TextEdit::singleline(&mut app.new_rule_cat).hint_text(l.tr("Kategoria", "Category")).desired_width(100.0));
                    if ui.button(l.tr("Dodaj regułę", "Add rule")).clicked() && !app.new_rule_name.trim().is_empty() {
                        app.send(Cmd::AddRssRule(AddRssRuleRequest {
                            name: app.new_rule_name.trim().into(),
                            feed_id: None,
                            contains: app.new_rule_contains.trim().into(),
                            regex_pattern: app.new_rule_regex.trim().into(),
                            not_contains: app.new_rule_not.trim().into(),
                            category: app.new_rule_cat.trim().into(),
                            download_dir: String::new(),
                            enabled: true,
                        }));
                        app.new_rule_name.clear();
                        app.new_rule_contains.clear();
                        app.new_rule_regex.clear();
                        app.new_rule_not.clear();
                        app.new_rule_cat.clear();
                    }
                });
                ui.add_space(6.0);
                for rule in app.rss.rules.clone() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  [{} / {}]",
                                rule.name, rule.contains, rule.regex_pattern
                            ))
                            .size(12.0)
                            .color(TEXT),
                        );
                        if ui.button(l.tr("Usuń", "Delete")).clicked() {
                            app.send(Cmd::RemoveRssRule(rule.id.clone()));
                        }
                    });
                }
            });

        ui.add_space(10.0);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Wpisy z kanałów", "Feed items")).font(font(14.5, true)).color(FG));
                ui.add_space(6.0);
                for feed in app.rss.feeds.clone() {
                    for item in feed.items.iter().take(40) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("[{}] {}", feed.name, item.title)).size(12.0).color(TEXT));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if !item.magnet_or_torrent.is_empty() && ui.button(l.tr("Pobierz", "Download")).clicked() {
                                    app.send(Cmd::DownloadRssItem(item.magnet_or_torrent.clone(), None));
                                }
                            });
                        });
                    }
                }
            });
    });
}

fn render_diagnostics(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ui.horizontal(|ui| {
        for (lbl, val) in [
            ("Port", app.listen_port.to_string()),
            ("DHT", app.dht_nodes.to_string()),
            ("NAT", app.nat_status.clone()),
            (l.tr("Zablok. IP", "Blocked IPs"), app.blocked_ips.to_string()),
            (l.tr("Bany peerów", "Banned peers"), app.banned_peers.to_string()),
        ] {
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(12)
                .inner_margin(vec2(14.0, 10.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(lbl).size(11.0).color(MUTE));
                    ui.label(RichText::new(val).font(font(14.5, true)).color(FG));
                });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ex_r = ui.allocate_space(vec2(126.0, 32.0)).1;
            if button(ui, ex_r, "log-exp", l.tr("Eksportuj logi", "Export logs"), "folder", false).clicked() {
                if let Some(p) = save_file("Zapisz logi", "turbotorrent-logs.txt", "Text", &["txt"]) {
                    match std::fs::write(&p, format_logs_text()) {
                        Ok(_) => app.notify(l.tr("Wyeksportowano logi", "Logs exported"), false),
                        Err(e) => app.notify(format!("{e}"), true),
                    }
                }
            }
            let pc_r = ui.allocate_space(vec2(120.0, 32.0)).1;
            if button(ui, pc_r, "log-port", l.tr("Sprawdź port", "Check port"), "refresh", true).clicked() {
                app.send(Cmd::PortCheck);
            }
        });
    });

    if let Some(ref pc) = app.port_check {
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{}: {} (bind: {})",
                l.tr("Wynik testu portu", "Port check"),
                pc.message,
                if pc.local_bound { "OK" } else { "ERR" }
            ))
            .size(12.0)
            .color(if pc.local_bound { GREEN } else { AMBER }),
        );
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut app.log_filter).hint_text(l.tr("Filtruj logi…", "Filter logs…")).desired_width(220.0));
        for (i, lvl) in ["ALL", "INFO", "WARN", "ERROR"].iter().enumerate() {
            let sel = app.log_level == i;
            if ui.selectable_label(sel, *lvl).clicked() {
                app.log_level = i;
            }
        }
    });
    ui.add_space(6.0);

    let filter = app.log_filter.trim().to_ascii_lowercase();
    Frame::new()
        .fill(INPUT)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(12)
        .inner_margin(10)
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("tt-log-scroll")
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for e in app.logs.iter().filter(|e| {
                        let lvl = e.level.to_ascii_uppercase();
                        let ok_lvl = match app.log_level {
                            1 => lvl.contains("INFO"),
                            2 => lvl.contains("WARN"),
                            3 => lvl.contains("ERROR"),
                            _ => true,
                        };
                        ok_lvl
                            && (filter.is_empty()
                                || e.message.to_ascii_lowercase().contains(&filter)
                                || e.target.to_ascii_lowercase().contains(&filter))
                    }) {
                        let c = match e.level.to_ascii_uppercase().as_str() {
                            "ERROR" => RED,
                            "WARN" => AMBER,
                            _ => MUTE,
                        };
                        ui.label(
                            RichText::new(format!("[{}] {}: {}", e.level, e.target, e.message))
                                .monospace()
                                .size(11.5)
                                .color(c),
                        );
                    }
                });
        });
}

fn render_settings(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ScrollArea::vertical().id_salt("tt-settings-scroll").show(ui, |ui| {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(16)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Ogólne i język", "General & language")).font(font(14.5, true)).color(FG));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(l.tr("Język interfejsu:", "Interface language:"));
                    if ui.selectable_label(app.lang == Lang::Pl, "Polski").clicked() {
                        app.lang = Lang::Pl;
                    }
                    if ui.selectable_label(app.lang == Lang::En, "English").clicked() {
                        app.lang = Lang::En;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(l.tr("Sprawdź aktualizacje", "Check updates")).clicked() {
                            app.send(Cmd::CheckUpdate(app.config_draft.update_check_url.clone()));
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(l.tr("Folder pobierania:", "Download folder:"));
                    ui.add(TextEdit::singleline(&mut app.config_draft.download_dir).desired_width(360.0));
                    if ui.button(l.tr("Wybierz", "Browse")).clicked() {
                        if let Some(d) = pick_folder(l.tr("Folder pobierania", "Download folder")) {
                            app.config_draft.download_dir = d;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(l.tr("Folder tymczasowy:", "Incomplete folder:"));
                    ui.add(TextEdit::singleline(&mut app.config_draft.incomplete_dir).desired_width(360.0));
                    if ui.button(l.tr("Wybierz", "Browse")).clicked() {
                        if let Some(d) = pick_folder(l.tr("Folder tymczasowy", "Incomplete folder")) {
                            app.config_draft.incomplete_dir = d;
                        }
                    }
                });
            });

        ui.add_space(10.0);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(16)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Limity, kolejka i sieć", "Limits, queue & network")).font(font(14.5, true)).color(FG));
                ui.add_space(6.0);
                let mut port = app.config_draft.listen_port.to_string();
                let mut peers = app.config_draft.max_peers_per_torrent.to_string();
                let mut dl = app.config_draft.max_download_kbps.to_string();
                let mut ul = app.config_draft.max_upload_kbps.to_string();
                let mut adl = app.config_draft.max_active_downloads.to_string();
                let mut aul = app.config_draft.max_active_seeds.to_string();
                let mut cache = app.config_draft.write_cache_mb.to_string();
                Grid::new("cfg-grid").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                    ui.label(l.tr("Port nasłuchu:", "Listen port:"));
                    if ui.add(TextEdit::singleline(&mut port).desired_width(120.0)).changed() {
                        if let Ok(v) = port.trim().parse() { app.config_draft.listen_port = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Max peerów na torrent:", "Max peers / torrent:"));
                    if ui.add(TextEdit::singleline(&mut peers).desired_width(120.0)).changed() {
                        if let Ok(v) = peers.trim().parse() { app.config_draft.max_peers_per_torrent = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Max pobieranie (KB/s, 0=brak):", "Max DL (KB/s, 0=none):"));
                    if ui.add(TextEdit::singleline(&mut dl).desired_width(120.0)).changed() {
                        if let Ok(v) = dl.trim().parse() { app.config_draft.max_download_kbps = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Max wysyłanie (KB/s, 0=brak):", "Max UL (KB/s, 0=none):"));
                    if ui.add(TextEdit::singleline(&mut ul).desired_width(120.0)).changed() {
                        if let Ok(v) = ul.trim().parse() { app.config_draft.max_upload_kbps = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Max aktywnych pobrań:", "Max active downloads:"));
                    if ui.add(TextEdit::singleline(&mut adl).desired_width(120.0)).changed() {
                        if let Ok(v) = adl.trim().parse() { app.config_draft.max_active_downloads = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Max aktywnych seedów:", "Max active seeds:"));
                    if ui.add(TextEdit::singleline(&mut aul).desired_width(120.0)).changed() {
                        if let Ok(v) = aul.trim().parse() { app.config_draft.max_active_seeds = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Cache zapisu (MB):", "Write cache (MB):"));
                    if ui.add(TextEdit::singleline(&mut cache).desired_width(120.0)).changed() {
                        if let Ok(v) = cache.trim().parse() { app.config_draft.write_cache_mb = v; }
                    }
                    ui.end_row();
                    ui.label(l.tr("Interfejs / blokada VPN:", "Bind interface / VPN kill-switch:"));
                    ComboBox::from_id_salt("cfg-if")
                        .selected_text(if app.config_draft.bind_interface.is_empty() {
                            l.tr("Dowolny", "Any")
                        } else {
                            &app.config_draft.bind_interface
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut app.config_draft.bind_interface, String::new(), l.tr("Dowolny", "Any"));
                            for iface in &app.interfaces {
                                ui.selectable_value(
                                    &mut app.config_draft.bind_interface,
                                    iface.ip.clone(),
                                    format!("{} ({})", iface.name, iface.ip),
                                );
                            }
                        });
                    ui.end_row();
                });

                ui.add_space(10.0);
                draw_toggle(ui, "DHT (Kademlia)", &mut app.config_draft.enable_dht);
                draw_toggle(ui, "PEX (Peer Exchange)", &mut app.config_draft.enable_pex);
                draw_toggle(ui, "WebSeeds (BEP-19)", &mut app.config_draft.enable_webseeds);
                draw_toggle(ui, "UPnP", &mut app.config_draft.enable_upnp);
                draw_toggle(ui, "uTP", &mut app.config_draft.enable_utp);
                draw_toggle(ui, "LPD (Local Peer Discovery)", &mut app.config_draft.enable_lpd);
                draw_toggle(ui, "MSE / PE", &mut app.config_draft.enable_mse);
                draw_toggle(ui, l.tr("Wymuś szyfrowanie", "Require encryption"), &mut app.config_draft.require_encryption);
                draw_toggle(ui, l.tr("Automatyczne publiczne trackery", "Automatic public trackers"), &mut app.config_draft.enable_public_trackers);
                draw_toggle(ui, l.tr("Prealokacja plików", "Preallocate files"), &mut app.config_draft.preallocate_files);
            });

        ui.add_space(10.0);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(16)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Harmonogram i filtr IP", "Scheduler & IP filter")).font(font(14.5, true)).color(FG));
                draw_toggle(ui, l.tr("Włącz harmonogram prędkości", "Enable speed scheduler"), &mut app.config_draft.scheduler_enabled);
                draw_toggle(ui, l.tr("Włącz filtr IP", "Enable IP filter"), &mut app.config_draft.enable_ip_filter);
                if app.config_draft.enable_ip_filter {
                    ui.add(
                        TextEdit::multiline(&mut app.config_draft.ip_blocklist_text)
                            .desired_rows(3)
                            .desired_width(ui.available_width())
                            .hint_text("1.2.3.4 / 10.0.0.0/8"),
                    );
                }
            });

        ui.add_space(10.0);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(14)
            .inner_margin(16)
            .show(ui, |ui| {
                ui.label(RichText::new(l.tr("Kategorie", "Categories")).font(font(14.5, true)).color(FG));
                let mut rm = None;
                for (i, c) in app.categories.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} ({}) — {}", c.name, c.color_hex, c.download_dir)).size(12.0));
                        if ui.button(l.tr("Usuń", "Delete")).clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    app.categories.remove(i);
                    app.send(Cmd::UpdateCategories(app.categories.clone()));
                }
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut app.new_cat_name).hint_text(l.tr("Nazwa", "Name")).desired_width(120.0));
                    ui.add(TextEdit::singleline(&mut app.new_cat_color).hint_text("#2F6BFF").desired_width(90.0));
                    ui.add(TextEdit::singleline(&mut app.new_cat_dir).hint_text(l.tr("Folder", "Folder")).desired_width(220.0));
                    if ui.button(l.tr("Dodaj", "Add")).clicked() && !app.new_cat_name.trim().is_empty() {
                        app.categories.push(CategoryConfig {
                            name: app.new_cat_name.trim().into(),
                            color_hex: app.new_cat_color.trim().into(),
                            download_dir: app.new_cat_dir.trim().into(),
                        });
                        app.new_cat_name.clear();
                        app.new_cat_dir.clear();
                        app.send(Cmd::UpdateCategories(app.categories.clone()));
                    }
                });
            });

        ui.add_space(12.0);
        let sr = ui.allocate_space(vec2(190.0, 38.0)).1;
        if button(ui, sr, "cfg-save", l.tr("Zapisz ustawienia", "Save settings"), "check", true).clicked() {
            app.send(Cmd::UpdateConfig(app.config_draft.clone()));
        }
    });
}

pub fn render_status_bar(app: &TurboApp, ui: &mut Ui, r: Rect) {
    let l = app.lang;
    let p = ui.painter().clone();
    p.rect_filled(r, 0, BG);
    hr(&p, r.left(), r.top() + 0.5, r.width());

    let dot_col = if app.killswitch_active {
        RED
    } else if app.engine_ready {
        GREEN
    } else {
        MUTE
    };
    p.circle_filled(pos2(r.left() + 20.0, r.center().y), 4.0, dot_col);

    let active = app
        .torrents
        .iter()
        .filter(|t| matches!(t.state, TorrentState::Downloading | TorrentState::FetchingMetadata | TorrentState::Checking))
        .count();
    let queued = app.torrents.iter().filter(|t| t.state == TorrentState::Queued).count();

    let left = if app.killswitch_active {
        l.tr(
            "Blokada VPN aktywna – brak interfejsu",
            "VPN kill-switch active – interface down",
        )
        .to_string()
    } else if app.engine_ready {
        format!(
            "DHT: {}  •  Port: {}  •  {}: {active}  •  {}: {queued}",
            app.dht_nodes,
            app.listen_port,
            l.tr("Aktywne", "Active"),
            l.tr("Kolejka", "Queued"),
        )
    } else {
        l.tr("Uruchamianie silnika…", "Starting engine…").to_string()
    };
    tx(&p, r.left() + 33.0, r.center().y, &left, 11.5, false, if app.killswitch_active { RED } else { MUTE });
    right_tx(
        &p,
        r.right() - 20.0,
        r.center().y,
        &format!("↓ {}   ↑ {}", format_speed(app.global_dl_bps), format_speed(app.global_ul_bps)),
        12.0,
        true,
        FG,
    );
}

pub fn render_modals(app: &mut TurboApp, ctx: &Context) {
    let Some(mut popup) = app.popup.take() else {
        return;
    };
    let l = app.lang;
    let mut keep = true;
    let mut submit_add: Option<AddModal> = None;
    let mut preview_add: Option<AddTorrentRequest> = None;
    let mut submit_create: Option<CreateModal> = None;
    let mut submit_delete: Option<(Vec<String>, bool)> = None;
    let mut submit_move: Option<(String, String)> = None;
    let mut submit_tracker: Option<(String, String)> = None;

    let modal = Modal::new(Id::new("tt-modal"))
        .frame(
            Frame::new()
                .fill(PANEL)
                .inner_margin(22)
                .corner_radius(16)
                .stroke(Stroke::new(1.0_f32, LINE)),
        )
        .backdrop_color(Color32::from_black_alpha(190))
        .show(ctx, |ui| {
            ui.set_width(500.0);
            match &mut popup {
                Popup::Add(m) => {
                    ui.label(RichText::new(l.tr("Dodaj torrent", "Add torrent")).font(font(18.0, true)).color(FG));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut m.magnet_or_path)
                                .hint_text(l.tr("Link magnet:? lub ścieżka .torrent", "magnet:? link or .torrent path"))
                                .desired_width(370.0),
                        );
                        if ui.button(l.tr("Plik…", "File…")).clicked() {
                            if let Some(p) = pick_file("Wybierz .torrent", "Torrent", &["torrent"]) {
                                m.magnet_or_path = p;
                                m.preview = None;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Zapisz do:", "Save to:"));
                        ui.add(TextEdit::singleline(&mut m.download_dir).desired_width(330.0));
                        if ui.button(l.tr("Folder…", "Folder…")).clicked() {
                            if let Some(d) = pick_folder(l.tr("Folder pobierania", "Download folder")) {
                                m.download_dir = d;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Kategoria:", "Category:"));
                        ui.add(TextEdit::singleline(&mut m.category).desired_width(150.0));
                        ui.checkbox(&mut m.sequential, l.tr("Sekwencyjnie", "Sequential"));
                        if ui.button(l.tr("Podgląd plików", "Preview files")).clicked() && !m.magnet_or_path.trim().is_empty() {
                            m.loading_preview = true;
                            m.error = None;
                            preview_add = Some(TurboApp::build_add_request(m));
                        }
                    });
                    if m.loading_preview {
                        ui.label(RichText::new(l.tr("Wczytywanie podglądu…", "Loading preview…")).color(ACCENT_GLOW));
                    }
                    if let Some(ref e) = m.error {
                        ui.label(RichText::new(e).color(RED).size(12.0));
                    }
                    if let Some(ref pv) = m.preview {
                        ui.separator();
                        ui.label(RichText::new(format!("{} ({})", pv.name, format_bytes(pv.total_bytes))).font(font(13.0, true)).color(FG));
                        ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                            for f in &pv.files {
                                let mut on = m.selected_files.contains(&f.index);
                                if ui.checkbox(&mut on, format!("{} ({})", f.path, format_bytes(f.length))).changed() {
                                    if on {
                                        m.selected_files.insert(f.index);
                                    } else {
                                        m.selected_files.remove(&f.index);
                                    }
                                }
                            }
                        });
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(l.tr("Anuluj", "Cancel")).clicked() {
                            keep = false;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let ar = ui.allocate_space(vec2(140.0, 34.0)).1;
                            if button(ui, ar, "add-ok", l.tr("Dodaj", "Add"), "add", true).clicked()
                                && !m.magnet_or_path.trim().is_empty()
                            {
                                submit_add = Some(AddModal {
                                    magnet_or_path: m.magnet_or_path.clone(),
                                    download_dir: m.download_dir.clone(),
                                    category: m.category.clone(),
                                    sequential: m.sequential,
                                    preview: m.preview.clone(),
                                    selected_files: m.selected_files.clone(),
                                    loading_preview: false,
                                    error: None,
                                });
                                keep = false;
                            }
                        });
                    });
                }
                Popup::Create(m) => {
                    ui.label(RichText::new(l.tr("Utwórz plik .torrent", "Create .torrent file")).font(font(18.0, true)).color(FG));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Źródło:", "Source:"));
                        ui.add(TextEdit::singleline(&mut m.source_path).desired_width(290.0));
                        if ui.button(l.tr("Plik", "File")).clicked() {
                            if let Some(p) = pick_file("Wybierz plik", "Wszystkie", &["*"]) {
                                m.source_path = p;
                            }
                        }
                        if ui.button(l.tr("Folder", "Folder")).clicked() {
                            if let Some(p) = pick_folder("Wybierz folder") {
                                m.source_path = p;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Zapisz jako:", "Output:"));
                        ui.add(TextEdit::singleline(&mut m.output_path).desired_width(320.0));
                        if ui.button(l.tr("Wybierz", "Browse")).clicked() {
                            if let Some(p) = save_file("Zapisz .torrent", "nowy.torrent", "Torrent", &["torrent"]) {
                                m.output_path = p;
                            }
                        }
                    });
                    ui.label(l.tr("Trackery (po jednym w linii):", "Trackers (one per line):"));
                    ui.add(TextEdit::multiline(&mut m.trackers_text).desired_rows(3).desired_width(480.0));
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Komentarz:", "Comment:"));
                        ui.add(TextEdit::singleline(&mut m.comment).desired_width(260.0));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut m.is_private, l.tr("Prywatny", "Private"));
                        ui.checkbox(&mut m.v2_hybrid, "Hybrydowy v1+v2");
                        ui.checkbox(&mut m.start_seeding, l.tr("Udostępniaj od razu", "Start seeding"));
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button(l.tr("Anuluj", "Cancel")).clicked() {
                            keep = false;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let cr = ui.allocate_space(vec2(140.0, 34.0)).1;
                            if button(ui, cr, "cr-ok", l.tr("Utwórz", "Create"), "check", true).clicked()
                                && !m.source_path.trim().is_empty()
                                && !m.output_path.trim().is_empty()
                            {
                                submit_create = Some(CreateModal {
                                    source_path: m.source_path.clone(),
                                    output_path: m.output_path.clone(),
                                    piece_length_kb: m.piece_length_kb,
                                    trackers_text: m.trackers_text.clone(),
                                    web_seeds_text: m.web_seeds_text.clone(),
                                    comment: m.comment.clone(),
                                    is_private: m.is_private,
                                    start_seeding: m.start_seeding,
                                    v2_hybrid: m.v2_hybrid,
                                });
                            }
                        });
                    });
                }
                Popup::Delete(m) => {
                    ui.label(RichText::new(l.tr("Usunąć torrent?", "Delete torrent?")).font(font(18.0, true)).color(FG));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&m.title).color(TEXT));
                    ui.checkbox(&mut m.delete_files, l.tr("Usuń również pobrane pliki z dysku", "Also delete downloaded files from disk"));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(l.tr("Anuluj", "Cancel")).clicked() {
                            keep = false;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let dr = ui.allocate_space(vec2(130.0, 34.0)).1;
                            if button(ui, dr, "del-ok", l.tr("Usuń", "Delete"), "trash", true).clicked() {
                                submit_delete = Some((m.ids.clone(), m.delete_files));
                                keep = false;
                            }
                        });
                    });
                }
                Popup::Move(m) => {
                    ui.label(RichText::new(l.tr("Przenieś dane torrenta", "Move torrent storage")).font(font(18.0, true)).color(FG));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut m.new_dir).desired_width(370.0));
                        if ui.button(l.tr("Folder…", "Folder…")).clicked() {
                            if let Some(d) = pick_folder(l.tr("Nowy folder", "New folder")) {
                                m.new_dir = d;
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(l.tr("Anuluj", "Cancel")).clicked() { keep = false; }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mr = ui.allocate_space(vec2(130.0, 34.0)).1;
                            if button(ui, mr, "mv-ok", l.tr("Przenieś", "Move"), "check", true).clicked() {
                                submit_move = Some((m.id.clone(), m.new_dir.clone()));
                                keep = false;
                            }
                        });
                    });
                }
                Popup::AddTracker(m) => {
                    ui.label(RichText::new(l.tr("Dodaj tracker", "Add tracker")).font(font(18.0, true)).color(FG));
                    ui.add_space(8.0);
                    ui.add(TextEdit::singleline(&mut m.url).hint_text("udp://... lub https://...").desired_width(470.0));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(l.tr("Anuluj", "Cancel")).clicked() { keep = false; }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let tr = ui.allocate_space(vec2(130.0, 34.0)).1;
                            if button(ui, tr, "tr-ok", l.tr("Dodaj", "Add"), "add", true).clicked() && !m.url.trim().is_empty() {
                                submit_tracker = Some((m.id.clone(), m.url.trim().to_string()));
                                keep = false;
                            }
                        });
                    });
                }
                Popup::UpdateResult(u) => {
                    ui.label(RichText::new(l.tr("Sprawdzanie aktualizacji", "Update check")).font(font(18.0, true)).color(FG));
                    ui.add_space(8.0);
                    ui.label(format!(
                        "{}: {}  →  {}",
                        l.tr("Wersja", "Version"),
                        u.current_version,
                        u.latest_version
                    ));
                    ui.label(if u.update_available {
                        l.tr("Dostępna nowa wersja!", "New version available!")
                    } else {
                        l.tr("Masz najnowszą wersję.", "You are up to date.")
                    });
                    if !u.release_notes.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&u.release_notes).size(12.0).color(MUTE));
                    }
                    ui.add_space(12.0);
                    if ui.button(l.tr("Zamknij", "Close")).clicked() {
                        keep = false;
                    }
                }
            }
        });

    if let Some(req) = preview_add {
        app.send(Cmd::PreviewTorrent(req));
    }
    if let Some(m) = submit_add {
        app.send(Cmd::AddTorrent(TurboApp::build_add_request(&m)));
    }
    if let Some(m) = submit_create {
        app.send(Cmd::CreateTorrent(TurboApp::build_create_request(&m)));
    }
    if let Some((ids, del_files)) = submit_delete {
        for id in ids {
            app.send(Cmd::Remove(id, del_files));
        }
        app.selected_ids.clear();
        if matches!(app.screen, Screen::Details(_)) {
            app.open_screen(Screen::Transfers);
        }
    }
    if let Some((id, dir)) = submit_move {
        app.send(Cmd::MoveStorage(id, dir));
    }
    if let Some((id, url)) = submit_tracker {
        app.send(Cmd::AddTracker(id, url));
    }

    if keep && !modal.should_close() {
        app.popup = Some(popup);
    }
}
