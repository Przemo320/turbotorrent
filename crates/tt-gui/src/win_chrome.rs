#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn GetWindow(hwnd: isize, cmd: u32) -> isize;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attr: u32,
            val: *const c_void,
            size: u32,
        ) -> i32;
    }

    fn apply_dwm(hwnd: isize) {
        unsafe {
            let dark: u32 = 1; // DWMWA_USE_IMMERSIVE_DARK_MODE
            let _ = DwmSetWindowAttribute(hwnd, 20, &dark as *const u32 as *const c_void, 4);
            let round: u32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(hwnd, 33, &round as *const u32 as *const c_void, 4);
            let black: u32 = 0x0000_0000; // RGB(0, 0, 0)
            let _ = DwmSetWindowAttribute(hwnd, 34, &black as *const u32 as *const c_void, 4);
            let _ = DwmSetWindowAttribute(hwnd, 35, &black as *const u32 as *const c_void, 4);
        }
    }

    pub fn apply_window_style() -> bool {
        unsafe {
            let pid = GetCurrentProcessId();
            extern "system" fn check_proc(hwnd: isize, lparam: isize) -> i32 {
                unsafe {
                    let (target_pid, found_ptr) = &mut *(lparam as *mut (u32, bool));
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    if pid == *target_pid && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, 4) == 0 {
                        *found_ptr = true;
                        apply_dwm(hwnd);
                    }
                    1
                }
            }
            let mut ctx = (pid, false);
            EnumWindows(check_proc, &mut ctx as *mut (u32, bool) as isize);
            ctx.1
        }
    }

    pub fn open_folder(path: &str) {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn apply_window_style() -> bool {
        true
    }
    pub fn open_folder(path: &str) {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

#[cfg_attr(test, allow(dead_code))]
pub fn apply_window_style() -> bool {
    imp::apply_window_style()
}

pub fn open_folder(path: &str) {
    imp::open_folder(path);
}

pub fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        imp::open_folder(url);
    }
}

#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg.exe")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "TurboTorrent",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(not(windows))]
pub fn is_autostart_enabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_autostart_enabled(enabled: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            let val = format!("\"{}\" --minimized", exe.display());
            let _ = std::process::Command::new("reg.exe")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "TurboTorrent",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &val,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    } else {
        let _ = std::process::Command::new("reg.exe")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "TurboTorrent",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

#[cfg(not(windows))]
pub fn set_autostart_enabled(_enabled: bool) {}

const UNINSTALL_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\TurboTorrent";

fn hide_win(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub fn cleanup_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        if let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) {
            let s = name.to_string_lossy();
            let _ = std::fs::remove_file(dir.join(format!("{s}.old")));
            let _ = std::fs::remove_file(dir.join(format!("{s}.new")));
            for companion in ["tt-daemon.exe.old", "tt-daemon.exe.new"] {
                let _ = std::fs::remove_file(dir.join(companion));
            }
        }
    }
}

pub fn extract_portable_update(
    portable_exe: &std::path::Path,
    extract_dir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let mut cmd = std::process::Command::new(portable_exe);
    cmd.arg("--extract-only").arg(extract_dir);
    hide_win(&mut cmd);
    let status = cmd
        .status()
        .map_err(|e| format!("Nie udało się wypakować nowej wersji ({e})."))?;
    if !status.success() {
        return Err("Rozpakowanie paczki aktualizacji nie powiodło się.".into());
    }
    let staged = extract_dir.join("turbotorrent.exe");
    if !staged.is_file() {
        return Err("Paczka aktualizacji nie zawiera pliku turbotorrent.exe.".into());
    }
    tt_engine::verify_pe_magic(&staged)?;
    Ok(extract_dir.to_path_buf())
}

pub fn atomic_replace_bundle(
    target_exe: &std::path::Path,
    extract_dir: &std::path::Path,
) -> Result<(), String> {
    let staged_exe = extract_dir.join("turbotorrent.exe");
    atomic_replace_exe(target_exe, &staged_exe)?;
    if let Some(dir) = target_exe.parent() {
        let daemon_src = extract_dir.join("tt-daemon.exe");
        if daemon_src.is_file() && tt_engine::verify_pe_magic(&daemon_src).is_ok() {
            let daemon_dst = dir.join("tt-daemon.exe");
            if daemon_dst.is_file() {
                let _ = atomic_replace_exe(&daemon_dst, &daemon_src);
            } else {
                let _ = std::fs::copy(&daemon_src, &daemon_dst);
            }
        }
        for doc in ["TurboTorrent-WebUI.cmd", "README-2.0.md"] {
            let src = extract_dir.join(doc);
            if src.is_file() {
                let _ = std::fs::copy(&src, dir.join(doc));
            }
        }
    }
    Ok(())
}

pub fn show_already_running_warning() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
        }
        let text: Vec<u16> =
            "TurboTorrent jest już uruchomiony dla tego katalogu konfiguracji.\0"
                .encode_utf16()
                .collect();
        let cap: Vec<u16> = "TurboTorrent\0".encode_utf16().collect();
        unsafe {
            MessageBoxW(0, text.as_ptr(), cap.as_ptr(), 0x40); // MB_ICONINFORMATION | MB_OK
        }
    }
    #[cfg(not(windows))]
    eprintln!("TurboTorrent jest już uruchomiony dla tego katalogu konfiguracji.");
}

pub fn atomic_replace_exe(
    target_exe: &std::path::Path,
    staged_exe: &std::path::Path,
) -> Result<(), String> {
    let dir = target_exe
        .parent()
        .ok_or_else(|| "Nieprawidłowa ścieżka katalogu aplikacji.".to_string())?;
    let fname = target_exe
        .file_name()
        .ok_or_else(|| "Nieprawidłowa nazwa pliku wykonywalnego.".to_string())?
        .to_string_lossy();
    let new_exe = dir.join(format!("{fname}.new"));
    let old_exe = dir.join(format!("{fname}.old"));

    let _ = std::fs::remove_file(&new_exe);
    let _ = std::fs::remove_file(&old_exe);

    std::fs::copy(staged_exe, &new_exe).map_err(|e| {
        format!("Nie można zapisać nowej wersji w folderze aplikacji (brak uprawnień?): {e}")
    })?;

    if let Err(e) = std::fs::rename(target_exe, &old_exe) {
        let _ = std::fs::remove_file(&new_exe);
        return Err(format!("Nie można podmienić działającego pliku aplikacji: {e}"));
    }

    if let Err(e) = std::fs::rename(&new_exe, target_exe) {
        let _ = std::fs::rename(&old_exe, target_exe);
        let _ = std::fs::remove_file(&new_exe);
        return Err(format!(
            "Błąd finalnej podmiany pliku (przywrócono poprzednią wersję): {e}"
        ));
    }
    Ok(())
}

pub fn update_uninstall_display_version(version: &str) {
    #[cfg(windows)]
    {
        let clean = version.trim().trim_start_matches(['v', 'V']);
        let mut q = std::process::Command::new("reg.exe");
        q.args(["query", UNINSTALL_REG_KEY]);
        hide_win(&mut q);
        if q.output().is_ok_and(|o| o.status.success()) {
            let mut add = std::process::Command::new("reg.exe");
            add.args([
                "add",
                UNINSTALL_REG_KEY,
                "/v",
                "DisplayVersion",
                "/t",
                "REG_SZ",
                "/d",
                clean,
                "/f",
            ]);
            hide_win(&mut add);
            let _ = add.output();
        }
    }
    #[cfg(not(windows))]
    let _ = version;
}

pub fn spawn_exe(exe_path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new(exe_path)
        .arg("--after-update")
        .spawn()
        .map_err(|e| format!("Nie udało się ponownie uruchomić TurboTorrent ({e})."))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_replace_swap() {
        let unique = format!(
            "tt_swap_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("turbotorrent.exe");
        let staged = dir.join("staged.exe");
        std::fs::write(&target, b"OLD_BIN").unwrap();
        std::fs::write(&staged, b"NEW_BIN").unwrap();
        atomic_replace_exe(&target, &staged).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"NEW_BIN");
        assert_eq!(
            std::fs::read(dir.join("turbotorrent.exe.old")).unwrap(),
            b"OLD_BIN"
        );
        assert!(!dir.join("turbotorrent.exe.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_replace_bundle_syncs_daemon_and_docs() {
        let unique = format!(
            "tt_bundle_swap_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let app_dir = root.join("app");
        let ext_dir = root.join("extracted");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&ext_dir).unwrap();
        let target = app_dir.join("turbotorrent.exe");
        std::fs::write(&target, b"MZOLD_GUI").unwrap();
        std::fs::write(app_dir.join("tt-daemon.exe"), b"MZOLD_DAEMON").unwrap();
        std::fs::write(ext_dir.join("turbotorrent.exe"), b"MZNEW_GUI").unwrap();
        std::fs::write(ext_dir.join("tt-daemon.exe"), b"MZNEW_DAEMON").unwrap();
        std::fs::write(ext_dir.join("TurboTorrent-WebUI.cmd"), b"@echo ok").unwrap();
        std::fs::write(ext_dir.join("README-2.0.md"), b"# 2.0.1").unwrap();
        atomic_replace_bundle(&target, &ext_dir).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"MZNEW_GUI");
        assert_eq!(
            std::fs::read(app_dir.join("tt-daemon.exe")).unwrap(),
            b"MZNEW_DAEMON"
        );
        assert_eq!(
            std::fs::read(app_dir.join("TurboTorrent-WebUI.cmd")).unwrap(),
            b"@echo ok"
        );
        assert_eq!(
            std::fs::read(app_dir.join("README-2.0.md")).unwrap(),
            b"# 2.0.1"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
