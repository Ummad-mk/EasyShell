use std::os::windows::ffi::OsStrExt;

use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{PCWSTR, w};

pub fn arm() {
    std::thread::spawn(|| {
        let guard = rf_win::taskbar_hide::guard_next_to_exe();
        if !guard.file_name().is_some_and(rf_win::taskbar_hide::is_guard_filename) {
            show_error("Extract easyshell-shellguard.exe next to EasySpace and the Hub.");
            return;
        }
        let path: Vec<u16> = guard.as_os_str().encode_wide().chain([0]).collect();
        let mut launch = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(path.as_ptr()),
            lpVerb: w!("runas"),
            lpParameters: w!("--diagnose-wake"),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(error) = unsafe { ShellExecuteExW(&mut launch) }
            && error.code().0 as u32 != 0x8007_04c7
        {
            show_error(&format!("Could not start the wake recorder. {error}"));
        }
    });
}

pub fn open_reports() {
    std::thread::spawn(|| {
        let result = (|| -> anyhow::Result<()> {
            let path = rf_shellguard::paths::wake_reports_dir().ok_or_else(|| anyhow::anyhow!("The local reports folder is unavailable."))?;
            std::fs::create_dir_all(&path)?;
            rf_win::shell::open(&path)
        })();
        if let Err(error) = result {
            show_error(&error.to_string());
        }
    });
}

fn show_error(text: &str) {
    let message: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(message.as_ptr()), w!("EasySpace wake diagnostics"), MB_ICONERROR);
    }
}
