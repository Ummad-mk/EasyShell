//! Secondary cultural calendar conversions (Islamic Hijri civil & Persian Solar Jalali)
//! for EasyShell's Calendar panel. Zero external dependencies.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AltDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

const HIJRI_MONTHS: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi' al-Awwal",
    "Rabi' al-Thani",
    "Jumada al-Ula",
    "Jumada al-Thani",
    "Rajab",
    "Sha'ban",
    "Ramadan",
    "Shawwal",
    "Dhu al-Qi'dah",
    "Dhu al-Hijjah",
];

const JALALI_MONTHS: [&str; 12] = [
    "Farvardin",
    "Ordibehesht",
    "Khordad",
    "Tir",
    "Mordad",
    "Shahrivar",
    "Mehr",
    "Aban",
    "Azar",
    "Dey",
    "Bahman",
    "Esfand",
];

/// Converts a Gregorian date to Julian Day Number (integer, valid for modern dates).
fn gregorian_to_jdn(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64;
    let m = month as i64;
    let d = day as i64;
    let a = (14 - m) / 12;
    let y2 = y + 4800 - a;
    let m2 = m + 12 * a - 3;
    d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045
}

/// Converts a Gregorian date to the tabular civil Islamic (Hijri) calendar.
pub fn to_hijri(year: i32, month: u8, day: u8) -> AltDate {
    let jd = gregorian_to_jdn(year, month, day);
    let l = jd - 1948440 + 10632;
    let n = (l - 1) / 10631;
    let l = l - 10631 * n + 354;
    let j = ((10985 - l) / 5316) * ((50 * l) / 17719) + (l / 5670) * ((43 * l) / 15238);
    let l = l - ((30 - j) / 15) * ((17719 * j) / 50) - (j / 16) * ((15238 * j) / 43) + 29;
    let h_month = (24 * l) / 709;
    let h_day = l - (709 * h_month) / 24;
    let h_year = 30 * n + j - 30;
    AltDate { year: h_year as i32, month: h_month.clamp(1, 12) as u8, day: h_day.clamp(1, 30) as u8 }
}

/// Formats a Hijri date as e.g. `"22 Rajab 1448"`.
pub fn format_hijri(year: i32, month: u8, day: u8) -> String {
    let d = to_hijri(year, month, day);
    format!("{} {} {}", d.day, HIJRI_MONTHS[(d.month - 1) as usize], d.year)
}

/// Converts a Gregorian date to the Persian Solar Hijri (Jalali) calendar.
pub fn to_jalali(gy: i32, gm: u8, gd: u8) -> AltDate {
    const G_DAYS_IN_MONTH: [i32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let gy2 = if gm > 2 { gy + 1 } else { gy };
    let mut days = 355_666 + (365 * gy) + ((gy2 + 3) / 4) - ((gy2 + 99) / 100) + ((gy2 + 399) / 400) + gd as i32 + G_DAYS_IN_MONTH[(gm - 1) as usize];
    let mut jy = -1595 + (33 * (days / 12053));
    days %= 12053;
    jy += 4 * (days / 1461);
    days %= 1461;
    if days > 365 {
        jy += (days - 1) / 365;
        days = (days - 1) % 365;
    }
    let (jm, jd) = if days < 186 {
        (1 + days / 31, 1 + (days % 31))
    } else {
        (7 + (days - 186) / 30, 1 + ((days - 186) % 30))
    };
    AltDate { year: jy, month: jm.clamp(1, 12) as u8, day: jd.clamp(1, 31) as u8 }
}

/// Formats a Jalali date as e.g. `"10 Dey 1405"`.
pub fn format_jalali(year: i32, month: u8, day: u8) -> String {
    let d = to_jalali(year, month, day);
    format!("{} {} {}", d.day, JALALI_MONTHS[(d.month - 1) as usize], d.year)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_gregorian_dates_to_hijri_and_jalali() {
        // Nowruz 2026: 2026-03-21 == 1 Farvardin 1405
        assert_eq!(to_jalali(2026, 3, 21), AltDate { year: 1405, month: 1, day: 1 });
        assert_eq!(format_jalali(2026, 3, 21), "1 Farvardin 1405");
        // Civil Hijri sanity: 2026-12-31 falls in Rajab 1448 (tabular).
        let h = to_hijri(2026, 12, 31);
        assert_eq!(h.year, 1448);
        assert!((6..=8).contains(&h.month));
        assert!(format_hijri(2026, 12, 31).contains("1448"));
    }
}
