//! Non-admin Screen Time & foreground activity aggregator with JSON persistence under `%LOCALAPPDATA%\EasyDock\screentime.json`.
//!
//! Tracks active foreground application usage while input is active (`GetLastInputInfo` idle < 60s),
//! aggregating 24 hourly buckets and per-app totals for the macOS-style Screen Time Notification Center widget.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::PWSTR;

const IDLE_CUTOFF_MS: u64 = 60_000;
const TICK_SECS: u32 = 15;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayUsage {
    pub date_key: String,
    pub total_secs: u32,
    pub hourly_secs: [u32; 24],
    pub apps_secs: HashMap<String, u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreData {
    pub days: HashMap<String, DayUsage>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppUsage {
    pub name: String,
    pub exe_name: String,
    pub minutes: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenTimeSnapshot {
    pub total_minutes: u32,
    pub hourly_minutes: [u8; 24],
    pub top_apps: Vec<AppUsage>,
    pub delta_vs_yesterday_pct: Option<i16>,
    pub user_label: String,
}

#[derive(Default)]
struct EngineState {
    data: StoreData,
    dirty_ticks: u32,
    started: bool,
}

static STATE: OnceLock<Mutex<EngineState>> = OnceLock::new();

fn state_lock() -> &'static Mutex<EngineState> {
    STATE.get_or_init(|| {
        let data = load_store();
        Mutex::new(EngineState { data, dirty_ticks: 0, started: false })
    })
}

fn store_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("EasyDock").join("screentime.json"))
}

fn load_store() -> StoreData {
    store_path().map_or_else(StoreData::default, |p| load_from(&p))
}

/// The history in `path`. A file that cannot be understood is kept aside: the next save would otherwise replace the whole history
/// with an empty one.
fn load_from(path: &std::path::Path) -> StoreData {
    let Ok(text) = std::fs::read_to_string(path) else { return StoreData::default() };
    serde_json::from_str::<StoreData>(&text).unwrap_or_else(|e| {
        log::warn!("screen time: the history cannot be understood, it is kept aside: {e}");
        rf_core::backup_corrupt(path);
        StoreData::default()
    })
}

fn save_store(data: &StoreData) {
    let Some(path) = store_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(data) {
        let _ = rf_core::write_atomic(&path, json.as_bytes());
    }
}

pub fn friendly_app_name(exe_name: &str) -> String {
    let stem = exe_name.trim().trim_end_matches(".exe").trim_end_matches(".EXE");
    let low = stem.to_ascii_lowercase();
    match low.as_str() {
        "chrome" => "Google Chrome".into(),
        "msedge" => "Microsoft Edge".into(),
        "firefox" => "Firefox".into(),
        "code" => "VS Code".into(),
        "explorer" => "Finder / Explorer".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "spotify" => "Spotify".into(),
        "discord" => "Discord".into(),
        "easyshell" | "easydock" => "EasyShell".into(),
        "easyshellhub" | "easydockhub" => "EasyShell Hub".into(),
        _ => {
            let mut ch = stem.chars();
            match ch.next() {
                None => "Windows".into(),
                Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
            }
        }
    }
}

fn active_foreground_exe() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(proc_h);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        std::path::Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }
}

fn user_idle_ms() -> u64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !GetLastInputInfo(&mut lii).as_bool() {
            return 0;
        }
        let now = GetTickCount64();
        let now32 = now as u32;
        now32.wrapping_sub(lii.dwTime) as u64
    }
}

pub fn record_sample(data: &mut StoreData, today: &str, hour: u8, exe_name: &str, secs: u32, idle: bool) {
    if idle || exe_name.trim().is_empty() || secs == 0 {
        return;
    }
    let day = data.days.entry(today.to_string()).or_insert_with(|| DayUsage {
        date_key: today.to_string(),
        total_secs: 0,
        hourly_secs: [0; 24],
        apps_secs: HashMap::new(),
    });
    day.total_secs = day.total_secs.saturating_add(secs);
    let h_idx = (hour as usize).min(23);
    day.hourly_secs[h_idx] = day.hourly_secs[h_idx].saturating_add(secs);
    let entry = day.apps_secs.entry(exe_name.to_ascii_lowercase()).or_insert(0);
    *entry = entry.saturating_add(secs);

    // Keep at most 14 days of history.
    if data.days.len() > 14 {
        let mut keys: Vec<String> = data.days.keys().cloned().collect();
        keys.sort();
        for old in keys.into_iter().take(data.days.len().saturating_sub(14)) {
            data.days.remove(&old);
        }
    }
}

/// `now` is the hour and minute it is: today so far is compared with yesterday up to the same time, not with all of yesterday.
pub fn snapshot_for_day(data: &StoreData, today: &str, yesterday: Option<&str>, now: (u8, u8)) -> ScreenTimeSnapshot {
    let user_label = std::env::var("USERNAME").unwrap_or_else(|_| "User".into());
    let Some(day) = data.days.get(today) else {
        return ScreenTimeSnapshot { user_label, ..Default::default() };
    };
    let total_minutes = day.total_secs / 60;
    let mut hourly_minutes = [0u8; 24];
    for (i, secs) in day.hourly_secs.iter().enumerate() {
        hourly_minutes[i] = (*secs / 60).min(60) as u8;
    }
    let mut apps: Vec<(String, u32)> = day.apps_secs.iter().map(|(k, v)| (k.clone(), *v / 60)).collect();
    apps.retain(|(_, m)| *m > 0);
    apps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_apps = apps
        .into_iter()
        .take(4)
        .map(|(exe, minutes)| AppUsage {
            name: friendly_app_name(&exe),
            exe_name: exe,
            minutes,
        })
        .collect();

    let delta_vs_yesterday_pct = yesterday.and_then(|yk| data.days.get(yk)).and_then(|yd| {
        let hour = usize::from(now.0.min(23));
        let by_now = yd.hourly_secs[..hour].iter().sum::<u32>() + yd.hourly_secs[hour] * u32::from(now.1.min(59)) / 60;
        if by_now < 300 {
            return None;
        }
        let diff = day.total_secs as f32 - by_now as f32;
        Some(((diff / by_now as f32) * 100.0).round() as i16)
    });

    ScreenTimeSnapshot {
        total_minutes,
        hourly_minutes,
        top_apps,
        delta_vs_yesterday_pct,
        user_label,
    }
}

fn day_keys() -> (String, String) {
    let now = chrono::Local::now().date_naive();
    let yest = now.pred_opt().unwrap_or(now);
    (now.format("%Y-%m-%d").to_string(), yest.format("%Y-%m-%d").to_string())
}

/// Ensures the background lightweight 15s sampler is running (pauses automatically when system is suspended).
pub fn ensure_started() {
    let mut st = state_lock().lock().unwrap_or_else(|p| p.into_inner());
    if st.started {
        return;
    }
    st.started = true;
    drop(st);

    let _ = std::thread::Builder::new().name("rf-screentime".into()).spawn(|| {
        crate::power_lifecycle::apply_eco_qos();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(TICK_SECS as u64));
            if crate::power_lifecycle::is_suspended() {
                crate::power_lifecycle::wait_while_suspended(std::time::Duration::from_secs(60));
                continue;
            }
            let idle = user_idle_ms() >= IDLE_CUTOFF_MS;
            let Some(exe) = (!idle).then(active_foreground_exe).flatten() else { continue };
            let lt = crate::dock::clock::local_time();
            let today = format!("{:04}-{:02}-{:02}", lt.year, lt.month, lt.day);
            let snapshot_to_save = {
                let mut st = state_lock().lock().unwrap_or_else(|p| p.into_inner());
                record_sample(&mut st.data, &today, lt.hour, &exe, TICK_SECS, false);
                st.dirty_ticks += 1;
                if st.dirty_ticks >= 20 {
                    st.dirty_ticks = 0;
                    Some(st.data.clone())
                } else {
                    None
                }
            };
            if let Some(data) = snapshot_to_save {
                save_store(&data);
            }
        }
    });
}

/// Returns current Screen Time snapshot for UI widgets.
pub fn snapshot() -> ScreenTimeSnapshot {
    ensure_started();
    let (today, yest) = day_keys();
    let now = chrono::Local::now();
    let now = (chrono::Timelike::hour(&now) as u8, chrono::Timelike::minute(&now) as u8);
    let st = state_lock().lock().unwrap_or_else(|p| p.into_inner());
    snapshot_for_day(&st.data, &today, Some(&yest), now)
}

#[cfg(test)]
mod tests {
    use super::{StoreData, record_sample, snapshot_for_day};

    #[test]
    fn today_is_compared_with_yesterday_up_to_the_same_time() {
        let mut store = StoreData::default();
        record_sample(&mut store, "2026-12-21", 8, "code.exe", 1200, false);
        record_sample(&mut store, "2026-12-21", 9, "code.exe", 1200, false);
        record_sample(&mut store, "2026-12-21", 20, "code.exe", 3600, false);
        record_sample(&mut store, "2026-12-22", 8, "code.exe", 1800, false);
        // at 9:30 yesterday stood at 20 minutes of 8 o'clock and half of the 20 of 9 o'clock: 30 minutes, as today
        let snap = snapshot_for_day(&store, "2026-12-22", Some("2026-12-21"), (9, 30));
        assert_eq!(snap.delta_vs_yesterday_pct, Some(0));
    }

    #[test]
    fn screen_time_accumulates_hourly_buckets_ignores_idle_and_ranks_top_apps() {
        let mut store = StoreData::default();
        for _ in 0..8 {
            record_sample(&mut store, "2026-12-22", 10, "code.exe", 15, false);
        }
        for _ in 0..4 {
            record_sample(&mut store, "2026-12-22", 10, "chrome.exe", 15, false);
        }
        // AFK sample must be ignored completely
        record_sample(&mut store, "2026-12-22", 11, "chrome.exe", 600, true);

        let snap = snapshot_for_day(&store, "2026-12-22", None, (12, 0));
        assert_eq!(snap.total_minutes, 3);
        assert_eq!(snap.hourly_minutes[10], 3);
        assert_eq!(snap.hourly_minutes[11], 0);
        assert_eq!(snap.top_apps[0].name, "VS Code");
        assert_eq!(snap.top_apps[0].minutes, 2);
        assert_eq!(snap.top_apps[1].name, "Google Chrome");
        assert_eq!(snap.top_apps[1].minutes, 1);
    }
}
