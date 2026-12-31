use super::*;
pub(super) fn render_search(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ui.horizontal(|ui| {
        let sr = ui
            .allocate_space(vec2((ui.available_width() - 340.0).max(160.0), 36.0))
            .1;
        let changed = text_input(
            ui,
            sr,
            "sq-box",
            &mut app.search_query,
            l.tr("Czego szukasz?", "Search query…"),
        );
        let enter = changed && ui.input(|i| i.key_pressed(Key::Enter));
        let go_r = ui.allocate_space(vec2(124.0, 36.0)).1;
        if button(
            ui,
            go_r,
            "sq-go",
            if app.search_busy {
                l.tr("Szukam…", "Searching…")
            } else {
                l.tr("Szukaj", "Search")
            },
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
                    ui.label(
                        RichText::new(l.tr("Źródła wyszukiwania", "Search providers"))
                            .font(font(14.0, true))
                            .color(FG),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(l.tr("Eksportuj JSON", "Export JSON")).clicked() {
                            if let Some(path) =
                                save_file("Eksport źródeł", "providers.json", "JSON", &["json"])
                            {
                                app.send(Cmd::ExportProviders(path));
                            }
                        }
                        if ui.button(l.tr("Importuj JSON", "Import JSON")).clicked() {
                            if let Some(path) = pick_file("Import źródeł", "JSON", &["json"]) {
                                app.send(Cmd::ImportProviders(path));
                            }
                        }
                        if ui
                            .button(l.tr("Wykryj Jackett / Prowlarr", "Detect Jackett / Prowlarr"))
                            .clicked()
                        {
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
                        ui.label(
                            RichText::new(format!("{} ({:?}) — {}", p.name, p.kind, p.url))
                                .size(12.0)
                                .color(TEXT),
                        );
                        if ui.button(l.tr("Testuj", "Test")).clicked() {
                            test_prov = Some(p.clone());
                        }
                        if let Some(res) = app.provider_tests.get(&p.id) {
                            ui.label(
                                RichText::new(format!(
                                    "{} ({} ms)",
                                    if res.ok { "OK" } else { "ERR" },
                                    res.latency_ms
                                ))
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
                    ui.add(
                        TextEdit::singleline(&mut app.new_prov_name)
                            .hint_text(l.tr("Nazwa", "Name"))
                            .desired_width(120.0),
                    );
                    ui.add(
                        TextEdit::singleline(&mut app.new_prov_url)
                            .hint_text("URL")
                            .desired_width(240.0),
                    );
                    ui.add(
                        TextEdit::singleline(&mut app.new_prov_key)
                            .hint_text("API key")
                            .desired_width(120.0),
                    );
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

    ScrollArea::vertical()
        .id_salt("tt-search-scroll")
        .show(ui, |ui| {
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
                    ui.label(
                        RichText::new(format!("{}: {}", err.provider_name, err.error))
                            .size(11.5)
                            .color(RED),
                    );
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
                                    ui.label(
                                        RichText::new(&item.title).font(font(13.5, true)).color(FG),
                                    );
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
                                    if button(
                                        ui,
                                        br,
                                        ("sr-dl", &item.title),
                                        l.tr("Pobierz", "Download"),
                                        "download",
                                        true,
                                    )
                                    .clicked()
                                    {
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
                    RichText::new(l.tr(
                        "Wpisz frazę i kliknij Szukaj.",
                        "Enter a query and click Search.",
                    ))
                    .color(MUTE),
                );
            }
        });
}

pub(super) fn render_rss(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ScrollArea::vertical()
        .id_salt("tt-rss-scroll")
        .show(ui, |ui| {
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(14)
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(l.tr("Kanały RSS", "RSS feeds"))
                                .font(font(14.5, true))
                                .color(FG),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let rr = ui.allocate_space(vec2(138.0, 28.0)).1;
                            if button(
                                ui,
                                rr,
                                "rss-ref",
                                l.tr("Odśwież teraz", "Refresh now"),
                                "refresh",
                                false,
                            )
                            .clicked()
                            {
                                app.send(Cmd::RefreshRss);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut app.new_feed_name)
                                .hint_text(l.tr("Nazwa kanału", "Feed name"))
                                .desired_width(150.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut app.new_feed_url)
                                .hint_text("https://...")
                                .desired_width(340.0),
                        );
                        if ui.button(l.tr("Dodaj kanał", "Add feed")).clicked()
                            && !app.new_feed_url.trim().is_empty()
                        {
                            app.send(Cmd::AddRssFeed(AddRssFeedRequest {
                                url: app.new_feed_url.trim().into(),
                                name: (!app.new_feed_name.trim().is_empty())
                                    .then_some(app.new_feed_name.trim().into()),
                            }));
                            app.new_feed_url.clear();
                            app.new_feed_name.clear();
                        }
                    });
                    ui.add_space(8.0);
                    for feed in app.rss.feeds.clone() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} — {} ({})",
                                    feed.name,
                                    feed.url,
                                    feed.items.len()
                                ))
                                .size(12.0)
                                .color(TEXT),
                            );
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
                    ui.label(
                        RichText::new(
                            l.tr("Reguły automatycznego pobierania", "Auto-download rules"),
                        )
                        .font(font(14.5, true))
                        .color(FG),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut app.new_rule_name)
                                .hint_text(l.tr("Nazwa", "Name"))
                                .desired_width(110.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut app.new_rule_contains)
                                .hint_text(l.tr("Zawiera", "Contains"))
                                .desired_width(120.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut app.new_rule_regex)
                                .hint_text("Regex")
                                .desired_width(120.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut app.new_rule_not)
                                .hint_text(l.tr("Wyklucz", "Exclude"))
                                .desired_width(110.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut app.new_rule_cat)
                                .hint_text(l.tr("Kategoria", "Category"))
                                .desired_width(100.0),
                        );
                        if ui.button(l.tr("Dodaj regułę", "Add rule")).clicked()
                            && !app.new_rule_name.trim().is_empty()
                        {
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
                    ui.label(
                        RichText::new(l.tr("Wpisy z kanałów", "Feed items"))
                            .font(font(14.5, true))
                            .color(FG),
                    );
                    ui.add_space(6.0);
                    for feed in app.rss.feeds.clone() {
                        for item in feed.items.iter().take(40) {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("[{}] {}", feed.name, item.title))
                                        .size(12.0)
                                        .color(TEXT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !item.magnet_or_torrent.is_empty()
                                        && ui.button(l.tr("Pobierz", "Download")).clicked()
                                    {
                                        app.send(Cmd::DownloadRssItem(
                                            item.magnet_or_torrent.clone(),
                                            None,
                                        ));
                                    }
                                });
                            });
                        }
                    }
                });
        });
}

pub(super) fn render_diagnostics(app: &mut TurboApp, ui: &mut Ui) {
    let l = app.lang;
    ui.horizontal(|ui| {
        for (lbl, val) in [
            ("Port", app.listen_port.to_string()),
            ("DHT", app.dht_nodes.to_string()),
            ("NAT", app.nat_status.clone()),
            (
                l.tr("Zablok. IP", "Blocked IPs"),
                app.blocked_ips.to_string(),
            ),
            (
                l.tr("Bany peerów", "Banned peers"),
                app.banned_peers.to_string(),
            ),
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
            if button(
                ui,
                ex_r,
                "log-exp",
                l.tr("Eksportuj logi", "Export logs"),
                "folder",
                false,
            )
            .clicked()
            {
                if let Some(p) = save_file("Zapisz logi", "turbotorrent-logs.txt", "Text", &["txt"])
                {
                    match std::fs::write(&p, format_logs_text()) {
                        Ok(_) => app.notify(l.tr("Wyeksportowano logi", "Logs exported"), false),
                        Err(e) => app.notify(format!("{e}"), true),
                    }
                }
            }
            let pc_r = ui.allocate_space(vec2(120.0, 32.0)).1;
            if button(
                ui,
                pc_r,
                "log-port",
                l.tr("Sprawdź port", "Check port"),
                "refresh",
                true,
            )
            .clicked()
            {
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
        ui.add(
            TextEdit::singleline(&mut app.log_filter)
                .hint_text(l.tr("Filtruj logi…", "Filter logs…"))
                .desired_width(220.0),
        );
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
