use eframe::egui::*;
use tt_engine::{
    format_logs_text, AddRssFeedRequest, AddRssRuleRequest, AddTorrentRequest, BulkTorrentRequest,
    CategoryConfig, SearchProvider, SearchProviderKind, SearchQueryRequest, TorrentState,
    UpdateTorrentOptions,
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

mod transfers;
use transfers::*;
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

    let plot = rc(
        r.left() + 12.0,
        r.top() + 26.0,
        r.width() - 24.0,
        r.height() - 34.0,
    );
    let peak = hist
        .iter()
        .map(|&(d, u)| d.max(u))
        .max()
        .unwrap_or(1)
        .max(1024 * 64) as f32;

    for i in 1..3 {
        let gy = plot.top() + plot.height() * (i as f32 / 3.0);
        p.line_segment(
            [pos2(plot.left(), gy), pos2(plot.right(), gy)],
            Stroke::new(1.0_f32, col(0x132240)),
        );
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

mod details;
use details::*;
mod search_rss;
use search_rss::*;
mod settings;
use settings::*;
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
        .filter(|t| {
            matches!(
                t.state,
                TorrentState::Downloading | TorrentState::FetchingMetadata | TorrentState::Checking
            )
        })
        .count();
    let queued = app
        .torrents
        .iter()
        .filter(|t| t.state == TorrentState::Queued)
        .count();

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
        l.tr("Uruchamianie silnika…", "Starting engine…")
            .to_string()
    };
    tx(
        &p,
        r.left() + 33.0,
        r.center().y,
        &left,
        11.5,
        false,
        if app.killswitch_active { RED } else { MUTE },
    );
    right_tx(
        &p,
        r.right() - 20.0,
        r.center().y,
        &format!(
            "↓ {}   ↑ {}",
            format_speed(app.global_dl_bps),
            format_speed(app.global_ul_bps)
        ),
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
    let mut submit_install_update: Option<tt_engine::UpdateCheckResponse> = None;
    let mut submit_recheck_update = false;
    let update_busy = app.update_install.as_ref().is_some_and(|s| s.is_busy());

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
                        let mut changed = ui.add(
                            TextEdit::singleline(&mut m.magnet_or_path)
                                .hint_text(l.tr("Link magnet:? lub ścieżka .torrent", "magnet:? link or .torrent path"))
                                .desired_width(370.0),
                        ).changed();
                        if ui.button(l.tr("Plik…", "File…")).clicked() {
                            if let Some(p) = pick_file("Wybierz .torrent", "Torrent", &["torrent"]) {
                                m.magnet_or_path = p;
                                changed = true;
                            }
                        }
                        if changed {
                            app.preview_id = app.preview_id.wrapping_add(1);
                            m.preview = None;
                            m.selected_files.clear();
                            m.loading_preview = false;
                            m.error = None;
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
                    let st = app.update_install.clone();
                    let is_busy = st.as_ref().is_some_and(|s| s.is_busy());
                    ui.label(
                        RichText::new(if is_busy {
                            l.tr("Aktualizowanie TurboTorrent", "Updating TurboTorrent")
                        } else {
                            l.tr("Sprawdzanie aktualizacji", "Update check")
                        })
                        .font(font(18.0, true))
                        .color(FG),
                    );
                    ui.add_space(8.0);
                    ui.label(format!(
                        "{}: v{}  →  {}",
                        l.tr("Wersja", "Version"),
                        u.current_version,
                        u.latest_version
                    ));
                    ui.add_space(6.0);

                    if let Some(stage) = st {
                        match stage {
                            crate::backend::UpdateInstallStage::Downloading { done, total } => {
                                let frac = if total > 0 {
                                    (done as f32 / total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let txt = if total > 0 {
                                    format!(
                                        "{} {:.1} / {:.1} MB",
                                        l.tr("Pobieranie aktualizacji…", "Downloading update…"),
                                        done as f64 / 1_048_576.0,
                                        total as f64 / 1_048_576.0
                                    )
                                } else {
                                    format!(
                                        "{} {:.1} MB",
                                        l.tr("Pobieranie aktualizacji…", "Downloading update…"),
                                        done as f64 / 1_048_576.0
                                    )
                                };
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(txt);
                                });
                                ui.add_space(6.0);
                                ui.add(ProgressBar::new(frac).desired_width(500.0).fill(PRIMARY));
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(l.tr(
                                        "Po pobraniu aplikacja sama się zaktualizuje i uruchomi ponownie.",
                                        "The app will update itself and restart automatically.",
                                    ))
                                    .size(12.0)
                                    .color(MUTE),
                                );
                            }
                            crate::backend::UpdateInstallStage::Verifying => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(l.tr(
                                        "Weryfikacja sumy kontrolnej SHA-256…",
                                        "Verifying SHA-256 checksum…",
                                    ));
                                });
                                ui.add_space(6.0);
                                ui.add(ProgressBar::new(0.86).desired_width(500.0).fill(PRIMARY));
                            }
                            crate::backend::UpdateInstallStage::Extracting => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(l.tr(
                                        "Rozpakowywanie nowej wersji…",
                                        "Extracting new version…",
                                    ));
                                });
                                ui.add_space(6.0);
                                ui.add(ProgressBar::new(0.93).desired_width(500.0).fill(PRIMARY));
                            }
                            crate::backend::UpdateInstallStage::Installing => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(l.tr(
                                        "Podmienianie pliku i restart…",
                                        "Replacing binary and restarting…",
                                    ));
                                });
                                ui.add_space(6.0);
                                ui.add(ProgressBar::new(0.99).desired_width(500.0).fill(PRIMARY));
                            }
                            crate::backend::UpdateInstallStage::ReadyToRestart(_) => {
                                ui.label(
                                    RichText::new(l.tr(
                                        "Zainstalowano! Restartowanie aplikacji…",
                                        "Installed! Restarting application…",
                                    ))
                                    .color(GREEN),
                                );
                            }
                            crate::backend::UpdateInstallStage::Failed(err) => {
                                ui.label(RichText::new(err).color(RED));
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    if ui.button(l.tr("Zamknij", "Close")).clicked() {
                                        keep = false;
                                    }
                                    if ui.button(l.tr("Otwórz Releases", "Open Releases")).clicked() {
                                        crate::win_chrome::open_url(&u.download_url);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let pr = ui.allocate_space(vec2(174.0, 34.0)).1;
                                        if button(
                                            ui,
                                            pr,
                                            "upd-retry",
                                            l.tr("Spróbuj ponownie", "Try again"),
                                            "refresh",
                                            true,
                                        )
                                        .clicked()
                                        {
                                            submit_install_update = Some(u.clone());
                                        }
                                    });
                                });
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(if u.update_available {
                                if u.asset_url.is_some() {
                                    let mb = u.asset_size as f64 / 1_048_576.0;
                                    if u.asset_size > 0 {
                                        format!(
                                            "{} ({mb:.1} MB)",
                                            l.tr(
                                                "Kliknij „Aktualizuj teraz”, aby pobrać, zweryfikować SHA-256 i automatycznie zrestartować",
                                                "Click 'Update now' to download, verify SHA-256, and restart automatically",
                                            )
                                        )
                                    } else {
                                        l.tr(
                                            "Kliknij „Aktualizuj teraz”, aby pobrać i automatycznie zaktualizować aplikację.",
                                            "Click 'Update now' to download and auto-update the app.",
                                        )
                                        .to_string()
                                    }
                                } else {
                                    l.tr(
                                        "Dostępna nowa wersja (brak paczki Portable do auto-aktualizacji).",
                                        "New version available (no Portable asset for auto-update).",
                                    )
                                    .to_string()
                                }
                            } else {
                                l.tr("Masz najnowszą wersję.", "You are up to date.").to_string()
                            })
                            .color(if u.update_available { ACCENT_GLOW } else { GREEN }),
                        );
                        if !u.release_notes.is_empty() {
                            ui.add_space(6.0);
                            ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                ui.label(RichText::new(&u.release_notes).size(12.0).color(MUTE));
                            });
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui.button(l.tr("Zamknij", "Close")).clicked() {
                                keep = false;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let pr = ui.allocate_space(vec2(174.0, 34.0)).1;
                                if u.update_available && u.asset_url.is_some() {
                                    if button(
                                        ui,
                                        pr,
                                        "upd-install-now",
                                        l.tr("Aktualizuj teraz", "Update now"),
                                        "download",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        submit_install_update = Some(u.clone());
                                    }
                                } else if u.update_available && !u.download_url.is_empty() {
                                    if button(
                                        ui,
                                        pr,
                                        "upd-open-gh",
                                        l.tr("Otwórz Releases", "Open Releases"),
                                        "download",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        crate::win_chrome::open_url(&u.download_url);
                                    }
                                } else if button(
                                    ui,
                                    pr,
                                    "upd-recheck",
                                    l.tr("Sprawdź ponownie", "Check again"),
                                    "refresh",
                                    false,
                                )
                                .clicked()
                                {
                                    submit_recheck_update = true;
                                }
                            });
                        });
                    }
                }
            }
        });

    if let Some(req) = preview_add {
        app.preview_id = app.preview_id.wrapping_add(1);
        app.send(Cmd::PreviewTorrent(app.preview_id, req));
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
    if let Some(info) = submit_install_update {
        app.update_install = Some(crate::backend::UpdateInstallStage::Downloading {
            done: 0,
            total: info.asset_size,
        });
        app.send(Cmd::InstallUpdate(info));
        keep = true;
    }
    if submit_recheck_update {
        app.update_install = None;
        app.send(Cmd::CheckUpdate(app.config.update_check_url.clone(), false));
    }

    if keep && (!modal.should_close() || update_busy) {
        app.popup = Some(popup);
    } else if !update_busy {
        app.update_install = None;
    }
}
