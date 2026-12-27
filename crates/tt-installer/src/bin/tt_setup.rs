#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tt_installer::bundle::{
    extract_sfx_to_dir, extract_stub_binary, read_sfx_footer, SfxFooter,
};
use tt_installer::ui_draw::*;
use tt_installer::win_sys::*;

const WIN_W: f32 = 580.0;
const WIN_H: f32 = 540.0;
const MSG_PROGRESS: u32 = WM_APP + 1;
const MSG_DONE: u32 = WM_APP + 2;

// Interactive element IDs
const HIT_NONE: usize = 0;
const HIT_MINIMIZE: usize = 1;
const HIT_CLOSE: usize = 2;
const HIT_BROWSE: usize = 3;
const HIT_OPT_SHORTCUTS: usize = 4;
const HIT_OPT_ASSOC: usize = 5;
const HIT_OPT_AUTOSTART: usize = 6;
const HIT_PRIMARY_BTN: usize = 7;
const HIT_LAUNCH_NOW: usize = 8;
const HIT_DEL_CONFIG: usize = 9;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Ready,
    Installing,
    Done,
    UninstallReady,
    Uninstalling,
    UninstallDone,
    Error,
}

struct AppState {
    hwnd: isize,
    dpi_scale: f32,
    exe_path: PathBuf,
    footer: Option<SfxFooter>,
    stage: Stage,
    install_dir: PathBuf,
    opt_shortcuts: bool,
    opt_assoc: bool,
    opt_autostart: bool,
    opt_launch_now: bool,
    opt_delete_config: bool,
    progress: f32,
    status_text: String,
    error_text: String,
    hover_id: usize,
    titlebar_rect: GpRectF,
    hit_rects: Vec<(usize, GpRectF)>,
}

impl AppState {
    fn new(exe_path: PathBuf, footer: Option<SfxFooter>, uninstall_mode: bool) -> Self {
        let ver = footer
            .as_ref()
            .map(|f| f.version.clone())
            .unwrap_or_else(|| "1.0.0".to_string());
        let install_dir = if uninstall_mode {
            exe_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(default_install_dir)
        } else {
            default_install_dir()
        };
        Self {
            hwnd: 0,
            dpi_scale: 1.0,
            exe_path,
            footer,
            stage: if uninstall_mode {
                Stage::UninstallReady
            } else {
                Stage::Ready
            },
            install_dir,
            opt_shortcuts: true,
            opt_assoc: true,
            opt_autostart: false,
            opt_launch_now: true,
            opt_delete_config: false,
            progress: 0.0,
            status_text: format!("TurboTorrent v{ver}"),
            error_text: String::new(),
            hover_id: HIT_NONE,
            titlebar_rect: GpRectF::new(0.0, 0.0, WIN_W - 90.0, 44.0),
            hit_rects: Vec::new(),
        }
    }

    fn hit_test(&self, px_phys: f32, py_phys: f32) -> usize {
        let px = px_phys / self.dpi_scale;
        let py = py_phys / self.dpi_scale;
        for (id, r) in &self.hit_rects {
            if r.contains(px, py) {
                return *id;
            }
        }
        HIT_NONE
    }
}

#[allow(clippy::too_many_arguments)]
fn perform_install(
    exe_path: &Path,
    footer: &SfxFooter,
    install_dir: &Path,
    opt_shortcuts: bool,
    opt_assoc: bool,
    opt_autostart: bool,
    apply_registry: bool,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(), String> {
    stop_running_app_processes();
    on_progress(0.03, "Rozpakowywanie plików aplikacji...");

    extract_sfx_to_dir(exe_path, footer, install_dir, |prog| {
        let frac = if prog.bytes_total > 0 {
            (prog.bytes_done as f32 / prog.bytes_total as f32).clamp(0.0, 0.90)
        } else {
            0.45
        };
        on_progress(frac, &format!("Wypakowywanie: {}", prog.current_file));
    })?;

    on_progress(0.93, "Zapisywanie deinstalatora...");
    let uninst_exe = install_dir.join("Uninstall.exe");
    extract_stub_binary(exe_path, footer, &uninst_exe)?;

    let main_exe = install_dir.join("turbotorrent.exe");
    if apply_registry {
        if opt_shortcuts {
            on_progress(0.95, "Tworzenie skrótów systemowych...");
            if let Some(desk) = desktop_dir() {
                let _ = create_shortcut(
                    &desk.join("TurboTorrent.lnk"),
                    &main_exe,
                    install_dir,
                    "TurboTorrent — szybki klient BitTorrent",
                );
            }
            if let Some(prog_dir) = start_menu_programs_dir() {
                let _ = create_shortcut(
                    &prog_dir.join("TurboTorrent").join("TurboTorrent.lnk"),
                    &main_exe,
                    install_dir,
                    "TurboTorrent",
                );
                let _ = create_shortcut(
                    &prog_dir.join("TurboTorrent").join("Odinstaluj TurboTorrent.lnk"),
                    &uninst_exe,
                    install_dir,
                    "Odinstaluj TurboTorrent",
                );
            }
        }

        on_progress(0.98, "Rejestrowanie aplikacji w systemie Windows...");
        if opt_assoc {
            register_associations(&main_exe);
        }
        if opt_autostart {
            set_autostart(&main_exe, true);
        }
        let est_kb = ((footer.bundle_len * 2) / 1024).max(40_000) as u32;
        register_uninstall_entry(install_dir, &uninst_exe, &footer.version, est_kb);
    }

    on_progress(1.0, "Instalacja zakończona pomyślnie!");
    Ok(())
}

fn perform_uninstall(
    install_dir: &Path,
    delete_config: bool,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(), String> {
    stop_running_app_processes();
    on_progress(0.25, "Usuwanie wpisów rejestru i skrótów...");
    set_autostart(&install_dir.join("turbotorrent.exe"), false);
    unregister_associations();
    unregister_uninstall_entry();

    if let Some(desk) = desktop_dir() {
        let _ = std::fs::remove_file(desk.join("TurboTorrent.lnk"));
    }
    if let Some(prog_dir) = start_menu_programs_dir() {
        let _ = std::fs::remove_dir_all(prog_dir.join("TurboTorrent"));
    }

    on_progress(0.65, "Usuwanie plików aplikacji...");
    if let Ok(entries) = std::fs::read_dir(install_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("Uninstall.exe"))
                .unwrap_or(false)
            {
                continue;
            }
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }

    if delete_config {
        if let Some(cfg_dir) = user_config_dir() {
            let _ = std::fs::remove_dir_all(cfg_dir);
        }
    }

    schedule_self_delete(install_dir);
    on_progress(1.0, "TurboTorrent został odinstalowany.");
    Ok(())
}

fn start_install_thread(shared: Arc<Mutex<AppState>>) {
    let (hwnd, exe_path, footer_opt, dir, sc, assoc, auto_s) = {
        let mut guard = shared.lock().unwrap();
        guard.stage = Stage::Installing;
        guard.progress = 0.02;
        guard.status_text = "Inicjalizacja instalacji...".into();
        (
            guard.hwnd,
            guard.exe_path.clone(),
            guard.footer.clone(),
            guard.install_dir.clone(),
            guard.opt_shortcuts,
            guard.opt_assoc,
            guard.opt_autostart,
        )
    };
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }

    std::thread::spawn(move || {
        let res = match footer_opt {
            Some(footer) => perform_install(
                &exe_path,
                &footer,
                &dir,
                sc,
                assoc,
                auto_s,
                true,
                |pct, msg| {
                    if let Ok(mut g) = shared.lock() {
                        g.progress = pct;
                        g.status_text = msg.to_string();
                    }
                    unsafe {
                        PostMessageW(hwnd, MSG_PROGRESS, 0, 0);
                    }
                },
            ),
            None => Err("Brak osadzonej paczki aplikacji w tym pliku EXE.".into()),
        };

        if let Ok(mut g) = shared.lock() {
            match res {
                Ok(()) => {
                    g.stage = Stage::Done;
                    g.progress = 1.0;
                    g.status_text = "Instalacja zakończona!".into();
                }
                Err(e) => {
                    g.stage = Stage::Error;
                    g.error_text = e;
                }
            }
        }
        unsafe {
            PostMessageW(hwnd, MSG_DONE, 0, 0);
        }
    });
}

fn start_uninstall_thread(shared: Arc<Mutex<AppState>>) {
    let (hwnd, dir, del_cfg) = {
        let mut guard = shared.lock().unwrap();
        guard.stage = Stage::Uninstalling;
        guard.progress = 0.05;
        guard.status_text = "Zamykanie aktywnych procesów...".into();
        (guard.hwnd, guard.install_dir.clone(), guard.opt_delete_config)
    };
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }

    std::thread::spawn(move || {
        let res = perform_uninstall(&dir, del_cfg, |pct, msg| {
            if let Ok(mut g) = shared.lock() {
                g.progress = pct;
                g.status_text = msg.to_string();
            }
            unsafe {
                PostMessageW(hwnd, MSG_PROGRESS, 0, 0);
            }
        });
        if let Ok(mut g) = shared.lock() {
            match res {
                Ok(()) => {
                    g.stage = Stage::UninstallDone;
                    g.progress = 1.0;
                }
                Err(e) => {
                    g.stage = Stage::Error;
                    g.error_text = e;
                }
            }
        }
        unsafe {
            PostMessageW(hwnd, MSG_DONE, 0, 0);
        }
    });
}

fn paint_ui(hwnd: isize, shared: &Arc<Mutex<AppState>>) {
    let dpi_scale = unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi >= 96 {
            dpi as f32 / 96.0
        } else {
            1.0
        }
    };
    {
        let mut g = shared.lock().unwrap();
        g.dpi_scale = dpi_scale;
        g.hit_rects.clear();
    }

    Canvas::render_double_buffered(hwnd, dpi_scale, |c, w, h| {
        let mut g = shared.lock().unwrap();
        c.draw_background_bubbles(w, h);
        c.stroke_rounded_rect(GpRectF::new(0.5, 0.5, w - 1.0, h - 1.0), 14.0, COL_WINDOW_BORDER, 1.0);

        // Custom frameless title bar controls (minimize + close)
        let min_rect = GpRectF::new(w - 84.0, 10.0, 32.0, 28.0);
        let close_rect = GpRectF::new(w - 46.0, 10.0, 32.0, 28.0);
        g.hit_rects.push((HIT_MINIMIZE, min_rect));
        g.hit_rects.push((HIT_CLOSE, close_rect));

        if g.hover_id == HIT_MINIMIZE {
            c.fill_rounded_rect(min_rect, 8.0, COL_SURFACE_ACTIVE);
        }
        c.draw_text("—", min_rect, 13.0, FONT_BOLD, COL_TEXT_SECONDARY, 1, 1);

        if g.hover_id == HIT_CLOSE {
            c.fill_rounded_rect(close_rect, 8.0, COL_RED_ERR);
        }
        c.draw_text(
            "✕",
            close_rect,
            13.0,
            FONT_BOLD,
            if g.hover_id == HIT_CLOSE {
                COL_TEXT_PRIMARY
            } else {
                COL_TEXT_SECONDARY
            },
            1,
            1,
        );

        // Brand Header
        c.draw_lightning_logo(GpRectF::new(28.0, 26.0, 48.0, 48.0));
        c.draw_text(
            "TurboTorrent",
            GpRectF::new(90.0, 24.0, 240.0, 28.0),
            21.0,
            FONT_BOLD,
            COL_TEXT_PRIMARY,
            0,
            1,
        );
        let ver = g
            .footer
            .as_ref()
            .map(|f| f.version.clone())
            .unwrap_or_else(|| "1.0.0".to_string());
        let ver_pill = GpRectF::new(240.0, 29.0, 62.0, 22.0);
        c.fill_rounded_rect(ver_pill, 10.0, COL_SURFACE_ACTIVE);
        c.stroke_rounded_rect(ver_pill, 10.0, COL_PRIMARY, 1.0);
        c.draw_text(
            &format!("v{ver}"),
            ver_pill,
            11.5,
            FONT_BOLD,
            COL_ACCENT_GLOW,
            1,
            1,
        );
        let sub = if matches!(
            g.stage,
            Stage::UninstallReady | Stage::Uninstalling | Stage::UninstallDone
        ) {
            "Kreator usuwania aplikacji z systemu Windows"
        } else {
            "Ekstremalnie szybki klient BitTorrent dla Windows"
        };
        c.draw_text(
            sub,
            GpRectF::new(90.0, 54.0, w - 120.0, 20.0),
            12.5,
            FONT_REGULAR,
            COL_TEXT_SECONDARY,
            0,
            1,
        );

        match g.stage {
            Stage::Ready => {
                // Card 1: Install directory
                let card1 = GpRectF::new(28.0, 96.0, w - 56.0, 104.0);
                c.fill_rounded_rect(card1, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card1, 16.0, COL_BORDER, 1.2);
                c.draw_text(
                    "Folder instalacji",
                    GpRectF::new(46.0, 110.0, 260.0, 20.0),
                    13.5,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );
                let path_box = GpRectF::new(46.0, 140.0, w - 196.0, 40.0);
                c.fill_rounded_rect(path_box, 10.0, COL_BG);
                c.stroke_rounded_rect(path_box, 10.0, COL_BORDER, 1.0);
                c.draw_text(
                    &g.install_dir.to_string_lossy(),
                    GpRectF::new(path_box.x + 12.0, path_box.y, path_box.w - 24.0, path_box.h),
                    12.5,
                    FONT_REGULAR,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );
                let browse_btn = GpRectF::new(w - 138.0, 140.0, 92.0, 40.0);
                c.fill_rounded_rect(
                    browse_btn,
                    10.0,
                    if g.hover_id == HIT_BROWSE {
                        COL_PRIMARY
                    } else {
                        COL_SURFACE_ACTIVE
                    },
                );
                c.stroke_rounded_rect(browse_btn, 10.0, COL_BORDER, 1.0);
                c.draw_text("Zmień...", browse_btn, 13.0, FONT_BOLD, COL_TEXT_PRIMARY, 1, 1);
                g.hit_rects.push((HIT_BROWSE, browse_btn));

                // Card 2: Options
                let card2 = GpRectF::new(28.0, 214.0, w - 56.0, 186.0);
                c.fill_rounded_rect(card2, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card2, 16.0, COL_BORDER, 1.2);
                c.draw_text(
                    "Opcje instalacji",
                    GpRectF::new(46.0, 228.0, 260.0, 20.0),
                    13.5,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );

                let rows = [
                    (
                        HIT_OPT_SHORTCUTS,
                        262.0,
                        g.opt_shortcuts,
                        "Utwórz skróty na Pulpicie i w Menu Start",
                    ),
                    (
                        HIT_OPT_ASSOC,
                        304.0,
                        g.opt_assoc,
                        "Powiąż pliki .torrent i linki magnet:? z TurboTorrent",
                    ),
                    (
                        HIT_OPT_AUTOSTART,
                        346.0,
                        g.opt_autostart,
                        "Uruchamiaj automatycznie przy starcie systemu Windows",
                    ),
                ];
                for (id, y, checked, label) in rows {
                    let hit = GpRectF::new(44.0, y, w - 88.0, 32.0);
                    let cb = GpRectF::new(48.0, y + 5.0, 22.0, 22.0);
                    c.draw_checkbox(cb, checked, g.hover_id == id);
                    c.draw_text(
                        label,
                        GpRectF::new(82.0, y, w - 130.0, 32.0),
                        13.0,
                        FONT_REGULAR,
                        COL_TEXT_PRIMARY,
                        0,
                        1,
                    );
                    g.hit_rects.push((id, hit));
                }

                // Primary install button
                let cta = GpRectF::new(28.0, 424.0, w - 56.0, 52.0);
                let cta_col = if g.hover_id == HIT_PRIMARY_BTN {
                    COL_PRIMARY_HOVER
                } else {
                    COL_PRIMARY
                };
                c.fill_gradient_rounded_rect(
                    cta,
                    14.0,
                    cta_col,
                    if g.hover_id == HIT_PRIMARY_BTN {
                        COL_ACCENT_GLOW
                    } else {
                        COL_PRIMARY
                    },
                );
                c.draw_text(
                    "Zainstaluj TurboTorrent",
                    cta,
                    15.5,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    1,
                    1,
                );
                g.hit_rects.push((HIT_PRIMARY_BTN, cta));
            }
            Stage::Installing | Stage::Uninstalling => {
                let card = GpRectF::new(28.0, 120.0, w - 56.0, 210.0);
                c.fill_rounded_rect(card, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card, 16.0, COL_BORDER, 1.2);

                let heading = if g.stage == Stage::Installing {
                    "Instalowanie TurboTorrent..."
                } else {
                    "Usuwanie TurboTorrent..."
                };
                c.draw_text(
                    heading,
                    GpRectF::new(48.0, 146.0, w - 96.0, 26.0),
                    17.0,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );

                let pct_str = format!("{}%", (g.progress * 100.0).round() as u32);
                c.draw_text(
                    &pct_str,
                    GpRectF::new(w - 130.0, 146.0, 82.0, 26.0),
                    17.0,
                    FONT_BOLD,
                    COL_ACCENT_GLOW,
                    2,
                    1,
                );

                let bar_bg = GpRectF::new(48.0, 196.0, w - 96.0, 16.0);
                c.fill_rounded_rect(bar_bg, 8.0, COL_BG);
                c.stroke_rounded_rect(bar_bg, 8.0, COL_BORDER, 1.0);
                let fill_w = (bar_bg.w * g.progress.clamp(0.02, 1.0)).max(16.0);
                c.fill_gradient_rounded_rect(
                    GpRectF::new(bar_bg.x, bar_bg.y, fill_w, bar_bg.h),
                    8.0,
                    COL_PRIMARY,
                    COL_ACCENT_GLOW,
                );

                c.draw_text(
                    &g.status_text,
                    GpRectF::new(48.0, 234.0, w - 96.0, 24.0),
                    12.5,
                    FONT_REGULAR,
                    COL_TEXT_SECONDARY,
                    0,
                    1,
                );
                c.draw_text(
                    "Weryfikacja integralności plików SHA-256 i konfiguracja systemu",
                    GpRectF::new(48.0, 276.0, w - 96.0, 22.0),
                    12.0,
                    FONT_REGULAR,
                    COL_TEXT_SECONDARY,
                    0,
                    1,
                );
            }
            Stage::Done => {
                let card = GpRectF::new(28.0, 110.0, w - 56.0, 240.0);
                c.fill_rounded_rect(card, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card, 16.0, COL_BORDER, 1.2);

                let cx = w * 0.5;
                c.fill_circle(cx, 174.0, 32.0, 0x264ADE80);
                c.draw_checkmark(GpRectF::new(cx - 22.0, 152.0, 44.0, 44.0), COL_GREEN_OK, 4.0);

                c.draw_text(
                    "Instalacja zakończona!",
                    GpRectF::new(48.0, 220.0, w - 96.0, 28.0),
                    19.0,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    1,
                    1,
                );
                c.draw_text(
                    &g.install_dir.to_string_lossy(),
                    GpRectF::new(48.0, 252.0, w - 96.0, 22.0),
                    12.5,
                    FONT_REGULAR,
                    COL_TEXT_SECONDARY,
                    1,
                    1,
                );

                let hit = GpRectF::new(140.0, 294.0, w - 280.0, 32.0);
                let cb = GpRectF::new(150.0, 299.0, 22.0, 22.0);
                c.draw_checkbox(cb, g.opt_launch_now, g.hover_id == HIT_LAUNCH_NOW);
                c.draw_text(
                    "Uruchom TurboTorrent teraz",
                    GpRectF::new(184.0, 294.0, w - 240.0, 32.0),
                    13.5,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );
                g.hit_rects.push((HIT_LAUNCH_NOW, hit));

                let cta = GpRectF::new(28.0, 424.0, w - 56.0, 52.0);
                c.fill_gradient_rounded_rect(
                    cta,
                    14.0,
                    if g.hover_id == HIT_PRIMARY_BTN {
                        COL_PRIMARY_HOVER
                    } else {
                        COL_PRIMARY
                    },
                    COL_ACCENT_GLOW,
                );
                c.draw_text("Zakończ", cta, 15.5, FONT_BOLD, COL_TEXT_PRIMARY, 1, 1);
                g.hit_rects.push((HIT_PRIMARY_BTN, cta));
            }
            Stage::UninstallReady => {
                let card = GpRectF::new(28.0, 110.0, w - 56.0, 230.0);
                c.fill_rounded_rect(card, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card, 16.0, COL_BORDER, 1.2);
                c.draw_text(
                    "Odinstaluj TurboTorrent",
                    GpRectF::new(48.0, 134.0, w - 96.0, 28.0),
                    18.0,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );
                c.draw_text(
                    &format!("Lokalizacja: {}", g.install_dir.display()),
                    GpRectF::new(48.0, 172.0, w - 96.0, 24.0),
                    12.5,
                    FONT_REGULAR,
                    COL_TEXT_SECONDARY,
                    0,
                    1,
                );
                c.draw_text(
                    "Usunie program, skróty oraz wpisy rejestru Windows.",
                    GpRectF::new(48.0, 200.0, w - 96.0, 24.0),
                    12.5,
                    FONT_REGULAR,
                    COL_TEXT_SECONDARY,
                    0,
                    1,
                );

                let hit = GpRectF::new(46.0, 262.0, w - 92.0, 34.0);
                let cb = GpRectF::new(48.0, 268.0, 22.0, 22.0);
                c.draw_checkbox(cb, g.opt_delete_config, g.hover_id == HIT_DEL_CONFIG);
                c.draw_text(
                    "Usuń także zapisane ustawienia i bazę sesji (.turbotorrent)",
                    GpRectF::new(82.0, 262.0, w - 130.0, 34.0),
                    13.0,
                    FONT_REGULAR,
                    COL_TEXT_PRIMARY,
                    0,
                    1,
                );
                g.hit_rects.push((HIT_DEL_CONFIG, hit));

                let cta = GpRectF::new(28.0, 424.0, w - 56.0, 52.0);
                c.fill_rounded_rect(
                    cta,
                    14.0,
                    if g.hover_id == HIT_PRIMARY_BTN {
                        0xFFFF7082
                    } else {
                        COL_RED_ERR
                    },
                );
                c.draw_text("Odinstaluj", cta, 15.5, FONT_BOLD, COL_TEXT_PRIMARY, 1, 1);
                g.hit_rects.push((HIT_PRIMARY_BTN, cta));
            }
            Stage::UninstallDone => {
                let card = GpRectF::new(28.0, 120.0, w - 56.0, 210.0);
                c.fill_rounded_rect(card, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card, 16.0, COL_BORDER, 1.2);
                let cx = w * 0.5;
                c.fill_circle(cx, 184.0, 30.0, 0x264ADE80);
                c.draw_checkmark(GpRectF::new(cx - 20.0, 164.0, 40.0, 40.0), COL_GREEN_OK, 3.8);
                c.draw_text(
                    "Odinstalowano pomyślnie",
                    GpRectF::new(48.0, 232.0, w - 96.0, 28.0),
                    18.5,
                    FONT_BOLD,
                    COL_TEXT_PRIMARY,
                    1,
                    1,
                );
                let cta = GpRectF::new(28.0, 424.0, w - 56.0, 52.0);
                c.fill_rounded_rect(
                    cta,
                    14.0,
                    if g.hover_id == HIT_PRIMARY_BTN {
                        COL_PRIMARY_HOVER
                    } else {
                        COL_PRIMARY
                    },
                );
                c.draw_text("Zamknij", cta, 15.5, FONT_BOLD, COL_TEXT_PRIMARY, 1, 1);
                g.hit_rects.push((HIT_PRIMARY_BTN, cta));
            }
            Stage::Error => {
                let card = GpRectF::new(28.0, 120.0, w - 56.0, 220.0);
                c.fill_rounded_rect(card, 16.0, COL_SURFACE);
                c.stroke_rounded_rect(card, 16.0, COL_RED_ERR, 1.4);
                c.draw_text(
                    "Wystąpił błąd",
                    GpRectF::new(48.0, 146.0, w - 96.0, 26.0),
                    17.5,
                    FONT_BOLD,
                    COL_RED_ERR,
                    0,
                    1,
                );
                c.draw_text(
                    &g.error_text,
                    GpRectF::new(48.0, 184.0, w - 96.0, 130.0),
                    13.0,
                    FONT_REGULAR,
                    COL_TEXT_PRIMARY,
                    0,
                    0,
                );
                let cta = GpRectF::new(28.0, 424.0, w - 56.0, 52.0);
                c.fill_rounded_rect(cta, 14.0, COL_SURFACE_ACTIVE);
                c.stroke_rounded_rect(cta, 14.0, COL_BORDER, 1.0);
                c.draw_text("Zamknij", cta, 15.0, FONT_BOLD, COL_TEXT_PRIMARY, 1, 1);
                g.hit_rects.push((HIT_PRIMARY_BTN, cta));
            }
        }
    });
}

extern "system" fn wnd_proc(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize {
    unsafe {
        if msg == WM_CREATE {
            let create_ptr = l_param as *const usize;
            if !create_ptr.is_null() {
                let user_ptr = *create_ptr; // CREATESTRUCTW.lpCreateParams
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, user_ptr as isize);
            }
            apply_rounded_win11_corners(hwnd);
            return 0;
        }

        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Arc<Mutex<AppState>>;
        if state_ptr.is_null() {
            return DefWindowProcW(hwnd, msg, w_param, l_param);
        }
        let shared = &*state_ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint_ui(hwnd, shared);
                0
            }
            MSG_PROGRESS | MSG_DONE => {
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_MOUSEMOVE => {
                let id = shared
                    .lock()
                    .unwrap()
                    .hit_test(loword(l_param), hiword(l_param));
                let changed = {
                    let mut g = shared.lock().unwrap();
                    if g.hover_id != id {
                        g.hover_id = id;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let px = loword(l_param);
                let py = hiword(l_param);
                let (hit, on_bar) = {
                    let g = shared.lock().unwrap();
                    let h = g.hit_test(px, py);
                    let bar = h == HIT_NONE
                        && g.titlebar_rect.contains(px / g.dpi_scale, py / g.dpi_scale);
                    (h, bar)
                };
                if on_bar {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
                    return 0;
                }
                if hit == HIT_MINIMIZE {
                    ShowWindow(hwnd, SW_MINIMIZE);
                } else if hit == HIT_CLOSE {
                    DestroyWindow(hwnd);
                } else if hit == HIT_BROWSE {
                    if let Some(dir) = pick_folder_dialog(hwnd) {
                        shared.lock().unwrap().install_dir = dir;
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                } else if hit == HIT_OPT_SHORTCUTS {
                    let mut g = shared.lock().unwrap();
                    g.opt_shortcuts = !g.opt_shortcuts;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if hit == HIT_OPT_ASSOC {
                    let mut g = shared.lock().unwrap();
                    g.opt_assoc = !g.opt_assoc;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if hit == HIT_OPT_AUTOSTART {
                    let mut g = shared.lock().unwrap();
                    g.opt_autostart = !g.opt_autostart;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if hit == HIT_LAUNCH_NOW {
                    let mut g = shared.lock().unwrap();
                    g.opt_launch_now = !g.opt_launch_now;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if hit == HIT_DEL_CONFIG {
                    let mut g = shared.lock().unwrap();
                    g.opt_delete_config = !g.opt_delete_config;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if hit == HIT_PRIMARY_BTN {
                    let stage = shared.lock().unwrap().stage;
                    match stage {
                        Stage::Ready => start_install_thread(Arc::clone(shared)),
                        Stage::UninstallReady => start_uninstall_thread(Arc::clone(shared)),
                        Stage::Done => {
                            let (launch, dir) = {
                                let g = shared.lock().unwrap();
                                (g.opt_launch_now, g.install_dir.clone())
                            };
                            if launch {
                                let _ = launch_executable(&dir.join("turbotorrent.exe"), &[]);
                            }
                            DestroyWindow(hwnd);
                        }
                        Stage::UninstallDone | Stage::Error => {
                            DestroyWindow(hwnd);
                        }
                        Stage::Installing | Stage::Uninstalling => {}
                    }
                }
                0
            }
            WM_DESTROY => {
                let boxed = Box::from_raw(state_ptr as *mut Arc<Mutex<AppState>>);
                drop(boxed);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut silent = false;
    let mut no_reg = false;
    let mut uninstall = false;
    let mut custom_dir: Option<PathBuf> = None;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--silent" => {
                silent = true;
                i += 1;
            }
            "--no-reg" => {
                no_reg = true;
                i += 1;
            }
            "--uninstall" => {
                uninstall = true;
                i += 1;
            }
            "--dir" if i + 1 < args.len() => {
                custom_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));
    let footer = read_sfx_footer(&exe_path).ok();
    let is_uninst_name = exe_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("Uninstall.exe"))
        .unwrap_or(false);

    if silent {
        if let Some(ref ft) = footer {
            let dir = custom_dir.unwrap_or_else(default_install_dir);
            if let Err(err) = perform_install(
                &exe_path,
                ft,
                &dir,
                !no_reg,
                !no_reg,
                false,
                !no_reg,
                |_, _| {},
            ) {
                eprintln!("{err}");
                std::process::exit(1);
            }
            return;
        } else if uninstall {
            let dir = custom_dir.unwrap_or_else(|| {
                exe_path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(default_install_dir)
            });
            let _ = perform_uninstall(&dir, false, |_, _| {});
            return;
        }
    }

    let _gdip = GdipSession::start();
    let state = Arc::new(Mutex::new(AppState::new(
        exe_path,
        footer.clone(),
        uninstall || is_uninst_name || footer.is_none(),
    )));

    unsafe {
        let h_inst = GetModuleHandleW(std::ptr::null());
        let cls_name = to_wide("TurboTorrentSetupWindow");
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: h_inst,
            h_icon: LoadIconW(h_inst, IDI_ICON1),
            h_cursor: LoadCursorW(0, IDC_ARROW),
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: cls_name.as_ptr(),
            h_icon_sm: LoadIconW(h_inst, IDI_ICON1),
        };
        RegisterClassExW(&wc);

        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let w = WIN_W as i32;
        let h = WIN_H as i32;
        let x = (scr_w - w) / 2;
        let y = (scr_h - h) / 2;
        let title_w = to_wide("TurboTorrent — Instalator");

        let state_raw = Box::into_raw(Box::new(Arc::clone(&state)));
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            w,
            h,
            0,
            0,
            h_inst,
            state_raw as *mut c_void,
        );
        state.lock().unwrap().hwnd = hwnd;
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
