//! Per-user Windows sign-in auto-start management for EasyShell.
//!
//! Uses a zero-delay Windows Task Scheduler `LogonTrigger` (`EasyShellStartup`, `<Delay>PT0S</Delay>`,
//! above-normal scheduling priority) instead of Explorer's `HKCU\...\Run` queue, which Windows
//! throttles and serializes for 45–120 seconds behind cloud/Electron startup apps. Falls back to
//! `HKCU\...\Run` only if Task Scheduler creation is blocked by policy.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "EasyShell";
const LEGACY_VALUE_NAME: &str = "EasyDock";

const TASK_NAME: &str = "EasyShellStartup";
const TASKCACHE_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\EasyShellStartup";
const STATE_SUBKEY: &str = r"Software\EasyShell\Autostart";
const STATE_TARGET_VALUE: &str = "TaskTarget";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn clean_path_str(exe: &Path) -> String {
    let raw = exe.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"');
    trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed).to_string()
}

/// Formats an executable path as a quoted Windows `Run` command line, stripping any `\\?\` prefix.
pub fn quote_command(exe: &Path) -> String {
    let clean = clean_path_str(exe);
    format!("\"{clean}\"")
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds the Windows Task Scheduler XML for an immediate (`PT0S`) interactive logon launch.
pub fn build_logon_task_xml(exe: &Path) -> String {
    let cmd = escape_xml(&clean_path_str(exe));
    let work_dir = exe
        .parent()
        .map(clean_path_str)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\n      <WorkingDirectory>{}</WorkingDirectory>", escape_xml(&s)))
        .unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
      <Delay>PT0S</Delay>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>LeastPrivilege</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>false</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <WakeToRun>false</WakeToRun>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>4</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{cmd}</Command>{work_dir}\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

/// Resolves the main dock executable (`EasyShell.exe` or `EasyDock.exe`) from the currently running binary.
/// When invoked from `EasyShellHub.exe` or `EasyDockHub.exe`, prefers a sibling dock executable in the same folder.
pub fn resolve_easydock_exe_from(current_exe: &Path) -> PathBuf {
    let file_name = current_exe.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let is_dock = file_name.eq_ignore_ascii_case("EasyShell.exe") || file_name.eq_ignore_ascii_case("EasyDock.exe");
    if !is_dock {
        for candidate in ["EasyShell.exe", "EasyDock.exe"] {
            let sibling = current_exe.with_file_name(candidate);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    current_exe.to_path_buf()
}

fn read_reg_value(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sub = wide_null(subkey);
    let val = wide_null(value_name);
    let mut hkey = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), None, KEY_QUERY_VALUE, &mut hkey) };
    if opened != ERROR_SUCCESS {
        return None;
    }
    let mut kind = REG_VALUE_TYPE::default();
    let mut bytes = 0u32;
    let st = unsafe { RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, Some(&mut kind), None, Some(&mut bytes)) };
    if st != ERROR_SUCCESS || bytes < 2 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize + 1) / 2];
    let mut read_bytes = bytes;
    let st2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut read_bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if st2 != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn write_reg_value(subkey: &str, value_name: &str, data: &str) -> Result<(), String> {
    let sub = wide_null(subkey);
    let val = wide_null(value_name);
    let wide_data = wide_null(data);
    let raw_bytes: &[u8] = unsafe { std::slice::from_raw_parts(wide_data.as_ptr().cast::<u8>(), wide_data.len() * 2) };
    let mut hkey = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if created != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW({subkey}) failed with code {}", created.0));
    }
    let written = unsafe { RegSetValueExW(hkey, PCWSTR(val.as_ptr()), None, REG_SZ, Some(raw_bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if written != ERROR_SUCCESS {
        return Err(format!("RegSetValueExW({value_name}) failed with code {}", written.0));
    }
    Ok(())
}

fn read_run_value(value_name: &str) -> Option<String> {
    read_reg_value(HKEY_CURRENT_USER, RUN_SUBKEY, value_name)
}

fn has_scheduled_task() -> bool {
    let sub = wide_null(TASKCACHE_SUBKEY);
    let mut hkey = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(sub.as_ptr()), None, KEY_QUERY_VALUE, &mut hkey) };
    if opened == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return true;
    }
    false
}

fn extract_exe_path(cmd: &str) -> &str {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or(rest)
    } else {
        trimmed.split_whitespace().next().unwrap_or(trimmed)
    }
}

/// Returns whether EasyShell / EasyDock is currently registered to start automatically at Windows sign-in
/// AND the registered executable still exists on disk.
pub fn is_enabled() -> bool {
    if has_scheduled_task() {
        return match read_reg_value(HKEY_CURRENT_USER, STATE_SUBKEY, STATE_TARGET_VALUE) {
            Some(target) => Path::new(extract_exe_path(&target)).is_file(),
            None => true,
        };
    }
    for key in [VALUE_NAME, LEGACY_VALUE_NAME] {
        if let Some(cmd) = read_run_value(key) {
            let exe = extract_exe_path(&cmd);
            if Path::new(exe).is_file() {
                return true;
            }
        }
    }
    false
}

/// If auto-start is already enabled (under Task Scheduler or legacy `HKCU\...\Run`), asynchronously
/// upgrades or updates it to the zero-delay `LogonTrigger` task pointing at the currently running executable.
pub fn refresh_if_enabled() {
    let legacy = read_run_value(VALUE_NAME).is_some() || read_run_value(LEGACY_VALUE_NAME).is_some();
    let has_task = has_scheduled_task();
    if !legacy && !has_task {
        return;
    }
    let current = std::env::current_exe().ok().map(|p| clean_path_str(&resolve_easydock_exe_from(&p)));
    let recorded = read_reg_value(HKEY_CURRENT_USER, STATE_SUBKEY, STATE_TARGET_VALUE);
    if !legacy && has_task && current.is_some() && recorded == current {
        return;
    }
    let _ = std::thread::Builder::new().name("easyshell-autostart-sync".into()).spawn(|| {
        if let Err(e) = set_enabled(true) {
            log::warn!("autostart: background migration/refresh failed: {e}");
        }
    });
}

fn delete_run_value(hkey: HKEY, name: &str) -> Result<(), String> {
    let val = wide_null(name);
    let deleted = unsafe { RegDeleteValueW(hkey, PCWSTR(val.as_ptr())) };
    if deleted == ERROR_SUCCESS || deleted == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteValueW({name}) failed with code {}", deleted.0))
    }
}

fn delete_hkcu_value(subkey: &str, name: &str) -> Result<(), String> {
    let sub = wide_null(subkey);
    let mut hkey = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_SET_VALUE, &mut hkey) };
    if opened == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if opened != ERROR_SUCCESS {
        return Err(format!("RegOpenKeyExW({subkey}) failed with code {}", opened.0));
    }
    let r = delete_run_value(hkey, name);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    r
}

fn clear_run_entries() -> Result<(), String> {
    let sub = wide_null(RUN_SUBKEY);
    let mut hkey = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_SET_VALUE, &mut hkey) };
    if opened == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if opened != ERROR_SUCCESS {
        return Err(format!("RegOpenKeyExW(Run) failed with code {}", opened.0));
    }
    let r1 = delete_run_value(hkey, VALUE_NAME);
    let r2 = delete_run_value(hkey, LEGACY_VALUE_NAME);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    r1.and(r2)
}

fn register_scheduled_task(target: &Path) -> Result<(), String> {
    let xml = build_logon_task_xml(target);
    let utf16: Vec<u16> = std::iter::once(0xFEFF).chain(xml.encode_utf16()).collect();
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(utf16.as_ptr().cast::<u8>(), utf16.len() * 2) };
    let tmp = std::env::temp_dir().join(format!("easyshell_startup_{}.xml", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("write task xml failed: {e}"))?;
    let xml_arg = tmp.to_string_lossy().into_owned();
    let out = Command::new("schtasks.exe")
        .args(["/Create", "/TN", TASK_NAME, "/XML", &xml_arg, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = std::fs::remove_file(&tmp);
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let msg = if err.is_empty() { String::from_utf8_lossy(&o.stdout).trim().to_string() } else { err };
            Err(format!("schtasks /Create failed ({:?}): {msg}", o.status.code()))
        }
        Err(e) => Err(format!("spawn schtasks.exe failed: {e}")),
    }
}

fn delete_scheduled_task() {
    if !has_scheduled_task() {
        return;
    }
    let _ = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Enables or disables launching EasyShell automatically at Windows sign-in.
pub fn set_enabled(enable: bool) -> Result<(), String> {
    if enable {
        let current = std::env::current_exe().map_err(|e| format!("could not locate current executable: {e}"))?;
        let target = resolve_easydock_exe_from(&current);
        let clean = clean_path_str(&target);
        match register_scheduled_task(&target) {
            Ok(()) => {
                let _ = write_reg_value(STATE_SUBKEY, STATE_TARGET_VALUE, &clean);
                let _ = clear_run_entries();
                Ok(())
            }
            Err(task_err) => {
                log::warn!("autostart: Task Scheduler registration failed ({task_err}); falling back to HKCU Run");
                let cmd = quote_command(&target);
                write_reg_value(RUN_SUBKEY, VALUE_NAME, &cmd)?;
                let _ = delete_hkcu_value(RUN_SUBKEY, LEGACY_VALUE_NAME);
                Ok(())
            }
        }
    } else {
        delete_scheduled_task();
        let _ = delete_hkcu_value(STATE_SUBKEY, STATE_TARGET_VALUE);
        clear_run_entries()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_command_wraps_path_with_spaces_and_strips_verbatim() {
        let p = Path::new(r"\\?\C:\Program Files\EasyShell\EasyShell.exe");
        assert_eq!(quote_command(p), "\"C:\\Program Files\\EasyShell\\EasyShell.exe\"");
    }

    #[test]
    fn build_logon_task_xml_sets_zero_delay_and_escapes_chars() {
        let p = Path::new(r"\\?\D:\Apps & Tools\EasyShell\EasyShell.exe");
        let xml = build_logon_task_xml(p);
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<Delay>PT0S</Delay>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Command>D:\\Apps &amp; Tools\\EasyShell\\EasyShell.exe</Command>"));
        assert!(xml.contains("<WorkingDirectory>D:\\Apps &amp; Tools\\EasyShell</WorkingDirectory>"));
    }

    #[test]
    fn resolve_easydock_exe_prefers_sibling_when_running_hub() {
        let dir = std::env::temp_dir().join(format!("easyshell_autostart_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dock = dir.join("EasyShell.exe");
        let hub = dir.join("EasyShellHub.exe");
        std::fs::write(&dock, b"").expect("create fake EasyShell.exe");
        std::fs::write(&hub, b"").expect("create fake EasyShellHub.exe");

        assert_eq!(resolve_easydock_exe_from(&hub), dock);
        assert_eq!(resolve_easydock_exe_from(&dock), dock);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
