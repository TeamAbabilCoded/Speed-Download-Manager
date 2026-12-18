// OS helpers (Windows-first, with fallbacks so the app also builds on Linux for testing)
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn shutdown_pc() {
    #[cfg(windows)]
    {
        let _ = hidden(Command::new("shutdown").args(["/s", "/t", "60", "/c", "Speed Download Manager: semua unduhan selesai. Komputer akan dimatikan dalam 60 detik."])).spawn();
    }
    #[cfg(not(windows))]
    {
        eprintln!("[shutdown requested]");
    }
}

pub fn cancel_shutdown() {
    #[cfg(windows)]
    {
        let _ = hidden(Command::new("shutdown").arg("/a")).spawn();
    }
}

pub fn open_path(p: &Path) {
    #[cfg(windows)]
    {
        let _ = hidden(Command::new("cmd").arg("/C").arg("start").arg("").arg(p)).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(p).spawn();
    }
}

pub fn open_url(u: &str) {
    #[cfg(windows)]
    {
        let _ = hidden(Command::new("rundll32").args(["url.dll,FileProtocolHandler", u])).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(u).spawn();
    }
}

pub fn show_in_folder(file: &Path, dir: &Path) {
    #[cfg(windows)]
    {
        if file.exists() {
            let mut arg = std::ffi::OsString::from("/select,");
            arg.push(file.as_os_str());
            let _ = Command::new("explorer").arg(arg).spawn();
        } else {
            let _ = Command::new("explorer").arg(dir).spawn();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        let _ = Command::new("xdg-open").arg(dir).spawn();
    }
}

pub fn pick_folder(start: &str) -> Option<String> {
    #[cfg(windows)]
    {
        rfd::FileDialog::new()
            .set_directory(start)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = start;
        None
    }
}

/// Hide the main window to the system tray (or bring it back).
/// The window stays "alive" (fully transparent, click-through, not in taskbar / Alt+Tab)
/// so the app keeps running and can still open IDM-style pop-ups.
pub fn set_main_hidden(hwnd: isize, hide: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        if h.is_null() {
            return;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if hide {
            let nex = (ex | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) & !WS_EX_APPWINDOW;
            ShowWindow(h, SW_HIDE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, nex as isize);
            SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
            ShowWindow(h, SW_SHOWNOACTIVATE);
        } else {
            let nex = (ex & !(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)) | WS_EX_APPWINDOW;
            ShowWindow(h, SW_HIDE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, nex as isize);
            ShowWindow(h, SW_SHOW);
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            SetForegroundWindow(h);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, hide);
    }
}

pub fn set_autostart(on: bool) {
    #[cfg(windows)]
    {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let val = format!("\"{}\" --minimized", exe.display());
                let _ = hidden(Command::new("reg").args(["add", key, "/v", "SpeedDownloadManager", "/t", "REG_SZ", "/d", &val, "/f"])).spawn();
            }
        } else {
            let _ = hidden(Command::new("reg").args(["delete", key, "/v", "SpeedDownloadManager", "/f"])).spawn();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}

pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub fn set_clipboard(t: &str) {
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(t.to_string());
    }
}
