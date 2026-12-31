use super::*;
pub(super) fn render_transfers(app: &mut TurboApp, ui: &mut Ui) {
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
                    Button::new(RichText::new(text).font(font(12.0, sel)).color(if sel {
                        FG
                    } else {
                        MUTE
                    }))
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
                        RichText::new(format!("{}: {count}", l.tr("Zaznaczono", "Selected")))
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
                    if button(
                        ui,
                        r2,
                        "bk-pause",
                        l.tr("Wstrzymaj", "Pause"),
                        "pause",
                        false,
                    )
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
                            title: format!(
                                "{} ({count})",
                                l.tr("Zaznaczone torrenty", "Selected torrents")
                            ),
                            ids: ids.clone(),
                            delete_files: false,
                        }));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let rc_btn = ui.allocate_space(vec2(84.0, 26.0)).1;
                        if button(
                            ui,
                            rc_btn,
                            "bk-clr",
                            l.tr("Wyczyść", "Clear"),
                            "close",
                            false,
                        )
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
        glyph(
            ui.painter(),
            empty_r.center() - vec2(0.0, 44.0),
            "download",
            ACCENT_GLOW,
        );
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
                title_resp.context_menu(|ui|{if ui.button(l.tr("Otwórz w odtwarzaczu","Open in player")).clicked(){app.send(Cmd::Play(t.id.clone()));ui.close_menu();}});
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
