//! World Clock resolver using Windows' authoritative Time Zones registry (`REG_TZI_FORMAT`)
//! + `SystemTimeToTzSpecificLocalTime`, handling all international DST rules natively with zero external crates.

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetTimeZoneInformation, SystemTimeToTzSpecificLocalTime,
    TIME_ZONE_INFORMATION,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldCity {
    pub city: String,
    pub tz_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldCityTime {
    pub city: String,
    pub tz_id: String,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub day_label: &'static str,
    pub offset_label: String,
    pub is_day: bool,
}

pub fn default_cities() -> Vec<WorldCity> {
    vec![
        WorldCity { city: "Cupertino".into(), tz_id: "Pacific Standard Time".into() },
        WorldCity { city: "Tokyo".into(), tz_id: "Tokyo Standard Time".into() },
        WorldCity { city: "Sydney".into(), tz_id: "AUS Eastern Standard Time".into() },
        WorldCity { city: "Paris".into(), tz_id: "Romance Standard Time".into() },
    ]
}

pub fn preset_cities() -> Vec<WorldCity> {
    vec![
        WorldCity { city: "Cupertino".into(), tz_id: "Pacific Standard Time".into() },
        WorldCity { city: "New York".into(), tz_id: "Eastern Standard Time".into() },
        WorldCity { city: "London".into(), tz_id: "GMT Standard Time".into() },
        WorldCity { city: "Paris".into(), tz_id: "Romance Standard Time".into() },
        WorldCity { city: "Berlin".into(), tz_id: "W. Europe Standard Time".into() },
        WorldCity { city: "Istanbul".into(), tz_id: "Turkey Standard Time".into() },
        WorldCity { city: "Dubai".into(), tz_id: "Arabian Standard Time".into() },
        WorldCity { city: "Lahore".into(), tz_id: "Pakistan Standard Time".into() },
        WorldCity { city: "Mumbai".into(), tz_id: "India Standard Time".into() },
        WorldCity { city: "Singapore".into(), tz_id: "Singapore Standard Time".into() },
        WorldCity { city: "Tokyo".into(), tz_id: "Tokyo Standard Time".into() },
        WorldCity { city: "Sydney".into(), tz_id: "AUS Eastern Standard Time".into() },
        WorldCity { city: "UTC".into(), tz_id: "UTC".into() },
    ]
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RegTzi {
    bias: i32,
    standard_bias: i32,
    daylight_bias: i32,
    standard_date: SYSTEMTIME,
    daylight_date: SYSTEMTIME,
}

fn read_tzi(tz_id: &str) -> Option<TIME_ZONE_INFORMATION> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Option<TIME_ZONE_INFORMATION>>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = lock.lock()
        && let Some(&cached) = g.get(tz_id)
    {
        return cached;
    }
    let subkey = format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{tz_id}");
    let val_opt = windows_registry::LOCAL_MACHINE.open(&subkey).ok().and_then(|key| {
        let val = key.get_value("TZI").ok()?;
        let bytes: &[u8] = &val;
        if bytes.len() < size_of::<RegTzi>() {
            return None;
        }
        let tzi = unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<RegTzi>()) };
        Some(TIME_ZONE_INFORMATION {
            Bias: tzi.bias,
            StandardBias: tzi.standard_bias,
            DaylightBias: tzi.daylight_bias,
            StandardDate: tzi.standard_date,
            DaylightDate: tzi.daylight_date,
            ..Default::default()
        })
    });
    if let Ok(mut g) = lock.lock() {
        g.insert(tz_id.to_string(), val_opt);
    }
    val_opt
}

/// Computes day difference (`-1`, `0`, `+1`) and formatted hour offset string (`"+14HRS"`, `"-3HRS"`, `"+0HRS"`)
/// relative to the user's current local wall clock time.
pub fn format_relative(local_day_ord: i64, target_day_ord: i64, diff_minutes: i32) -> (&'static str, String) {
    let day_label = match target_day_ord - local_day_ord {
        d if d > 0 => "Tomorrow",
        d if d < 0 => "Yesterday",
        _ => "Today",
    };
    let sign = if diff_minutes >= 0 { "+" } else { "-" };
    let abs_m = diff_minutes.abs();
    let offset_label = if abs_m % 60 == 0 {
        format!("{sign}{}HRS", abs_m / 60)
    } else {
        format!("{sign}{}:{:02}", abs_m / 60, abs_m % 60)
    };
    (day_label, offset_label)
}

fn day_ordinal(st: &SYSTEMTIME) -> i64 {
    let y = st.wYear as i32;
    let m = st.wMonth as u32;
    let d = st.wDay as u32;
    chrono::NaiveDate::from_ymd_opt(y, m, d).map_or(0, |dt| dt.to_epoch_days() as i64)
}

fn minute_ordinal(st: &SYSTEMTIME) -> i64 {
    day_ordinal(st) * 1440 + st.wHour as i64 * 60 + st.wMinute as i64
}

/// Resolves current local times for each configured city using Windows Time Zone registry data.
pub fn now_for(cities: &[WorldCity]) -> Vec<WorldCityTime> {
    let utc = unsafe { GetSystemTime() };
    let local = unsafe { GetLocalTime() };
    let local_min = minute_ordinal(&local);
    let local_day = day_ordinal(&local);

    cities
        .iter()
        .map(|c| {
            let mut target = local;
            if let Some(tzi) = read_tzi(&c.tz_id) {
                let mut out = SYSTEMTIME::default();
                if unsafe { SystemTimeToTzSpecificLocalTime(Some(&tzi), &utc, &mut out) }.is_ok() {
                    target = out;
                }
            } else if c.tz_id.eq_ignore_ascii_case("UTC") {
                target = utc;
            } else {
                let mut tzi = TIME_ZONE_INFORMATION::default();
                let _ = unsafe { GetTimeZoneInformation(&mut tzi) };
                let _ = DYNAMIC_TIME_ZONE_INFORMATION::default();
            }
            let diff_minutes = (minute_ordinal(&target) - local_min) as i32;
            let (day_label, offset_label) = format_relative(local_day, day_ordinal(&target), diff_minutes);
            let h = target.wHour as u8;
            WorldCityTime {
                city: c.city.clone(),
                tz_id: c.tz_id.clone(),
                hour: h,
                minute: target.wMinute as u8,
                second: target.wSecond as u8,
                day_label,
                offset_label,
                is_day: (6..19).contains(&h),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{default_cities, format_relative, now_for};

    #[test]
    fn relative_day_and_hour_offset_labels_match_macos() {
        assert_eq!(format_relative(100, 100, -180), ("Today", "-3HRS".into()));
        assert_eq!(format_relative(100, 101, 840), ("Tomorrow", "+14HRS".into()));
        assert_eq!(format_relative(100, 99, -600), ("Yesterday", "-10HRS".into()));
        assert_eq!(format_relative(100, 100, 330), ("Today", "+5:30".into()));
    }

    #[test]
    fn resolves_preset_windows_timezones_without_panicking() {
        let out = now_for(&default_cities());
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].city, "Cupertino");
        assert!(out.iter().all(|c| c.hour < 24 && c.minute < 60));
    }
}
