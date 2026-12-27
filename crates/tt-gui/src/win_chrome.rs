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
