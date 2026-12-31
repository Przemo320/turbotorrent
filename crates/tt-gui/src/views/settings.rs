use super::*;
pub(super) fn labeled_field(
    ui: &mut Ui,
    id: &str,
    label: &str,
    buf: &mut String,
    width: f32,
    hint: &str,
) {
    let h = 42.0;
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let box_r = rc(r.left(), r.top() + 8.0, r.width(), 34.0);
    let pid = ui.make_persistent_id(id);
    let focused = ui.memory(|m| m.has_focus(pid));
    card(
        ui.painter(),
        box_r,
        9,
        INPUT,
        if focused { PRIMARY } else { LINE },
    );

    // Etykieta na górnej ramce (jak Flutter OutlineInputBorder z labelText).
    let lw = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(10.5, false), MUTE)
        .size()
        .x
        + 8.0;
    let lbl_bg = rc(
        box_r.left() + 8.0,
        r.top() + 1.0,
        lw.min(r.width() - 16.0),
        14.0,
    );
    ui.painter().rect_filled(lbl_bg, 3, PANEL);
    tx(
        ui.painter(),
        lbl_bg.left() + 4.0,
        lbl_bg.center().y,
        &cut(
            ui.painter(),
            label,
            (r.width() - 24.0).max(20.0),
            10.5,
            false,
        ),
        10.5,
        false,
        if focused { ACCENT_GLOW } else { MUTE },
    );

    let te = TextEdit::singleline(buf)
        .id(pid)
        .frame(false)
        .vertical_align(Align::Center)
        .margin(0.0)
        .desired_width((box_r.width() - 20.0).max(16.0))
        .text_color(FG)
        .hint_text(RichText::new(hint).color(MUTE).size(12.0))
        .font(font(12.5, false));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(box_r.shrink2(vec2(10.0, 2.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.add(te);
}

pub(super) fn section_header(ui: &mut Ui, icon: &str, title: &str) {
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        card(ui.painter(), ir, 8, ACTIVE, LINE);
        glyph(ui.painter(), ir.center(), icon, ACCENT_GLOW);
        ui.add_space(4.0);
        ui.label(RichText::new(title).font(font(14.0, true)).color(FG));
    });
}

pub(super) fn protocol_pill(ui: &mut Ui, id: &str, label: &str, val: &mut bool) {
    let text = format!("{} {label}", if *val { "✓" } else { "○" });
    let resp = ui
        .add(
            Button::new(RichText::new(text).font(font(11.8, *val)).color(if *val {
                FG
            } else {
                MUTE
            }))
            .fill(if *val { PRIMARY } else { INPUT })
            .stroke(Stroke::new(1.0_f32, if *val { ACCENT_GLOW } else { LINE }))
            .corner_radius(10)
            .min_size(vec2(0.0, 29.0)),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let _ = id;
    if resp.clicked() {
        *val = !*val;
    }
}

pub(super) fn settings_card(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(14)
        .inner_margin(vec2(18.0, 14.0))
        .show(ui, |ui| {
            ui.set_width((width - 36.0).max(220.0));
            body(ui);
        });
}

pub(super) fn render_settings(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;

    // Pasek nagłówka Ustawień (jak na zrzutach: "<- Ustawienia" po lewej, "Zapisz ustawienia" po prawej)
    let avail = ui.available_width();
    let max_w = avail.min(1060.0);
    let side_pad = ((avail - max_w) * 0.5).max(0.0);

    ui.horizontal(|ui| {
        if side_pad > 0.0 {
            ui.add_space(side_pad);
        }
        let header_w = (max_w - 10.0).max(280.0);
        ui.allocate_ui_with_layout(
            vec2(header_w, 36.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                let br = ui.allocate_space(vec2(32.0, 32.0)).1;
                if toolbar_icon_btn(
                    ui,
                    br,
                    "cfg-back",
                    "back",
                    l.tr("Wróć do transferów", "Back to transfers"),
                    false,
                    false,
                ) {
                    app.open_screen(Screen::Transfers);
                    return;
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(l.tr("Ustawienia", "Settings"))
                        .font(font(17.5, true))
                        .color(FG),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sr = ui.allocate_space(vec2(168.0, 34.0)).1;
                    if button(
                        ui,
                        sr,
                        "cfg-save-top",
                        l.tr("Zapisz ustawienia", "Save settings"),
                        "check",
                        true,
                    )
                    .clicked()
                    {
                        app.commit_cfg_buffers();
                        app.send(Cmd::UpdateConfig(app.config_draft.clone()));
                    }
                });
            },
        );
    });
    ui.add_space(6.0);

    ScrollArea::vertical()
        .id_salt("tt-settings-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let w = (max_w - 10.0).max(260.0);
            let inner_w = (w - 38.0).max(220.0);

            let wrap_row = |ui: &mut Ui, content: &mut dyn FnMut(&mut Ui)| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                    content(ui);
                });
            };

            let centered = |ui: &mut Ui, body: &mut dyn FnMut(&mut Ui)| {
                ui.horizontal(|ui| {
                    if side_pad > 0.0 {
                        ui.add_space(side_pad);
                    }
                    ui.vertical(|ui| body(ui));
                });
            };

            centered(ui, &mut |ui| {
                // 1. Język interfejsu
                settings_card(ui, w, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(l.tr("Język interfejsu", "Interface language"))
                                .font(font(13.5, true))
                                .color(FG),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let en = ui
                                .add(
                                    Button::new(
                                        RichText::new(if app.lang == Lang::En {
                                            "✓ English"
                                        } else {
                                            "English"
                                        })
                                        .font(font(12.0, app.lang == Lang::En))
                                        .color(if app.lang == Lang::En { FG } else { MUTE }),
                                    )
                                    .fill(if app.lang == Lang::En { ACTIVE } else { INPUT })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if app.lang == Lang::En {
                                            ACCENT_GLOW
                                        } else {
                                            LINE
                                        },
                                    ))
                                    .corner_radius(10)
                                    .min_size(vec2(88.0, 29.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if en.clicked() {
                                app.lang = Lang::En;
                            }
                            let pl = ui
                                .add(
                                    Button::new(
                                        RichText::new(if app.lang == Lang::Pl {
                                            "✓ Polski"
                                        } else {
                                            "Polski"
                                        })
                                        .font(font(12.0, app.lang == Lang::Pl))
                                        .color(if app.lang == Lang::Pl { FG } else { MUTE }),
                                    )
                                    .fill(if app.lang == Lang::Pl { ACTIVE } else { INPUT })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if app.lang == Lang::Pl {
                                            ACCENT_GLOW
                                        } else {
                                            LINE
                                        },
                                    ))
                                    .corner_radius(10)
                                    .min_size(vec2(88.0, 29.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if pl.clicked() {
                                app.lang = Lang::Pl;
                            }
                        });
                    });
                });

                ui.add_space(10.0);

                // 2. Limity połączeń i prędkości + Harmonogram
                settings_card(ui, w, |ui| {
                    section_header(
                        ui,
                        "logs",
                        l.tr("Limity połączeń i prędkości", "Connection & speed limits"),
                    );
                    ui.add_space(8.0);
                    let cols = if inner_w >= 960.0 {
                        6
                    } else if inner_w >= 620.0 {
                        3
                    } else {
                        2
                    };
                    let gap = 10.0;
                    let fw = ((inner_w - (cols - 1) as f32 * gap) / cols as f32)
                        .floor()
                        .max(115.0);
                    let lim_items: [(&str, &str, &str); 6] = [
                        (
                            "cfg-dl",
                            l.tr("Maks. pobieranie (KB/s)", "Max download (KB/s)"),
                            "0",
                        ),
                        (
                            "cfg-ul",
                            l.tr("Maks. wysyłanie (KB/s)", "Max upload (KB/s)"),
                            "0",
                        ),
                        (
                            "cfg-peers",
                            l.tr("Maks. peerów / torrent", "Max peers / torrent"),
                            "800",
                        ),
                        (
                            "cfg-adl",
                            l.tr("Kolejka: pobrania", "Queue: active DL"),
                            "5",
                        ),
                        (
                            "cfg-aul",
                            l.tr("Kolejka: seedy", "Queue: active seeds"),
                            "5",
                        ),
                        ("cfg-ram", l.tr("Bufor RAM (MB)", "Write cache (MB)"), "128"),
                    ];
                    for chunk in lim_items.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &(fid, lbl, hint) in chunk {
                                let buf = match fid {
                                    "cfg-dl" => &mut app.cfg_dl,
                                    "cfg-ul" => &mut app.cfg_ul,
                                    "cfg-peers" => &mut app.cfg_max_peers,
                                    "cfg-adl" => &mut app.cfg_act_dl,
                                    "cfg-aul" => &mut app.cfg_act_ul,
                                    _ => &mut app.cfg_cache,
                                };
                                labeled_field(ui, fid, lbl, buf, fw, hint);
                            }
                        });
                        ui.add_space(4.0);
                    }

                    ui.add_space(8.0);
                    draw_toggle(
                        ui,
                        l.tr("Harmonogram prędkości", "Speed scheduler"),
                        &mut app.config_draft.scheduler_enabled,
                    );
                    ui.add_space(4.0);
                    let scols = if inner_w >= 620.0 { 4 } else { 2 };
                    let sfw = ((inner_w - (scols - 1) as f32 * gap) / scols as f32)
                        .floor()
                        .max(115.0);
                    let sch_items: [(&str, &str, &str); 4] = [
                        ("cfg-ss", l.tr("Od godz. (0-23)", "Start hour (0-23)"), "8"),
                        ("cfg-se", l.tr("Do godz. (0-23)", "End hour (0-23)"), "22"),
                        (
                            "cfg-sdl",
                            l.tr("Limit DL w harmonogramie", "Sched. DL (KB/s)"),
                            "0",
                        ),
                        (
                            "cfg-sul",
                            l.tr("Limit UL w harmonogramie", "Sched. UL (KB/s)"),
                            "0",
                        ),
                    ];
                    for chunk in sch_items.chunks(scols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &(fid, lbl, hint) in chunk {
                                let buf = match fid {
                                    "cfg-ss" => &mut app.cfg_sched_start,
                                    "cfg-se" => &mut app.cfg_sched_end,
                                    "cfg-sdl" => &mut app.cfg_sched_dl,
                                    _ => &mut app.cfg_sched_ul,
                                };
                                labeled_field(ui, fid, lbl, buf, sfw, hint);
                            }
                        });
                        ui.add_space(4.0);
                    }
                });

                ui.add_space(10.0);

                // 3. Foldery i kategorie
                settings_card(ui, w, |ui| {
                    section_header(
                        ui,
                        "folder",
                        l.tr("Foldery i kategorie", "Folders & categories"),
                    );
                    ui.add_space(8.0);
                    let path_w = (inner_w - 98.0).max(160.0);
                    ui.horizontal(|ui| {
                        labeled_field(
                            ui,
                            "cfg-ddir",
                            l.tr("Domyślny folder pobierania", "Default download folder"),
                            &mut app.config_draft.download_dir,
                            path_w,
                            "",
                        );
                        ui.add_space(2.0);
                        let br = ui.allocate_space(vec2(86.0, 34.0)).1;
                        if button(ui, br, "cfg-pick-dl", l.tr("Wybierz", "Browse"), "", false)
                            .clicked()
                        {
                            if let Some(d) =
                                pick_folder(l.tr("Folder pobierania", "Download folder"))
                            {
                                app.config_draft.download_dir = d;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        labeled_field(
                            ui,
                            "cfg-idir",
                            l.tr(
                                "Folder tymczasowy (pobierane)",
                                "Temporary folder (incomplete)",
                            ),
                            &mut app.config_draft.incomplete_dir,
                            path_w,
                            l.tr("Opcjonalnie", "Optional"),
                        );
                        ui.add_space(2.0);
                        let br = ui.allocate_space(vec2(86.0, 34.0)).1;
                        if button(ui, br, "cfg-pick-inc", l.tr("Wybierz", "Browse"), "", false)
                            .clicked()
                        {
                            if let Some(d) =
                                pick_folder(l.tr("Folder tymczasowy", "Incomplete folder"))
                            {
                                app.config_draft.incomplete_dir = d;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    let mut rm = None;
                    wrap_row(ui, &mut |ui| {
                        for (i, c) in app.categories.iter().enumerate() {
                            Frame::new()
                                .fill(INPUT)
                                .stroke(Stroke::new(1.0_f32, LINE))
                                .corner_radius(9)
                                .inner_margin(vec2(10.0, 5.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let swatch_col =
                                            parse_hex_color(&c.color_hex).unwrap_or(PRIMARY);
                                        let (sr, _) = ui
                                            .allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                                        ui.painter().circle_filled(sr.center(), 4.5, swatch_col);
                                        ui.label(RichText::new(&c.name).size(12.0).color(FG));
                                        if ui.small_button("×").clicked() {
                                            rm = Some(i);
                                        }
                                    });
                                });
                        }
                    });
                    if let Some(i) = rm {
                        app.categories.remove(i);
                        app.send(Cmd::UpdateCategories(app.categories.clone()));
                    }

                    ui.add_space(6.0);
                    wrap_row(ui, &mut |ui| {
                        labeled_field(
                            ui,
                            "cat-name",
                            l.tr("Nowa kategoria", "New category"),
                            &mut app.new_cat_name,
                            160.0,
                            "",
                        );
                        labeled_field(
                            ui,
                            "cat-dir",
                            l.tr("Osobny folder kategorii", "Category folder"),
                            &mut app.new_cat_dir,
                            220.0,
                            "",
                        );
                        ui.horizontal(|ui| {
                            ui.add_space(2.0);
                            for hex in ["#2F6BFF", "#34D399", "#FBBF24", "#F472B6", "#A78BFA"] {
                                let c = parse_hex_color(hex).unwrap_or(PRIMARY);
                                let sel = app.new_cat_color.eq_ignore_ascii_case(hex);
                                let (sr, resp) =
                                    ui.allocate_exact_size(vec2(22.0, 34.0), Sense::click());
                                ui.painter().circle_filled(sr.center(), 8.0, c);
                                if sel || resp.hovered() {
                                    ui.painter().circle_stroke(
                                        sr.center(),
                                        10.0,
                                        Stroke::new(1.5_f32, FG),
                                    );
                                }
                                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    app.new_cat_color = hex.to_string();
                                }
                            }
                            ui.add_space(4.0);
                            let ar = ui.allocate_space(vec2(128.0, 34.0)).1;
                            if button(
                                ui,
                                ar,
                                "cat-add",
                                l.tr("Dodaj kategorię", "Add category"),
                                "",
                                false,
                            )
                            .clicked()
                                && !app.new_cat_name.trim().is_empty()
                            {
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
                });

                ui.add_space(10.0);

                // 4. Sieć, VPN i protokoły
                settings_card(ui, w, |ui| {
                    section_header(
                        ui,
                        "recheck",
                        l.tr("Sieć, VPN i protokoły", "Network, VPN & protocols"),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        labeled_field(
                            ui,
                            "cfg-port",
                            "Port TCP/UDP",
                            &mut app.cfg_port,
                            128.0,
                            "51413",
                        );
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(l.tr(
                                    "Wiąż z interfejsem (blokada VPN)",
                                    "Bind interface (VPN kill-switch)",
                                ))
                                .size(10.5)
                                .color(MUTE),
                            );
                            ComboBox::from_id_salt("cfg-if")
                                .width((inner_w - 220.0).clamp(180.0, 560.0))
                                .selected_text(if app.config_draft.bind_interface.is_empty() {
                                    l.tr("Dowolny (bez blokady VPN)", "Any (no VPN kill-switch)")
                                } else {
                                    &app.config_draft.bind_interface
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut app.config_draft.bind_interface,
                                        String::new(),
                                        l.tr(
                                            "Dowolny (bez blokady VPN)",
                                            "Any (no VPN kill-switch)",
                                        ),
                                    );
                                    for iface in &app.interfaces {
                                        ui.selectable_value(
                                            &mut app.config_draft.bind_interface,
                                            iface.ip.clone(),
                                            format!("{} ({})", iface.name, iface.ip),
                                        );
                                    }
                                });
                        });
                        let rr = ui.allocate_space(vec2(32.0, 32.0)).1;
                        if toolbar_icon_btn(
                            ui,
                            rr,
                            "cfg-if-ref",
                            "refresh",
                            l.tr("Odśwież listę interfejsów", "Refresh interfaces"),
                            false,
                            false,
                        ) {
                            app.send(Cmd::ListInterfaces);
                        }
                    });

                    ui.add_space(6.0);
                    draw_toggle(
                        ui,
                        l.tr("Tylko szyfrowane połączenia", "Encrypted connections only"),
                        &mut app.config_draft.require_encryption,
                    );
                    draw_toggle(
                        ui,
                        l.tr(
                            "Automatyczne publiczne trackery",
                            "Automatic public trackers",
                        ),
                        &mut app.config_draft.enable_public_trackers,
                    );
                    draw_toggle(
                        ui,
                        l.tr("Prealokacja plików na dysku", "Preallocate files on disk"),
                        &mut app.config_draft.preallocate_files,
                    );
                    draw_toggle(
                        ui,
                        l.tr(
                            "Ogranicz transfer przy pełnym ekranie",
                            "Limit bandwidth in fullscreen",
                        ),
                        &mut app.config_draft.gaming_mode,
                    );
                    ui.horizontal(|ui| {
                        ui.label(l.tr("Rezerwa dysku (MiB)", "Disk reserve (MiB)"));
                        ui.add(
                            DragValue::new(&mut app.config_draft.reserve_mib).range(0..=1048576),
                        );
                    });
                    ui.label(l.tr(
                        "Folder .torrent • pusty wyłącza import",
                        "Watch folder • blank disables import",
                    ));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut app.config_draft.watch_folder);
                        if ui.button("…").clicked() {
                            if let Some(d) = pick_folder("Torrent") {
                                app.config_draft.watch_folder = d
                            }
                        }
                    });
                    draw_toggle(
                        ui,
                        l.tr("Przenoś do przetworzonych", "Archive processed files"),
                        &mut app.config_draft.watch_archive,
                    );
                    ui.label(l.tr(
                        "Po zakończeniu • rozszerzenia i folder",
                        "On completion • extensions and folder",
                    ));
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut app.config_draft.sort_extension)
                                .hint_text("mp4,mkv")
                                .desired_width(95.),
                        );
                        ui.text_edit_singleline(&mut app.config_draft.sort_destination);
                        if ui.button("…").clicked() {
                            if let Some(d) = pick_folder("Folder") {
                                app.config_draft.sort_destination = d
                            }
                        }
                    });

                    ui.add_space(6.0);
                    wrap_row(ui, &mut |ui| {
                        protocol_pill(
                            ui,
                            "p-dht",
                            "DHT (BEP 5/32)",
                            &mut app.config_draft.enable_dht,
                        );
                        protocol_pill(ui, "p-pex", "PEX", &mut app.config_draft.enable_pex);
                        protocol_pill(
                            ui,
                            "p-utp",
                            "uTP (LEDBAT)",
                            &mut app.config_draft.enable_utp,
                        );
                        protocol_pill(
                            ui,
                            "p-ws",
                            "WebSeeds",
                            &mut app.config_draft.enable_webseeds,
                        );
                        protocol_pill(ui, "p-lpd", "LPD", &mut app.config_draft.enable_lpd);
                        protocol_pill(
                            ui,
                            "p-upnp",
                            "UPnP / NAT-PMP",
                            &mut app.config_draft.enable_upnp,
                        );
                        protocol_pill(ui, "p-mse", "MSE / PE", &mut app.config_draft.enable_mse);
                    });

                    ui.add_space(8.0);
                    draw_toggle(
                        ui,
                        l.tr("Filtr IP", "IP Filter"),
                        &mut app.config_draft.enable_ip_filter,
                    );
                    ui.add(
                        TextEdit::multiline(&mut app.config_draft.ip_blocklist_text)
                            .desired_rows(2)
                            .desired_width(inner_w)
                            .hint_text(l.tr(
                                "Lista blokowanych adresów / zakresów (np. 1.2.3.4 lub 10.0.0.0/8)",
                                "Blocked IPs / ranges (e.g. 1.2.3.4 or 10.0.0.0/8)",
                            )),
                    );
                });

                ui.add_space(10.0);

                // 5. System Windows i aktualizacje (GitHub Releases)
                settings_card(ui, w, |ui| {
                    section_header(
                        ui,
                        "download",
                        l.tr("System Windows i aktualizacje", "Windows & updates"),
                    );
                    ui.add_space(6.0);
                    if draw_toggle(
                        ui,
                        l.tr("Uruchamiaj z systemem Windows", "Start with Windows"),
                        &mut app.cfg_autostart,
                    ) {
                        crate::win_chrome::set_autostart_enabled(app.cfg_autostart);
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(l.tr(
                                "Po zakończeniu wszystkich pobierań:",
                                "When all downloads finish:",
                            ))
                            .size(12.5)
                            .color(TEXT),
                        );
                        ComboBox::from_id_salt("cfg-on-done")
                            .width(210.0)
                            .selected_text(match app.config_draft.on_complete_action.as_str() {
                                "quit" => l.tr("Zamknij aplikację", "Exit app"),
                                "sleep" => l.tr("Uśpij komputer", "Sleep PC"),
                                "shutdown" => l.tr("Wyłącz komputer", "Shutdown PC"),
                                _ => l.tr("Nic nie rób", "Do nothing"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut app.config_draft.on_complete_action,
                                    "none".into(),
                                    l.tr("Nic nie rób", "Do nothing"),
                                );
                                ui.selectable_value(
                                    &mut app.config_draft.on_complete_action,
                                    "quit".into(),
                                    l.tr("Zamknij aplikację", "Exit app"),
                                );
                                ui.selectable_value(
                                    &mut app.config_draft.on_complete_action,
                                    "sleep".into(),
                                    l.tr("Uśpij komputer", "Sleep PC"),
                                );
                                ui.selectable_value(
                                    &mut app.config_draft.on_complete_action,
                                    "shutdown".into(),
                                    l.tr("Wyłącz komputer", "Shutdown PC"),
                                );
                            });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        labeled_field(
                            ui,
                            "cfg-upd-url",
                            l.tr(
                                "URL sprawdzania aktualizacji (domyślnie GitHub Releases)",
                                "Update check URL (defaults to GitHub Releases)",
                            ),
                            &mut app.config_draft.update_check_url,
                            (inner_w - 178.0).max(160.0),
                            "https://api.github.com/repos/Przemo320/turbotorrent/releases/latest",
                        );
                        ui.add_space(2.0);
                        let ur = ui.allocate_space(vec2(164.0, 34.0)).1;
                        if button(
                            ui,
                            ur,
                            "cfg-check-upd",
                            l.tr("Sprawdź aktualizacje", "Check updates"),
                            "refresh",
                            false,
                        )
                        .clicked()
                        {
                            app.send(Cmd::CheckUpdate(
                                app.config_draft.update_check_url.clone(),
                                false,
                            ));
                        }
                    });
                });

                ui.add_space(16.0);
            });
        });
}

pub(super) fn parse_hex_color(hex: &str) -> Option<Color32> {
    let s = hex.trim().trim_start_matches('#');
    if !s.is_ascii() || s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}
