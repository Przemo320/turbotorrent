use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HKEY_CURRENT_USER: isize = -0x7FFF_FFFF; // 0x80000001
const KEY_READ: u32 = 0x0002_0019;
const KEY_WRITE: u32 = 0x0002_0006;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;
const REG_OPTION_NON_VOLATILE: u32 = 0;
const SHCNE_ASSOCCHANGED: u32 = 0x0800_0000;
const SHCNF_IDLIST: u32 = 0;

const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 0x2;
const FOS_PICKFOLDERS: u32 = 0x0000_0020;
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
    data1: 0xDC1C_5A9C,
    data2: 0xE88A,
    data3: 0x4DDE,
    data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};
const IID_IFILE_OPEN_DIALOG: Guid = Guid {
    data1: 0xD57C_7288,
    data2: 0xD4AD,
    data3: 0x4768,
    data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
};

const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pvReserved: *const c_void, dwCoInit: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        pUnkOuter: *const c_void,
        dwClsContext: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        hKey: isize,
        lpSubKey: *const u16,
        Reserved: u32,
        lpClass: *const u16,
        dwOptions: u32,
        samDesired: u32,
        lpSecurityAttributes: *const c_void,
        phkResult: *mut isize,
        lpdwDisposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hKey: isize,
        lpValueName: *const u16,
        Reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    fn RegCloseKey(hKey: isize) -> i32;
    fn RegDeleteTreeW(hKey: isize, lpSubKey: *const u16) -> i32;
    fn RegOpenKeyExW(
        hKey: isize,
        lpSubKey: *const u16,
        ulOptions: u32,
        samDesired: u32,
        phkResult: *mut isize,
    ) -> i32;
    fn RegQueryValueExW(
        hKey: isize,
        lpValueName: *const u16,
        lpReserved: *const u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    fn RegDeleteValueW(hKey: isize, lpValueName: *const u16) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHChangeNotify(wEventId: u32, uFlags: u32, dwItem1: *const c_void, dwItem2: *const c_void);
}

#[inline]
unsafe fn com_vtbl(obj: *mut c_void) -> *const usize {
    *(obj as *const *const usize)
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*com_vtbl(obj).add(2));
        f(obj);
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn default_install_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("Programs").join("TurboTorrent");
    }
    PathBuf::from(r"C:\TurboTorrent")
}

pub fn portable_cache_dir(version: &str, hash8_hex: &str) -> PathBuf {
    let ver_clean: String = version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' })
        .collect();
    let tag = format!("{ver_clean}_{hash8_hex}");
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("TurboTorrent")
            .join("Portable")
            .join(tag);
    }
    std::env::temp_dir().join("TurboTorrent_Portable").join(tag)
}

pub fn desktop_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop"))
}

pub fn start_menu_programs_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
}

pub fn user_config_dir() -> Option<PathBuf> {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return Some(
            PathBuf::from(profile)
                .join("Downloads")
                .join(".turbotorrent"),
        );
    }
    None
}

pub fn pick_folder_dialog(owner_hwnd: isize) -> Option<PathBuf> {
    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
        let mut dialog: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            std::ptr::null(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &mut dialog,
        );
        if hr < 0 || dialog.is_null() {
            if hr_init >= 0 {
                CoUninitialize();
            }
            return None;
        }

        let vtbl = com_vtbl(dialog);
        let get_opts: extern "system" fn(*mut c_void, *mut u32) -> i32 =
            std::mem::transmute(*vtbl.add(10));
        let set_opts: extern "system" fn(*mut c_void, u32) -> i32 =
            std::mem::transmute(*vtbl.add(9));
        let set_title: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(17));
        let show: extern "system" fn(*mut c_void, isize) -> i32 =
            std::mem::transmute(*vtbl.add(3));
        let get_result: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(20));

        let mut opts: u32 = 0;
        let _ = get_opts(dialog, &mut opts);
        let _ = set_opts(
            dialog,
            opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        );
        let title_w = to_wide("Wybierz folder instalacji TurboTorrent");
        let _ = set_title(dialog, title_w.as_ptr());

        let mut chosen = None;
        if show(dialog, owner_hwnd) >= 0 {
            let mut item: *mut c_void = std::ptr::null_mut();
            if get_result(dialog, &mut item) >= 0 && !item.is_null() {
                let item_vtbl = com_vtbl(item);
                let get_name: extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
                    std::mem::transmute(*item_vtbl.add(5));
                let mut raw_ptr: *mut u16 = std::ptr::null_mut();
                if get_name(item, SIGDN_FILESYSPATH, &mut raw_ptr) >= 0 && !raw_ptr.is_null() {
                    let mut len = 0usize;
                    while *raw_ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(raw_ptr, len);
                    let path_str = String::from_utf16_lossy(slice);
                    if !path_str.trim().is_empty() {
                        chosen = Some(PathBuf::from(path_str));
                    }
                    CoTaskMemFree(raw_ptr as *mut c_void);
                }
                com_release(item);
            }
        }
        com_release(dialog);
        if hr_init >= 0 {
            CoUninitialize();
        }
        chosen
    }
}

pub fn create_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    work_dir: &Path,
    description: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
        let mut sl: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut sl,
        );
        if hr < 0 || sl.is_null() {
            if hr_init >= 0 {
                CoUninitialize();
            }
            return Err("Nie można utworzyć obiektu skrótu (IShellLinkW)".into());
        }

        let vtbl = com_vtbl(sl);
        let query_iface: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl);
        let set_desc: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(7));
        let set_dir: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(9));
        let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
            std::mem::transmute(*vtbl.add(17));
        let set_path: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(20));

        let target_w = to_wide(&target_exe.to_string_lossy());
        let dir_w = to_wide(&work_dir.to_string_lossy());
        let desc_w = to_wide(description);
        let _ = set_path(sl, target_w.as_ptr());
        let _ = set_dir(sl, dir_w.as_ptr());
        let _ = set_desc(sl, desc_w.as_ptr());
        let _ = set_icon(sl, target_w.as_ptr(), 0);

        let mut pf: *mut c_void = std::ptr::null_mut();
        let mut ok = false;
        if query_iface(sl, &IID_IPERSIST_FILE, &mut pf) >= 0 && !pf.is_null() {
            let pf_vtbl = com_vtbl(pf);
            let save: extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
                std::mem::transmute(*pf_vtbl.add(6));
            let lnk_w = to_wide(&lnk_path.to_string_lossy());
            ok = save(pf, lnk_w.as_ptr(), 1) >= 0;
            com_release(pf);
        }

        com_release(sl);
        if hr_init >= 0 {
            CoUninitialize();
        }
        if ok {
            Ok(())
        } else {
            Err("Nie udało się zapisać pliku skrótu .lnk".into())
        }
    }
}

fn write_reg_sz(subkey: &str, name: &str, value: &str) {
    unsafe {
        let sk_w = to_wide(subkey);
        let mut key: isize = 0;
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sk_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        if rc == 0 && key != 0 {
            let val_w = to_wide(value);
            let name_w = if name.is_empty() { None } else { Some(to_wide(name)) };
            let ptr = name_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
            let _ = RegSetValueExW(
                key,
                ptr,
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
            let _ = RegCloseKey(key);
        }
    }
}

fn write_reg_dword(subkey: &str, name: &str, value: u32) {
    unsafe {
        let sk_w = to_wide(subkey);
        let mut key: isize = 0;
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sk_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        if rc == 0 && key != 0 {
            let name_w = to_wide(name);
            let _ = RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_DWORD,
                &value as *const u32 as *const u8,
                4,
            );
            let _ = RegCloseKey(key);
        }
    }
}

fn delete_reg_tree(subkey: &str) {
    unsafe {
        let sk_w = to_wide(subkey);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, sk_w.as_ptr());
    }
}

pub fn register_associations(exe_path: &Path) {
    let exe_s = exe_path.to_string_lossy();
    let cmd_open = format!("\"{exe_s}\" \"%1\"");
    let icon_loc = format!("{exe_s},0");

    write_reg_sz(r"Software\Classes\.torrent", "", "TurboTorrent.File");
    write_reg_sz(
        r"Software\Classes\TurboTorrent.File",
        "",
        "TurboTorrent Torrent File",
    );
    write_reg_sz(
        r"Software\Classes\TurboTorrent.File\DefaultIcon",
        "",
        &icon_loc,
    );
    write_reg_sz(
        r"Software\Classes\TurboTorrent.File\shell\open\command",
        "",
        &cmd_open,
    );

    write_reg_sz(r"Software\Classes\magnet", "", "URL:Magnet Protocol");
    write_reg_sz(r"Software\Classes\magnet", "URL Protocol", "");
    write_reg_sz(r"Software\Classes\magnet\DefaultIcon", "", &icon_loc);
    write_reg_sz(
        r"Software\Classes\magnet\shell\open\command",
        "",
        &cmd_open,
    );

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

fn read_reg_default_sz(subkey: &str) -> Option<String> {
    unsafe {
        let sk_w = to_wide(subkey);
        let mut key: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sk_w.as_ptr(), 0, KEY_READ, &mut key) != 0
            || key == 0
        {
            return None;
        }
        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let rc = RegQueryValueExW(
            key,
            std::ptr::null(),
            std::ptr::null(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        );
        if rc != 0 || byte_len == 0 || reg_type != REG_SZ {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let rc2 = RegQueryValueExW(
            key,
            std::ptr::null(),
            std::ptr::null(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        let _ = RegCloseKey(key);
        if rc2 != 0 {
            return None;
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        Some(String::from_utf16_lossy(&buf))
    }
}

pub fn unregister_associations() {
    if read_reg_default_sz(r"Software\Classes\.torrent")
        .is_some_and(|v| v.eq_ignore_ascii_case("TurboTorrent.File"))
    {
        delete_reg_tree(r"Software\Classes\.torrent");
    }
    delete_reg_tree(r"Software\Classes\TurboTorrent.File");
    if read_reg_default_sz(r"Software\Classes\magnet\shell\open\command")
        .is_some_and(|v| v.to_ascii_lowercase().contains("turbotorrent.exe"))
    {
        delete_reg_tree(r"Software\Classes\magnet");
    }
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

pub fn set_autostart(exe_path: &Path, enabled: bool) {
    if enabled {
        let cmd = format!("\"{}\"", exe_path.to_string_lossy());
        write_reg_sz(
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "TurboTorrent",
            &cmd,
        );
    } else {
        unsafe {
            let sk_w = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
            let mut key: isize = 0;
            if RegOpenKeyExW(HKEY_CURRENT_USER, sk_w.as_ptr(), 0, KEY_WRITE, &mut key) == 0
                && key != 0
            {
                let v_w = to_wide("TurboTorrent");
                let _ = RegDeleteValueW(key, v_w.as_ptr());
                let _ = RegCloseKey(key);
            }
        }
    }
}

pub fn register_uninstall_entry(
    install_dir: &Path,
    uninstaller_exe: &Path,
    version: &str,
    estimated_kb: u32,
) {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TurboTorrent";
    let main_exe = install_dir.join("turbotorrent.exe");
    write_reg_sz(key, "DisplayName", "TurboTorrent");
    write_reg_sz(key, "DisplayVersion", version);
    write_reg_sz(key, "Publisher", "TurboTorrent");
    write_reg_sz(key, "DisplayIcon", &format!("{},0", main_exe.to_string_lossy()));
    write_reg_sz(key, "InstallLocation", &install_dir.to_string_lossy());
    write_reg_sz(
        key,
        "UninstallString",
        &format!("\"{}\" --uninstall", uninstaller_exe.to_string_lossy()),
    );
    write_reg_dword(key, "NoModify", 1);
    write_reg_dword(key, "NoRepair", 1);
    write_reg_dword(key, "EstimatedSize", estimated_kb);
}

pub fn unregister_uninstall_entry() {
    delete_reg_tree(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TurboTorrent");
}

pub fn stop_running_app_processes() {
    let graceful = Command::new("taskkill")
        .args(["/IM", "turbotorrent.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if graceful.as_ref().is_ok_and(|o| o.status.success()) {
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    for img in ["turbotorrent.exe", "tt-daemon.exe"] {
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", img])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

pub fn launch_executable(exe_path: &Path, args: &[String]) -> Result<(), String> {
    Command::new(exe_path)
        .args(args)
        .current_dir(exe_path.parent().unwrap_or_else(|| Path::new(".")))
        .spawn()
        .map_err(|e| format!("Nie udało się uruchomić {}: {e}", exe_path.display()))?;
    Ok(())
}

pub fn schedule_self_delete(dir: &Path) {
    let script = format!(
        "ping 127.0.0.1 -n 3 > nul & rd /s /q \"{}\"",
        dir.to_string_lossy()
    );
    let _ = Command::new("cmd.exe")
        .args(["/C", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}
