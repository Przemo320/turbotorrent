pub use pp_win_chrome::{apply_window_style, open_folder};
pub fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        open_folder(url);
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

const UNINSTALL_REG_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\TurboTorrent";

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

            let _ = std::fs::remove_file(dir.join(format!("{s}.new")));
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
    Ok(staged)
}

pub use pp_updater::replace_exe_atomic as atomic_replace_exe;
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
    pp_updater::launch(exe_path)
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
}
