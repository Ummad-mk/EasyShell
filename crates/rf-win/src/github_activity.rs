//! Lightweight GitHub contribution connector for **EasyIsland**.
//!
//! Fetches real contribution counts off the UI thread with zero stored tokens:
//! 1. Preferred: `gh api graphql` (uses the user's existing GitHub CLI session, so private
//!    contributions are included when enabled in GitHub profile settings).
//! 2. Fallback: public contributions JSON via Windows' built-in `curl.exe` when a username is
//!    configured (`github-contributions-api.jogruber.de/v4/<user>?y=last`).
//!
//! Results are cached locally (`%LOCALAPPDATA%\EasyShell\github_activity.json`) so EasyIsland
//! renders the green 12×7 activity box instantaneously without stalling wake or the UI thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Number of days shown in EasyIsland's compact 12-week × 7-day heatmap grid.
pub const GRID_DAYS: usize = 84;
/// Disk cache TTL before background refresh triggers (20 minutes).
pub const CACHE_TTL_SECS: u64 = 20 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubDay {
    /// ISO date (`YYYY-MM-DD`).
    pub date: String,
    pub count: u32,
    /// Intensity bucket `0..=4` matching GitHub's green heatmap palette.
    pub level: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubActivity {
    pub username: String,
    /// Display label for the current month (e.g., `"Dec 2026"`).
    pub month_label: String,
    pub month_commits: u32,
    pub total_year_commits: u32,
    pub streak_days: u32,
    /// Most recent `GRID_DAYS` days in chronological order (`oldest ..= today`).
    pub days: Vec<GitHubDay>,
    pub updated_unix: u64,
}

impl GitHubActivity {
    pub fn is_fresh(&self, now_unix: u64) -> bool {
        self.updated_unix > 0 && now_unix.saturating_sub(self.updated_unix) < CACHE_TTL_SECS
    }
}

pub fn default_cache_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell").join("github_activity.json"))
}

pub fn load_cache() -> Option<GitHubActivity> {
    let path = default_cache_path()?;
    load_cache_from(&path)
}

pub fn load_cache_from(path: &Path) -> Option<GitHubActivity> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_cache(activity: &GitHubActivity) -> std::io::Result<()> {
    let Some(path) = default_cache_path() else {
        return Ok(());
    };
    save_cache_to(&path, activity)
}

pub fn save_cache_to(path: &Path, activity: &GitHubActivity) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(activity)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

fn month_label_from_ym(ym: &str) -> String {
    let (y, m) = ym.split_once('-').unwrap_or(("2026", "01"));
    let name = match m {
        "01" => "Jan",
        "02" => "Feb",
        "03" => "Mar",
        "04" => "Apr",
        "05" => "May",
        "06" => "Jun",
        "07" => "Jul",
        "08" => "Aug",
        "09" => "Sep",
        "10" => "Oct",
        "11" => "Nov",
        "12" => "Dec",
        _ => m,
    };
    format!("{name} {y}")
}

fn current_year_month() -> String {
    let now = chrono::Local::now();
    now.format("%Y-%m").to_string()
}

/// Computes intensity bucket `0..=4` from contribution count relative to the dataset max.
pub fn level_for_count(count: u32, max_count: u32) -> u8 {
    if count == 0 {
        return 0;
    }
    let m = max_count.max(1) as f32;
    let ratio = count as f32 / m;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.50 {
        2
    } else if ratio <= 0.75 {
        3
    } else {
        4
    }
}

/// Computes the current active commit streak ending on today (or yesterday if today is 0).
pub fn compute_streak(days: &[GitHubDay]) -> u32 {
    if days.is_empty() {
        return 0;
    }
    let mut idx = days.len() - 1;
    if days[idx].count == 0 {
        if idx == 0 {
            return 0;
        }
        idx -= 1;
    }
    let mut streak = 0u32;
    loop {
        if days[idx].count > 0 {
            streak += 1;
        } else {
            break;
        }
        if idx == 0 {
            break;
        }
        idx -= 1;
    }
    streak
}

/// Parses GitHub GraphQL `viewer` / `user` contributions JSON response.
pub fn parse_graphql_contributions(json: &str, current_ym: &str, now_unix: u64) -> Option<GitHubActivity> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let node = v
        .pointer("/data/viewer")
        .filter(|x| !x.is_null())
        .or_else(|| v.pointer("/data/user").filter(|x| !x.is_null()))?;
    let username = node.get("login")?.as_str()?.to_string();
    let cal = node.pointer("/contributionsCollection/contributionCalendar")?;
    let total_year = cal.get("totalContributions").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let weeks = cal.get("weeks")?.as_array()?;

    let mut all_days = Vec::new();
    let mut month_commits = 0u32;
    for w in weeks {
        let Some(cdays) = w.get("contributionDays").and_then(|x| x.as_array()) else {
            continue;
        };
        for d in cdays {
            let date = d.get("date").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let count = d.get("contributionCount").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let raw_level = d.get("contributionLevel").and_then(|x| x.as_str()).unwrap_or("");
            let level = match raw_level {
                "FIRST_QUARTILE" => 1,
                "SECOND_QUARTILE" => 2,
                "THIRD_QUARTILE" => 3,
                "FOURTH_QUARTILE" => 4,
                _ => 0,
            };
            if date.starts_with(current_ym) {
                month_commits = month_commits.saturating_add(count);
            }
            all_days.push(GitHubDay { date, count, level });
        }
    }
    if all_days.is_empty() {
        return None;
    }
    let streak_days = compute_streak(&all_days);
    let max_c = all_days.iter().map(|d| d.count).max().unwrap_or(0);
    for d in &mut all_days {
        if d.count > 0 && d.level == 0 {
            d.level = level_for_count(d.count, max_c);
        }
    }
    let start = all_days.len().saturating_sub(GRID_DAYS);
    let grid = all_days.split_off(start);
    Some(GitHubActivity {
        username,
        month_label: month_label_from_ym(current_ym),
        month_commits,
        total_year_commits: total_year,
        streak_days,
        days: grid,
        updated_unix: now_unix,
    })
}

/// Parses public `github-contributions-api.jogruber.de/v4/<user>?y=last` JSON response.
pub fn parse_public_contributions(
    json: &str,
    username: &str,
    current_ym: &str,
    now_unix: u64,
) -> Option<GitHubActivity> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let total_year = v
        .get("total")
        .and_then(|t| t.get("lastYear"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0) as u32;
    let arr = v.get("contributions")?.as_array()?;
    let mut all_days = Vec::with_capacity(arr.len());
    let mut month_commits = 0u32;
    for d in arr {
        let date = d.get("date").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let count = d.get("count").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let level = d.get("level").and_then(|x| x.as_u64()).unwrap_or(0).min(4) as u8;
        if date.starts_with(current_ym) {
            month_commits = month_commits.saturating_add(count);
        }
        all_days.push(GitHubDay { date, count, level });
    }
    if all_days.is_empty() {
        return None;
    }
    let streak_days = compute_streak(&all_days);
    let start = all_days.len().saturating_sub(GRID_DAYS);
    let grid = all_days.split_off(start);
    let computed_year = if total_year > 0 {
        total_year
    } else {
        grid.iter().map(|d| d.count).sum()
    };
    Some(GitHubActivity {
        username: username.to_string(),
        month_label: month_label_from_ym(current_ym),
        month_commits,
        total_year_commits: computed_year,
        streak_days,
        days: grid,
        updated_unix: now_unix,
    })
}

fn silent_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Locates `gh.exe` even when launched from Explorer without full shell PATH.
fn find_gh_executable() -> Option<PathBuf> {
    if let Ok(out) = silent_cmd("where.exe").arg("gh").output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = stdout.lines().map(str::trim).find(|s| !s.is_empty()) {
            let p = PathBuf::from(first);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let candidates = [
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("GitHub CLI").join("gh.exe")),
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs").join("GitHub CLI").join("gh.exe")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

/// Reads the user's configured GitHub handle from `hosts.yml` (`gh auth login`) or `git config github.user`.
pub fn detect_github_username() -> Option<String> {
    let hosts_paths = [
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GitHub CLI").join("hosts.yml")),
        std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".config").join("gh").join("hosts.yml")),
    ];
    for p in hosts_paths.into_iter().flatten() {
        if let Ok(text) = std::fs::read_to_string(&p) {
            for line in text.lines() {
                if let Some(u) = line.trim().strip_prefix("user:") {
                    let clean = u.trim().trim_matches(['"', '\'']);
                    if !clean.is_empty() {
                        return Some(clean.to_string());
                    }
                }
            }
        }
    }
    if let Ok(out) = silent_cmd("git").args(["config", "--global", "github.user"]).output()
        && out.status.success()
    {
        let u = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !u.is_empty() {
            return Some(u);
        }
    }
    None
}

fn fetch_via_gh(username: Option<&str>, ym: &str, now_unix: u64) -> Result<GitHubActivity, String> {
    let gh_bin = find_gh_executable().ok_or_else(|| "no_gh".to_string())?;
    let clean = username.map(str::trim).filter(|s| !s.is_empty());
    let query = match clean {
        Some(u) => format!(
            "query {{ user(login: \"{}\") {{ login contributionsCollection {{ contributionCalendar {{ totalContributions weeks {{ contributionDays {{ date contributionCount contributionLevel }} }} }} }} }} }}",
            u.replace(['"', '\\'], "")
        ),
        None => "query { viewer { login contributionsCollection { contributionCalendar { totalContributions weeks { contributionDays { date contributionCount contributionLevel } } } } } }".to_string(),
    };
    let out = silent_cmd(&gh_bin.to_string_lossy())
        .args(["api", "graphql", "-f", &format!("query={query}")])
        .output()
        .map_err(|_| "no_gh".to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_graphql_contributions(&stdout, ym, now_unix).ok_or_else(|| "Unexpected GitHub GraphQL response".into())
}

fn extract_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let idx = tag.find(&needle)?;
    let rest = &tag[idx + needle.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Parses GitHub's official `https://github.com/users/<user>/contributions` HTML fragment.
pub fn parse_github_contributions_html(
    html: &str,
    username: &str,
    current_ym: &str,
    now_unix: u64,
) -> Option<GitHubActivity> {
    use std::collections::HashMap;

    let mut counts_by_id: HashMap<String, u32> = HashMap::new();
    let mut scan = html;
    while let Some(start) = scan.find("<tool-tip ") {
        let rest = &scan[start..];
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let Some(close) = rest[tag_end + 1..].find("</tool-tip>") else {
            break;
        };
        let tag = &rest[..tag_end];
        let text = rest[tag_end + 1..tag_end + 1 + close].trim();
        if let Some(id) = extract_attr(tag, "for") {
            let count = text
                .split_whitespace()
                .next()
                .and_then(|tok| tok.replace(',', "").parse::<u32>().ok())
                .unwrap_or(0);
            counts_by_id.insert(id.to_string(), count);
        }
        scan = &rest[tag_end + 1 + close..];
    }

    let mut all_days: Vec<GitHubDay> = Vec::new();
    let mut td_scan = html;
    while let Some(start) = td_scan.find("<td ") {
        let rest = &td_scan[start..];
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..tag_end];
        if let Some(date) = extract_attr(tag, "data-date") {
            let level = extract_attr(tag, "data-level")
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(0)
                .min(4);
            let id = extract_attr(tag, "id");
            let count = id
                .and_then(|k| counts_by_id.get(k).copied())
                .unwrap_or_else(|| if level > 0 { level as u32 } else { 0 });
            all_days.push(GitHubDay { date: date.to_string(), count, level });
        }
        td_scan = &rest[tag_end + 1..];
    }

    if all_days.is_empty() {
        return None;
    }
    all_days.sort_by(|a, b| a.date.cmp(&b.date));
    let month_commits: u32 = all_days
        .iter()
        .filter(|d| d.date.starts_with(current_ym))
        .map(|d| d.count)
        .fold(0u32, u32::saturating_add);
    let total_sum: u32 = all_days.iter().map(|d| d.count).fold(0u32, u32::saturating_add);
    let streak_days = compute_streak(&all_days);
    let start = all_days.len().saturating_sub(GRID_DAYS);
    let grid = all_days.split_off(start);

    Some(GitHubActivity {
        username: username.to_string(),
        month_label: month_label_from_ym(current_ym),
        month_commits,
        total_year_commits: total_sum,
        streak_days,
        days: grid,
        updated_unix: now_unix,
    })
}

fn fetch_via_github_html(clean: &str, ym: &str, now_unix: u64) -> Result<GitHubActivity, String> {
    let url = format!("https://github.com/users/{clean}/contributions");
    let out = silent_cmd("curl.exe")
        .args(["-sSL", "--max-time", "10", "-w", "\n%{http_code}", &url])
        .output()
        .map_err(|e| format!("Network request failed: {e}"))?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let (body, code) = match raw.rsplit_once('\n') {
        Some((b, c)) => (b, c.trim()),
        None => (raw.as_ref(), ""),
    };
    if code == "404" {
        return Err(format!("GitHub user '@{clean}' not found — check spelling"));
    }
    if !out.status.success() || (!code.is_empty() && !code.starts_with('2')) {
        return Err(format!("Could not fetch contributions for @{clean}"));
    }
    parse_github_contributions_html(body, clean, ym, now_unix)
        .ok_or_else(|| format!("No contribution data found for @{clean}"))
}

fn fetch_via_public_api(username: &str, ym: &str, now_unix: u64) -> Result<GitHubActivity, String> {
    let clean: String = username
        .trim()
        .trim_start_matches('@')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if clean.is_empty() {
        return Err("Enter a GitHub username in EasySpace Hub".into());
    }
    let url = format!("https://github-contributions-api.jogruber.de/v4/{clean}?y=last");
    if let Ok(out) = silent_cmd("curl.exe")
        .args(["-sSL", "--max-time", "8", "-w", "\n%{http_code}", &url])
        .output()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        let (body, code) = match raw.rsplit_once('\n') {
            Some((b, c)) => (b, c.trim()),
            None => (raw.as_ref(), ""),
        };
        if out.status.success() && code.starts_with('2') {
            if let Some(act) = parse_public_contributions(body, &clean, ym, now_unix) {
                return Ok(act);
            }
        }
        if code == "404" {
            // Double-check directly against GitHub in case Jogruber cache missed, otherwise surface typo clearly.
            return fetch_via_github_html(&clean, ym, now_unix);
        }
    }
    fetch_via_github_html(&clean, ym, now_unix)
}

/// Fetches GitHub activity strictly off the UI thread.
/// Uses cached data when fresh unless `force` is true.
pub fn fetch_activity(username: Option<&str>, force: bool) -> Result<GitHubActivity, String> {
    let now_unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let ym = current_year_month();
    let detected = detect_github_username();
    let effective_user = username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(detected);

    if !force
        && let Some(cached) = load_cache()
        && cached.is_fresh(now_unix)
        && effective_user
            .as_deref()
            .is_none_or(|u| u.eq_ignore_ascii_case(&cached.username))
    {
        return Ok(cached);
    }

    let gh_res = fetch_via_gh(effective_user.as_deref(), &ym, now_unix);
    let result = match gh_res {
        Ok(act) => Ok(act),
        Err(gh_err) => {
            if let Some(ref u) = effective_user {
                fetch_via_public_api(u, &ym, now_unix)
            } else if gh_err == "no_gh" || gh_err.is_empty() {
                Err("Set your GitHub username in EasySpace Hub → Bar & Dock (no CLI needed).".into())
            } else {
                Err(gh_err)
            }
        }
    };
    if let Ok(ref act) = result {
        let _ = save_cache(act);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_graphql_month_commits_and_streak() {
        let sample = r#"{
            "data": {
                "viewer": {
                    "login": "octocat",
                    "contributionsCollection": {
                        "contributionCalendar": {
                            "totalContributions": 412,
                            "weeks": [
                                {"contributionDays": [
                                    {"date":"2026-11-30","contributionCount":1,"contributionLevel":"FIRST_QUARTILE"},
                                    {"date":"2026-12-01","contributionCount":4,"contributionLevel":"SECOND_QUARTILE"},
                                    {"date":"2026-12-02","contributionCount":9,"contributionLevel":"FOURTH_QUARTILE"}
                                ]}
                            ]
                        }
                    }
                }
            }
        }"#;
        let act = parse_graphql_contributions(sample, "2026-12", 12345).unwrap();
        assert_eq!(act.username, "octocat");
        assert_eq!(act.month_label, "Dec 2026");
        assert_eq!(act.month_commits, 13);
        assert_eq!(act.total_year_commits, 412);
        assert_eq!(act.streak_days, 3);
        assert_eq!(act.days.len(), 3);
        assert_eq!(act.days[2].level, 4);
    }

    #[test]
    fn parses_public_api_response_and_handles_trailing_zero_day() {
        let sample = r#"{
            "total": {"lastYear": 250},
            "contributions": [
                {"date":"2026-12-28","count":0,"level":0},
                {"date":"2026-12-29","count":3,"level":1},
                {"date":"2026-12-30","count":6,"level":3},
                {"date":"2026-12-31","count":0,"level":0}
            ]
        }"#;
        let act = parse_public_contributions(sample, "demo", "2026-12", 99).unwrap();
        assert_eq!(act.username, "demo");
        assert_eq!(act.month_commits, 9);
        assert_eq!(act.total_year_commits, 250);
        // Trailing zero (today not committed yet) preserves yesterday's streak of 2.
        assert_eq!(act.streak_days, 2);
    }

    #[test]
    fn parses_github_official_html_table_out_of_order() {
        let html = r#"
            <table>
              <td data-date="2026-12-31" id="contribution-day-0-1" data-level="4"></td>
              <tool-tip for="contribution-day-0-1">18 contributions on December 31st.</tool-tip>
              <td data-date="2026-12-30" id="contribution-day-0-0" data-level="2"></td>
              <tool-tip for="contribution-day-0-0">5 contributions on December 30th.</tool-tip>
            </table>
        "#;
        let act = parse_github_contributions_html(html, "Ummad-mk", "2026-12", 55).unwrap();
        assert_eq!(act.username, "Ummad-mk");
        assert_eq!(act.month_commits, 23);
        assert_eq!(act.total_year_commits, 23);
        assert_eq!(act.streak_days, 2);
        assert_eq!(act.days[0].date, "2026-12-30");
        assert_eq!(act.days[1].date, "2026-12-31");
    }
}
