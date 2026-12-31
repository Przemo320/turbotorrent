use super::*;
pub(super) fn render_details(app: &mut TurboApp, ui: &mut Ui, id: &str) {
    let l = app.lang;
    ui.horizontal(|ui| {
        let br = ui.allocate_space(vec2(96.0, 32.0)).1;
        if button(ui, br, "det-back", l.tr("Wróć", "Back"), "back", false).clicked() {
            app.open_screen(Screen::Transfers);
            return;
        }
        if let Some(ref d) = app.details {
            ui.add_space(8.0);
            ui.label(
                RichText::new(&d.summary.name)
                    .font(font(15.5, true))
                    .color(FG),
            );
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
                    RichText::new(
                        l.tr("Ładowanie szczegółów torrenta…", "Loading torrent details…"),
                    )
                    .color(MUTE),
                );
            });
        return;
    };

    ui.horizontal(|ui| {
        for (tab, label) in [
            (DetailTab::Overview, l.tr("Podsumowanie", "Overview")),
            (DetailTab::Files, l.tr("Pliki", "Files")),
            (
                DetailTab::Limits,
                l.tr("Kolejka i limity", "Queue & Limits"),
            ),
            (
                DetailTab::TrackersPeers,
                l.tr("Trackery i peerzy", "Trackers & Peers"),
            ),
        ] {
            let sel = app.detail_tab == tab;
            if ui
                .add(
                    Button::new(RichText::new(label).font(font(12.5, sel)).color(if sel {
                        FG
                    } else {
                        MUTE
                    }))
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
            if button(
                ui,
                r_mv,
                "det-move",
                l.tr("Przenieś dane", "Move data"),
                "folder",
                false,
            )
            .clicked()
            {
                app.popup = Some(Popup::Move(MoveModal {
                    id: det.summary.id.clone(),
                    new_dir: det.summary.download_dir.clone(),
                }));
            }
            let r_rc = ui.allocate_space(vec2(114.0, 30.0)).1;
            if button(
                ui,
                r_rc,
                "det-chk",
                l.tr("Sprawdź", "Recheck"),
                "recheck",
                false,
            )
            .clicked()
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
                                    rc(
                                        map_r.left() + 2.0 + i as f32 * bw,
                                        map_r.top() + 3.0,
                                        (bw + 0.3).max(1.0),
                                        map_r.height() - 6.0,
                                    ),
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
                        Grid::new("det-stats")
                            .num_columns(2)
                            .spacing([28.0, 6.0])
                            .show(ui, |ui| {
                                let kv = |ui: &mut Ui, k: &str, v: String| {
                                    ui.label(RichText::new(k).color(MUTE).size(12.5));
                                    ui.label(RichText::new(v).color(FG).size(12.5));
                                    ui.end_row();
                                };
                                kv(ui, "Info Hash:", det.summary.info_hash.clone());
                                kv(
                                    ui,
                                    l.tr("Folder:", "Folder:"),
                                    det.summary.download_dir.clone(),
                                );
                                kv(
                                    ui,
                                    l.tr("Stan:", "State:"),
                                    state_label(det.summary.state, l).into(),
                                );
                                kv(
                                    ui,
                                    l.tr("Postęp:", "Progress:"),
                                    format!("{:.2}%", det.summary.progress * 100.0),
                                );
                                kv(
                                    ui,
                                    l.tr("Rozmiar:", "Size:"),
                                    format!(
                                        "{} / {}",
                                        format_bytes(det.summary.downloaded_bytes),
                                        format_bytes(det.summary.total_bytes)
                                    ),
                                );
                                kv(
                                    ui,
                                    l.tr("Wysłano:", "Uploaded:"),
                                    format_bytes(det.summary.uploaded_bytes),
                                );
                                kv(ui, "Ratio:", format!("{:.3}", det.summary.ratio));
                                kv(
                                    ui,
                                    l.tr("Szczyt pobierania:", "Peak download:"),
                                    format_speed(det.summary.peak_download_bps),
                                );
                                kv(
                                    ui,
                                    l.tr("Żądania w locie / Dysk:", "In-flight / Disk queue:"),
                                    format!(
                                        "{} / {}",
                                        det.in_flight_requests, det.disk_queue_depth
                                    ),
                                );
                                kv(ui, "DHT:", det.dht_nodes.to_string());
                            });
                        if !det.magnet_uri.is_empty() {
                            ui.add_space(10.0);
                            if ui
                                .button(l.tr("Kopiuj link Magnet", "Copy Magnet URI"))
                                .clicked()
                            {
                                ui.ctx().copy_text(det.magnet_uri.clone());
                                app.notify(
                                    l.tr("Skopiowano link magnet", "Magnet URI copied"),
                                    false,
                                );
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
                                RichText::new(format!(
                                    "{} ({})",
                                    l.tr("Pliki w torrencie", "Files"),
                                    det.files.len()
                                ))
                                .font(font(13.5, true))
                                .color(FG),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ar = ui.allocate_space(vec2(148.0, 28.0)).1;
                                if button(
                                    ui,
                                    ar,
                                    "files-apply",
                                    l.tr("Zastosuj priorytety", "Apply priorities"),
                                    "check",
                                    true,
                                )
                                .clicked()
                                {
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
                                            file_priorities: Some(
                                                app.file_priorities_draft.clone(),
                                            ),
                                            ..Default::default()
                                        },
                                    ));
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if app.file_priorities_draft.len() != det.files.len() {
                            app.file_priorities_draft =
                                det.files.iter().map(|f| f.priority).collect();
                        }
                        for (idx, f) in det.files.iter().enumerate() {
                            let prio = &mut app.file_priorities_draft[idx];
                            ui.horizontal(|ui| {
                                let mut on = *prio > 0;
                                if ui.checkbox(&mut on, "").changed() {
                                    *prio = if on { 1 } else { 0 };
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} ({} • {:.0}%)",
                                        f.path,
                                        format_bytes(f.length),
                                        f.progress * 100.0
                                    ))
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
                                            ui.selectable_value(
                                                prio,
                                                1,
                                                l.tr("Normalny", "Normal"),
                                            );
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
                        ui.label(
                            RichText::new(l.tr("Kolejka", "Queue"))
                                .font(font(14.0, true))
                                .color(FG),
                        );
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
                        draw_toggle(
                            ui,
                            l.tr("Pobieranie sekwencyjne", "Sequential download"),
                            &mut app.limit_seq_draft,
                        );
                        draw_toggle(
                            ui,
                            l.tr("Tryb super-seeding", "Super-seeding mode"),
                            &mut app.limit_super_draft,
                        );
                        ui.add_space(10.0);
                        Grid::new("det-lim-grid")
                            .num_columns(2)
                            .spacing([16.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(l.tr(
                                    "Limit pobierania (KB/s, 0=brak):",
                                    "Download limit (KB/s, 0=none):",
                                ));
                                ui.add(
                                    TextEdit::singleline(&mut app.limit_dl_draft)
                                        .desired_width(120.0),
                                );
                                ui.end_row();
                                ui.label(l.tr(
                                    "Limit wysyłania (KB/s, 0=brak):",
                                    "Upload limit (KB/s, 0=none):",
                                ));
                                ui.add(
                                    TextEdit::singleline(&mut app.limit_ul_draft)
                                        .desired_width(120.0),
                                );
                                ui.end_row();
                                ui.label(l.tr("Limit ratio (0=brak):", "Ratio limit (0=none):"));
                                ui.add(
                                    TextEdit::singleline(&mut app.limit_ratio_draft)
                                        .desired_width(120.0),
                                );
                                ui.end_row();
                                ui.label(l.tr(
                                    "Limit seedowania (min, 0=brak):",
                                    "Seeding time limit (min, 0=none):",
                                ));
                                ui.add(
                                    TextEdit::singleline(&mut app.limit_time_draft)
                                        .desired_width(120.0),
                                );
                                ui.end_row();
                            });
                        ui.add_space(12.0);
                        let sr = ui.allocate_space(vec2(170.0, 34.0)).1;
                        if button(
                            ui,
                            sr,
                            "lim-save",
                            l.tr("Zapisz limity", "Save limits"),
                            "check",
                            true,
                        )
                        .clicked()
                        {
                            app.send(Cmd::UpdateOptions(
                                det.summary.id.clone(),
                                UpdateTorrentOptions {
                                    sequential: Some(app.limit_seq_draft),
                                    super_seeding: Some(app.limit_super_draft),
                                    max_download_kbps: app.limit_dl_draft.trim().parse().ok(),
                                    max_upload_kbps: app.limit_ul_draft.trim().parse().ok(),
                                    ratio_limit: app.limit_ratio_draft.trim().parse().ok(),
                                    seeding_time_limit_mins: app
                                        .limit_time_draft
                                        .trim()
                                        .parse()
                                        .ok(),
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
                            ui.label(
                                RichText::new(format!("Trackery ({})", det.trackers.len()))
                                    .font(font(13.5, true))
                                    .color(FG),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ar = ui.allocate_space(vec2(124.0, 28.0)).1;
                                if button(
                                    ui,
                                    ar,
                                    "tr-add",
                                    l.tr("Dodaj tracker", "Add tracker"),
                                    "add",
                                    false,
                                )
                                .clicked()
                                {
                                    app.popup = Some(Popup::AddTracker(TrackerModal {
                                        id: det.summary.id.clone(),
                                        url: String::new(),
                                    }));
                                }
                                let rr = ui.allocate_space(vec2(114.0, 28.0)).1;
                                if button(ui, rr, "tr-reann", "Reannounce", "refresh", false)
                                    .clicked()
                                {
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
                        ui.label(
                            RichText::new(format!(
                                "{} ({})",
                                l.tr("Peerzy", "Peers"),
                                det.peers.len()
                            ))
                            .font(font(13.5, true))
                            .color(FG),
                        );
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
