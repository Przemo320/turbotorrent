#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tt_installer::bundle::{extract_sfx_to_dir, read_sfx_footer, SfxFooter};
use tt_installer::ui_draw::*;
use tt_installer::win_sys::*;

const WIN_W: f32 = 440.0;
const WIN_H: f32 = 210.0;
const MSG_PROGRESS: u32 = WM_APP + 1;
const MSG_DONE: u32 = WM_APP + 2;

struct SplashState {
    hwnd: isize,
    dpi_scale: f32,
    version: String,
    progress: f32,
    status_text: String,
    launch_ready: bool,
    error_text: Option<String>,
}

fn cache_is_ready(dir: &Path) -> bool {
    dir.join(".ready").is_file()
        && dir.join("turbotorrent.exe").is_file()
        && dir.join("tt-daemon.exe").is_file()
}

fn cleanup_stale_portable_dirs(current_dir: &Path) {
    let Some(parent) = current_dir.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != current_dir && path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

fn paint_splash(hwnd: isize, shared: &Arc<Mutex<SplashState>>) {
    let dpi_scale = unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi >= 96 {
            dpi as f32 / 96.0
        } else {
            1.0
        }
    };
    shared.lock().unwrap().dpi_scale = dpi_scale;

    Canvas::render_double_buffered(hwnd, dpi_scale, |c, w, h| {
        let g = shared.lock().unwrap();
        c.draw_background_bubbles(w, h);
        c.stroke_rounded_rect(GpRectF::new(0.5, 0.5, w - 1.0, h - 1.0), 14.0, COL_WINDOW_BORDER, 1.0);

        c.draw_lightning_logo(GpRectF::new(26.0, 26.0, 44.0, 44.0));
        c.draw_text(
            "TurboTorrent",
            GpRectF::new(84.0, 24.0, 220.0, 26.0),
            19.0,
            FONT_BOLD,
            COL_TEXT_PRIMARY,
            0,
            1,
        );
        c.draw_text(
            &format!("Wersja przenośna v{}", g.version),
            GpRectF::new(84.0, 52.0, 260.0, 20.0),
            12.0,
            FONT_REGULAR,
            COL_TEXT_SECONDARY,
            0,
            1,
        );

        let bar_bg = GpRectF::new(26.0, 106.0, w - 52.0, 14.0);
        c.fill_rounded_rect(bar_bg, 7.0, COL_SURFACE);
        c.stroke_rounded_rect(bar_bg, 7.0, COL_BORDER, 1.0);
        let fill_w = (bar_bg.w * g.progress.clamp(0.03, 1.0)).max(14.0);
        c.fill_gradient_rounded_rect(
            GpRectF::new(bar_bg.x, bar_bg.y, fill_w, bar_bg.h),
            7.0,
            COL_PRIMARY,
            COL_ACCENT_GLOW,
        );

        let msg_color = if g.error_text.is_some() {
            COL_RED_ERR
        } else {
            COL_TEXT_SECONDARY
        };
        let msg = g.error_text.as_deref().unwrap_or(&g.status_text);
        c.draw_text(
            msg,
            GpRectF::new(26.0, 134.0, w - 52.0, 44.0),
            12.0,
            FONT_REGULAR,
            msg_color,
            0,
            0,
        );
    });
}

extern "system" fn splash_wnd_proc(
    hwnd: isize,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    unsafe {
        if msg == WM_CREATE {
            let create_ptr = l_param as *const usize;
            if !create_ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*create_ptr) as isize);
            }
            apply_rounded_win11_corners(hwnd);
            return 0;
        }
        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Arc<Mutex<SplashState>>;
        if state_ptr.is_null() {
            return DefWindowProcW(hwnd, msg, w_param, l_param);
        }
        let shared = &*state_ptr;
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint_splash(hwnd, shared);
                0
            }
            MSG_PROGRESS => {
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            MSG_DONE => {
                let err = shared.lock().unwrap().error_text.clone();
                if err.is_none() {
                    DestroyWindow(hwnd);
                } else {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                if shared.lock().unwrap().error_text.is_some() {
                    DestroyWindow(hwnd);
                } else {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
                }
                0
            }
            WM_DESTROY => {
                let boxed = Box::from_raw(state_ptr as *mut Arc<Mutex<SplashState>>);
                drop(boxed);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }
}

fn extract_portable_payload(
    exe_path: &Path,
    footer: &SfxFooter,
    cache_dir: &Path,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(), String> {
    extract_sfx_to_dir(exe_path, footer, cache_dir, |prog| {
        let frac = if prog.bytes_total > 0 {
            prog.bytes_done as f32 / prog.bytes_total as f32
        } else {
            0.5
        };
        on_progress(frac, &format!("Przygotowywanie: {}", prog.current_file));
    })?;
    std::fs::write(cache_dir.join(".ready"), b"ok")
        .map_err(|e| format!("Błąd zapisu znacznika gotowości: {e}"))?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pass_args: Vec<String> = args.iter().skip(1).cloned().collect();

    let mut extract_only_dir: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        if args[i] == "--extract-only" && i + 1 < args.len() {
            extract_only_dir = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            i += 1;
        }
    }

    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));
    let footer = match read_sfx_footer(&exe_path) {
        Ok(f) => f,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };

    if let Some(out_dir) = extract_only_dir {
        if let Err(err) = extract_portable_payload(&exe_path, &footer, &out_dir, |_, _| {}) {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }

    let cache_dir = portable_cache_dir(&footer.version, &footer.hash8_hex());
    cleanup_stale_portable_dirs(&cache_dir);
    if cache_is_ready(&cache_dir) {
        let _ = launch_executable(&cache_dir.join("turbotorrent.exe"), &pass_args);
        return;
    }

    let _gdip = GdipSession::start();
    let state = Arc::new(Mutex::new(SplashState {
        hwnd: 0,
        dpi_scale: 1.0,
        version: footer.version.clone(),
        progress: 0.04,
        status_text: "Przygotowywanie pierwszego uruchomienia...".into(),
        launch_ready: false,
        error_text: None,
    }));

    unsafe {
        let h_inst = GetModuleHandleW(std::ptr::null());
        let cls_name = to_wide("TurboTorrentPortableSplash");
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: splash_wnd_proc,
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
        let title_w = to_wide("TurboTorrent");
        let state_raw = Box::into_raw(Box::new(Arc::clone(&state)));

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            (scr_w - w) / 2,
            (scr_h - h) / 2,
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

        let worker_state = Arc::clone(&state);
        let worker_exe = exe_path.clone();
        let worker_cache = cache_dir.clone();
        std::thread::spawn(move || {
            let res = extract_portable_payload(&worker_exe, &footer, &worker_cache, |pct, msg| {
                if let Ok(mut g) = worker_state.lock() {
                    g.progress = pct;
                    g.status_text = msg.to_string();
                }
                PostMessageW(hwnd, MSG_PROGRESS, 0, 0);
            });
            if let Ok(mut g) = worker_state.lock() {
                match res {
                    Ok(()) => {
                        g.launch_ready = true;
                        g.progress = 1.0;
                    }
                    Err(e) => {
                        g.error_text = Some(format!("{e} (kliknij aby zamknąć)"));
                    }
                }
            }
            PostMessageW(hwnd, MSG_DONE, 0, 0);
        });

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if state.lock().unwrap().launch_ready {
        let _ = launch_executable(&cache_dir.join("turbotorrent.exe"), &pass_args);
    }
}
