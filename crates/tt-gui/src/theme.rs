use eframe::egui::*;
use tt_engine::TorrentState;

pub const APP_VERSION: &str = env!("TT_APP_VERSION");

// Czysta czerń #000000 + paleta akcentów TurboTorrent (spójna z instalatorem i Kadr).
pub const BG: Color32 = col(0x000000);
pub const PANEL: Color32 = col(0x0B1528);
pub const TILE: Color32 = col(0x0F1B33);
pub const ACTIVE: Color32 = col(0x15294F);
pub const HOVER: Color32 = col(0x19315C);
pub const INPUT: Color32 = col(0x000000);
pub const LINE: Color32 = col(0x1E3563);
pub const BUBBLE: Color32 = col(0x16326B);
pub const CURTAIN: Color32 = col(0x1B3B75);

pub const PRIMARY: Color32 = col(0x2F6BFF);
pub const PRIMARY_HOVER: Color32 = col(0x4A80FF);
pub const ACCENT_GLOW: Color32 = col(0x5C93FF);
pub const GREEN: Color32 = col(0x69F0AE);
pub const AMBER: Color32 = col(0xFFD740);
pub const RED: Color32 = col(0xFF5252);
pub const CLOSE_RED: Color32 = col(0xD93848);

pub const FG: Color32 = col(0xFFFFFF);
pub const TEXT: Color32 = col(0xDCE5F5);
pub const MUTE: Color32 = col(0x8DA2C8);

pub const WIN_BAR_H: f32 = 46.0;
pub const STATUS_H: f32 = 36.0;

pub const FONT_REG: &[u8] = include_bytes!("../../../fonts/Inter_400Regular.ttf");
pub const FONT_BOLD: &[u8] = include_bytes!("../../../fonts/Inter_700Bold.ttf");
pub const ICON_PNG: &[u8] = include_bytes!("../../../assets/turbotorrent_icon.png");

pub const fn col(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

pub fn rc(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

pub fn font(size: f32, bold: bool) -> FontId {
    if bold {
        FontId::new(size, FontFamily::Name("Bold".into()))
    } else {
        FontId::proportional(size)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Pl,
    En,
}

impl Lang {
    pub fn tr<'a>(self, pl: &'a str, en: &'a str) -> &'a str {
        match self {
            Lang::Pl => pl,
            Lang::En => en,
        }
    }
}

pub fn setup(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, data) in [("inter", FONT_REG), ("bold", FONT_BOLD)] {
        f.font_data
            .insert(name.into(), FontData::from_static(data).into());
    }
    f.families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "inter".into());
    let mut bold = f.families[&FontFamily::Proportional].clone();
    bold.insert(0, "bold".into());
    f.families.insert(FontFamily::Name("Bold".into()), bold);
    ctx.set_fonts(f);

    let mut s = Style::default();
    s.visuals = Visuals::dark();
    s.visuals.panel_fill = BG;
    s.visuals.window_fill = PANEL;
    s.visuals.window_stroke = Stroke::new(1.0_f32, LINE);
    s.visuals.extreme_bg_color = INPUT;
    s.visuals.selection.bg_fill = col(0x1F4690);
    s.visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_GLOW);
    s.visuals.widgets.noninteractive.bg_fill = PANEL;
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    s.visuals.widgets.inactive.bg_fill = TILE;
    s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    s.visuals.widgets.hovered.bg_fill = HOVER;
    s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    s.visuals.widgets.active.bg_fill = ACTIVE;
    s.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ACCENT_GLOW);
    s.visuals.override_text_color = Some(TEXT);
    s.spacing.item_spacing = vec2(8.0, 8.0);
    s.spacing.scroll = style::ScrollStyle::thin();
    s.text_styles.insert(TextStyle::Body, font(13.5, false));
    s.text_styles.insert(TextStyle::Button, font(13.0, true));
    ctx.set_style(s);
}

pub fn load_icon_rgba(size: u32) -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(ICON_PNG)
        .expect("Nieprawidłowa ikona turbotorrent_icon.png")
        .into_rgba8();
    let resized = image::imageops::resize(&img, size, size, image::imageops::FilterType::Lanczos3);
    (resized.into_raw(), size, size)
}

pub fn load_icon_texture(ctx: &Context) -> TextureHandle {
    let (raw, w, h) = load_icon_rgba(96);
    let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &raw);
    ctx.load_texture("tt-logo", img, TextureOptions::LINEAR)
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut idx = 0;
    while v >= 1024.0 && idx < UNITS.len() - 1 {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.1} {}", UNITS[idx])
    } else {
        format!("{v:.2} {}", UNITS[idx])
    }
}

pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        return "0.00 MB/s".into();
    }
    let mb = bps as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{mb:.2} MB/s")
    } else {
        let kb = bps as f64 / 1024.0;
        format!("{kb:.1} KB/s")
    }
}

pub fn format_eta(seconds: Option<u64>, lang: Lang) -> String {
    let Some(s) = seconds else {
        return "∞".into();
    };
    if s == 0 {
        return lang.tr("Gotowe", "Done").into();
    }
    if s >= 86400 * 7 {
        return "> 7d".into();
    }
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {sec:02}s")
    } else {
        format!("{sec}s")
    }
}

pub fn state_color(st: TorrentState) -> Color32 {
    match st {
        TorrentState::Downloading | TorrentState::FetchingMetadata | TorrentState::Checking => {
            ACCENT_GLOW
        }
        TorrentState::Seeding => GREEN,
        TorrentState::Paused => AMBER,
        TorrentState::Queued => col(0x7FA6FF),
        TorrentState::Error => RED,
    }
}

pub fn state_label(st: TorrentState, lang: Lang) -> &'static str {
    match st {
        TorrentState::Checking => lang.tr("Sprawdzanie", "Checking"),
        TorrentState::FetchingMetadata => lang.tr("Metadane", "Metadata"),
        TorrentState::Downloading => lang.tr("Pobieranie", "Downloading"),
        TorrentState::Seeding => lang.tr("Udostępnianie", "Seeding"),
        TorrentState::Paused => lang.tr("Wstrzymano", "Paused"),
        TorrentState::Queued => lang.tr("W kolejce", "Queued"),
        TorrentState::Error => lang.tr("Błąd", "Error"),
    }
}

pub fn card(p: &Painter, r: Rect, rad: u8, bg: Color32, border: Color32) {
    p.rect(r, rad, bg, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

pub fn hr(p: &Painter, x: f32, y: f32, w: f32) {
    p.line_segment([pos2(x, y), pos2(x + w, y)], Stroke::new(1.0_f32, LINE));
}

pub fn tx(p: &Painter, x: f32, y: f32, s: &str, sz: f32, bold: bool, c: Color32) {
    p.text(pos2(x, y), Align2::LEFT_CENTER, s, font(sz, bold), c);
}

pub fn center_tx(p: &Painter, pt: Pos2, s: &str, sz: f32, bold: bool, c: Color32) {
    p.text(pt, Align2::CENTER_CENTER, s, font(sz, bold), c);
}

pub fn right_tx(p: &Painter, x: f32, y: f32, s: &str, sz: f32, bold: bool, c: Color32) {
    p.text(pos2(x, y), Align2::RIGHT_CENTER, s, font(sz, bold), c);
}

pub fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

pub fn cut(p: &Painter, s: &str, max_w: f32, sz: f32, bold: bool) -> String {
    let fid = font(sz, bold);
    if p.layout_no_wrap(s.to_owned(), fid.clone(), FG).size().x <= max_w {
        return s.to_owned();
    }
    let mut out = s.chars().take(120).collect::<String>();
    while !out.is_empty()
        && p.layout_no_wrap(format!("{out}…"), fid.clone(), FG)
            .size()
            .x
            > max_w
    {
        out.pop();
    }
    format!("{out}…")
}

/// Dekoracyjne bąbelki w tle (identyczne geometrycznie z `BackgroundBubbles` w wersji Flutter).
pub fn draw_bubbles(p: &Painter, full: Rect) {
    let cw = full.width();
    let size = (cw * 0.30).clamp(260.0, 460.0);
    let r = size * 0.5;
    let clip = rc(full.left(), full.bottom() - size * 0.35, cw, size * 0.35);
    let cp = p.with_clip_rect(clip);
    let row1_y = full.bottom() + size * 0.77 - r;
    let row2_y = full.bottom() + size * 0.83 - r;
    for cx in [
        full.left() + cw * 0.02 + size * 0.15,
        full.left() + cw * 0.24,
        full.left() + cw * 0.50,
        full.left() + cw * 0.76,
        full.left() + cw * 0.98 - size * 0.15,
    ] {
        cp.circle_filled(pos2(cx, row1_y), r, BUBBLE);
    }
    for cx in [
        full.left() + cw * 0.14,
        full.left() + cw * 0.37,
        full.left() + cw * 0.63,
        full.left() + cw * 0.86,
    ] {
        cp.circle_filled(pos2(cx, row2_y), r, BUBBLE);
    }
}

pub fn glyph(p: &Painter, at: Pos2, name: &str, c: Color32) {
    let pt = |x: f32, y: f32| at + vec2(x, y);
    let line = |pts: &[(f32, f32)], w: f32| {
        p.add(Shape::line(
            pts.iter().map(|&(x, y)| pt(x, y)).collect(),
            Stroke::new(w, c),
        ));
    };
    let boxx = |x: f32, y: f32, w: f32, h: f32, r: u8| {
        p.rect_stroke(
            rc(at.x + x, at.y + y, w, h),
            r,
            Stroke::new(1.5_f32, c),
            StrokeKind::Middle,
        );
    };
    match name {
        "add" => {
            line(&[(-6.0, 0.0), (6.0, 0.0)], 1.8);
            line(&[(0.0, -6.0), (0.0, 6.0)], 1.8);
        }
        "create" => {
            boxx(-5.5, -7.0, 11.0, 14.0, 2);
            line(&[(-2.5, 0.0), (2.5, 0.0)], 1.4);
            line(&[(0.0, -2.5), (0.0, 2.5)], 1.4);
        }
        "search" => {
            p.circle_stroke(pt(-1.5, -1.5), 4.8, Stroke::new(1.6_f32, c));
            line(&[(2.1, 2.1), (6.5, 6.5)], 1.8);
        }
        "rss" => {
            p.circle_filled(pt(-5.0, 5.0), 1.6, c);
            line(&[(-5.0, 0.5), (-2.0, 1.5), (-0.5, 5.0)], 1.5);
            line(&[(-5.0, -4.5), (-0.5, -3.5), (3.5, 0.5), (4.5, 5.0)], 1.5);
        }
        "logs" => {
            line(
                &[
                    (-7.0, 1.0),
                    (-4.0, 1.0),
                    (-2.0, -4.5),
                    (1.0, 5.0),
                    (3.5, 0.0),
                    (7.0, 0.0),
                ],
                1.6,
            );
        }
        "settings" => {
            line(&[(-6.5, -3.5), (6.5, -3.5)], 1.5);
            line(&[(-6.5, 3.5), (6.5, 3.5)], 1.5);
            p.circle_filled(pt(-2.5, -3.5), 2.3, c);
            p.circle_filled(pt(2.5, 3.5), 2.3, c);
        }
        "bolt" => {
            line(
                &[
                    (1.5, -7.0),
                    (-4.5, 0.5),
                    (0.5, 0.5),
                    (-1.5, 7.0),
                    (4.5, -0.5),
                    (-0.5, -0.5),
                ],
                1.6,
            );
        }
        "eco" => {
            boxx(-5.0, -5.0, 10.0, 10.0, 5);
            line(&[(-3.5, 4.5), (3.5, -2.5)], 1.4);
        }
        "pause" => {
            p.rect_filled(rc(at.x - 4.5, at.y - 5.5, 3.2, 11.0), 1, c);
            p.rect_filled(rc(at.x + 1.3, at.y - 5.5, 3.2, 11.0), 1, c);
        }
        "play" => {
            p.add(Shape::convex_polygon(
                vec![pt(-3.5, -6.0), pt(5.5, 0.0), pt(-3.5, 6.0)],
                c,
                Stroke::NONE,
            ));
        }
        "folder" => {
            line(
                &[
                    (-7.0, 5.0),
                    (-7.0, -5.0),
                    (-1.5, -5.0),
                    (0.5, -3.0),
                    (6.5, -3.0),
                    (6.5, -0.5),
                ],
                1.45,
            );
            line(
                &[
                    (-7.0, 5.0),
                    (-4.5, -0.5),
                    (7.5, -0.5),
                    (5.0, 5.0),
                    (-7.0, 5.0),
                ],
                1.45,
            );
        }
        "trash" => {
            boxx(-4.5, -3.5, 9.0, 10.0, 2);
            line(&[(-6.5, -3.5), (6.5, -3.5)], 1.5);
            line(&[(-2.5, -6.0), (2.5, -6.0)], 1.5);
        }
        "recheck" => {
            p.circle_stroke(pt(0.0, 0.0), 5.6, Stroke::new(1.5_f32, c));
            line(&[(-2.5, 0.2), (-0.5, 2.3), (3.2, -2.0)], 1.5);
        }
        "back" => line(&[(2.5, -5.5), (-3.0, 0.0), (2.5, 5.5)], 1.8),
        "close" => {
            line(&[(-4.0, -4.0), (4.0, 4.0)], 1.6);
            line(&[(4.0, -4.0), (-4.0, 4.0)], 1.6);
        }
        "check" => line(&[(-4.5, 0.0), (-1.0, 3.5), (5.0, -4.0)], 1.8),
        "refresh" => {
            line(
                &[
                    (-5.0, -1.0),
                    (-3.5, -4.8),
                    (1.0, -5.5),
                    (4.8, -3.0),
                    (5.2, 1.5),
                    (2.5, 5.0),
                    (-2.0, 5.2),
                ],
                1.5,
            );
            line(&[(2.2, -6.5), (5.0, -2.8), (1.2, -2.2)], 1.4);
        }
        "download" => {
            line(&[(0.0, -6.5), (0.0, 3.5)], 1.7);
            line(&[(-4.0, -0.5), (0.0, 3.8), (4.0, -0.5)], 1.7);
            line(&[(-6.0, 6.2), (6.0, 6.2)], 1.6);
        }
        "info" => {
            p.circle_stroke(pt(0.0, 0.0), 6.2, Stroke::new(1.5_f32, c));
            p.circle_filled(pt(0.0, -2.8), 1.0, c);
            line(&[(0.0, -0.5), (0.0, 3.5)], 1.6);
        }
        _ => {}
    }
}

/// Górny pasek okna w stylu Kadr (ikona + TurboTorrent | sekcja + v1.0.0 + przyciski min/max/close).
pub fn window_bar(
    ui: &mut Ui,
    r: Rect,
    logo: &TextureHandle,
    section: &str,
    lang: Lang,
    update_ver: Option<&str>,
) -> bool {
    let p = ui.painter().clone();
    p.rect_filled(r, 0, BG);

    let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    let btn_w = 34.0;
    let btn_h = 28.0;
    let gap = 6.0;
    let controls_w = btn_w * 3.0 + gap * 2.0 + 18.0;
    let drag_r = rc(
        r.left(),
        r.top(),
        (r.width() - controls_w).max(0.0),
        r.height(),
    );
    let drag = ui.interact(drag_r, Id::new("tt-win-drag"), Sense::click_and_drag());
    if drag.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }

    // Ikona + nazwa + separator + sekcja + pigułka wersji (klikalna — sprawdza aktualizacje na GitHub)
    let icon_r = rc(r.left() + 18.0, r.center().y - 14.0, 28.0, 28.0);
    Image::new((logo.id(), icon_r.size()))
        .corner_radius(8)
        .paint_at(ui, icon_r);

    let brand_x = icon_r.right() + 9.0;
    tx(&p, brand_x, r.center().y, "TurboTorrent", 17.5, true, FG);
    let brand_w = p
        .layout_no_wrap("TurboTorrent".into(), font(17.5, true), FG)
        .size()
        .x;
    let div_x = brand_x + brand_w + 12.0;
    p.line_segment(
        [
            pos2(div_x, r.center().y - 10.0),
            pos2(div_x, r.center().y + 10.0),
        ],
        Stroke::new(1.0_f32, LINE),
    );
    let mut cur_x = div_x + 12.0;
    if !section.is_empty() {
        tx(&p, cur_x, r.center().y, section, 13.0, true, FG);
        let sw = p
            .layout_no_wrap(section.to_owned(), font(13.0, true), FG)
            .size()
            .x;
        cur_x += sw + 10.0;
    }
    let mut badge_clicked = false;
    let badge = format!("v{APP_VERSION}");
    let bw = p
        .layout_no_wrap(badge.clone(), font(11.5, true), MUTE)
        .size()
        .x
        + 18.0;
    let br = rc(cur_x, r.center().y - 11.0, bw, 22.0);
    let bresp = hit(ui, br, "tt-ver-badge")
        .on_hover_text(lang.tr("Sprawdź aktualizacje na GitHub", "Check updates on GitHub"));
    card(
        &p,
        br,
        9,
        if bresp.hovered() { HOVER } else { ACTIVE },
        if update_ver.is_some() || bresp.hovered() {
            ACCENT_GLOW
        } else {
            LINE
        },
    );
    center_tx(
        &p,
        br.center(),
        &badge,
        11.5,
        true,
        if update_ver.is_some() {
            ACCENT_GLOW
        } else {
            MUTE
        },
    );
    if bresp.clicked() {
        badge_clicked = true;
    }
    if let Some(new_v) = update_ver {
        let ux = br.right() + 8.0;
        let utxt = format!("{} {new_v}", lang.tr("Nowa wersja", "Update"));
        let uw = p
            .layout_no_wrap(utxt.clone(), font(11.0, true), FG)
            .size()
            .x
            + 18.0;
        let ur = rc(ux, r.center().y - 11.0, uw, 22.0);
        let uresp = hit(ui, ur, "tt-upd-badge");
        card(
            &p,
            ur,
            9,
            if uresp.hovered() {
                PRIMARY_HOVER
            } else {
                PRIMARY
            },
            ACCENT_GLOW,
        );
        center_tx(&p, ur.center(), &utxt, 11.0, true, FG);
        if uresp.clicked() {
            badge_clicked = true;
        }
    }

    // Przyciski okna
    let by = r.center().y - btn_h * 0.5;
    let bx = r.right() - 16.0 - (btn_w * 3.0 + gap * 2.0);
    let specs = [
        ("tt-min", bx, "min", lang.tr("Minimalizuj", "Minimize")),
        (
            "tt-max",
            bx + btn_w + gap,
            if maximized { "restore" } else { "max" },
            if maximized {
                lang.tr("Przywróć w dół", "Restore down")
            } else {
                lang.tr("Maksymalizuj", "Maximize")
            },
        ),
        (
            "tt-close",
            bx + (btn_w + gap) * 2.0,
            "close",
            lang.tr("Zamknij", "Close"),
        ),
    ];
    for (id, x, kind, tip) in specs {
        let ctrl_r = rc(x, by, btn_w, btn_h);
        let resp = hit(ui, ctrl_r, id).on_hover_text(tip);
        let is_close = kind == "close";
        let hovered = resp.hovered();
        let bg = if hovered {
            if is_close {
                CLOSE_RED
            } else {
                ACTIVE
            }
        } else {
            TILE
        };
        let border = if hovered {
            if is_close {
                col(0xFF5A6E)
            } else {
                PRIMARY
            }
        } else {
            LINE
        };
        let fg = if hovered { FG } else { MUTE };
        card(&p, ctrl_r, 9, bg, border);
        let c = ctrl_r.center();
        let st = Stroke::new(1.55_f32, fg);
        match kind {
            "min" => {
                p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], st);
            }
            "max" => {
                p.rect_stroke(
                    Rect::from_center_size(c, vec2(9.5, 9.5)),
                    2,
                    st,
                    StrokeKind::Middle,
                );
            }
            "restore" => {
                let back = Rect::from_center_size(c + vec2(1.4, -1.4), vec2(7.5, 7.5));
                let front = Rect::from_center_size(c + vec2(-1.2, 1.2), vec2(7.5, 7.5));
                p.rect_stroke(back, 2, st, StrokeKind::Middle);
                p.rect(front, 2, bg, st, StrokeKind::Middle);
            }
            "close" => {
                p.line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], st);
                p.line_segment([c + vec2(4.5, -4.5), c + vec2(-4.5, 4.5)], st);
            }
            _ => {}
        }
        if resp.clicked() {
            match kind {
                "min" => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                "max" | "restore" => ui
                    .ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                "close" => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                _ => {}
            }
        }
    }
    badge_clicked
}

pub fn toolbar_icon_btn(
    ui: &mut Ui,
    r: Rect,
    id: &str,
    ico: &str,
    tip: &str,
    primary: bool,
    active: bool,
) -> bool {
    let resp = hit(ui, r, id).on_hover_text(tip);
    let hovered = resp.hovered();
    let (bg, border, fg) = if primary {
        (
            if hovered { PRIMARY_HOVER } else { PRIMARY },
            if hovered { PRIMARY_HOVER } else { PRIMARY },
            FG,
        )
    } else if active {
        (ACTIVE, PRIMARY, ACCENT_GLOW)
    } else if hovered {
        (HOVER, PRIMARY, FG)
    } else {
        (TILE, LINE, MUTE)
    };
    card(ui.painter(), r, 12, bg, border);
    glyph(ui.painter(), r.center(), ico, fg);
    resp.clicked()
}

pub fn button(
    ui: &mut Ui,
    r: Rect,
    id: impl std::hash::Hash,
    label: &str,
    ico: &str,
    primary: bool,
) -> Response {
    let resp = hit(ui, r, id);
    let hovered = resp.hovered();
    let (bg, border, fg) = if primary {
        (
            if hovered { PRIMARY_HOVER } else { PRIMARY },
            if hovered { PRIMARY_HOVER } else { PRIMARY },
            FG,
        )
    } else if hovered {
        (ACTIVE, PRIMARY, FG)
    } else {
        (TILE, LINE, TEXT)
    };
    let p = ui.painter();
    card(p, r, 11, bg, border);
    let lw = p
        .layout_no_wrap(label.to_owned(), font(12.5, true), fg)
        .size()
        .x;
    let off = if ico.is_empty() || label.is_empty() {
        0.0
    } else {
        10.0
    };
    if !ico.is_empty() {
        glyph(
            p,
            r.center()
                - vec2(
                    if label.is_empty() {
                        0.0
                    } else {
                        lw * 0.5 + 3.0
                    },
                    0.0,
                ),
            ico,
            fg,
        );
    }
    if !label.is_empty() {
        center_tx(p, r.center() + vec2(off, 0.0), label, 12.5, true, fg);
    }
    resp
}

pub fn text_input(
    ui: &mut Ui,
    r: Rect,
    id: impl std::hash::Hash,
    buf: &mut String,
    hint: &str,
) -> bool {
    let id = ui.make_persistent_id(id);
    let active = ui.memory(|m| m.has_focus(id));
    card(
        ui.painter(),
        r,
        11,
        INPUT,
        if active { PRIMARY } else { LINE },
    );
    let te = TextEdit::singleline(buf)
        .id(id)
        .frame(false)
        .vertical_align(Align::Center)
        .margin(0.0)
        .desired_width((r.width() - 22.0).max(16.0))
        .text_color(FG)
        .hint_text(RichText::new(hint).color(MUTE).size(12.5))
        .font(font(13.0, false));
    ui.put(r.shrink2(vec2(11.0, 2.0)), te).changed()
}

pub fn draw_toggle(ui: &mut Ui, label: &str, val: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(TEXT).size(13.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(38.0, 21.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                *val = !*val;
                changed = true;
            }
            card(
                ui.painter(),
                r,
                12,
                if *val { PRIMARY } else { INPUT },
                if *val { ACCENT_GLOW } else { LINE },
            );
            ui.painter().circle_filled(
                r.center() + vec2(if *val { 8.5 } else { -8.5 }, 0.0),
                7.2,
                if *val { FG } else { MUTE },
            );
        });
    });
    changed
}
