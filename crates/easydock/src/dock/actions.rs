//! What the dock's clicks start. Each runs on a thread of its own: starting a program or asking the shell can take a moment and
//! the dock must not stall while it does.
//!
//! Opening rustyfiles things goes through the program itself (`rustyfiles.exe <argument>`): the running rustyfiles takes the
//! argument over its single-instance pipe (a new tab, the quick search), and when none runs this starts one, exactly as a shortcut
//! or the hotkey would.

use crate::t;
use rf_win::dock::{ClickAction, DockApp, Launch, Place};

pub(crate) fn launch_self(args: Vec<String>) {
    std::thread::spawn(move || {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                log::warn!("dock: cannot find the EasySpace executable: {e}");
                super::osd::failed(t!("EasyDock başlatılamadı"), e);
                return;
            }
        };
        if let Err(e) = std::process::Command::new(exe).args(&args).spawn() {
            log::warn!("dock: cannot start EasyDock {args:?}: {e}");
            super::osd::failed(t!("EasyDock başlatılamadı"), e);
        }
    });
}

/// Opens a folder or selects a file in Windows Explorer.
pub fn open_in_explorer(path: &std::path::Path, select: bool) {
    let p = path.to_path_buf();
    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new("explorer.exe");
        if select {
            cmd.arg(format!("/select,{}", p.display()));
        } else {
            cmd.arg(&p);
        }
        if let Err(e) = cmd.spawn() {
            log::warn!("dock: cannot open explorer for {}: {e}", p.display());
            super::osd::failed(t!("Klasör açılamadı"), e);
        }
    });
}

/// Launches or focuses the standalone `EasySpaceHub.exe` desktop app, falling back to the
/// in-process Hub window if the sibling executable is not present.
pub fn open_dock_settings_app(cx: &mut gpui_kit::App) {
    open_hub(None, cx);
}

/// The Hub at its widgets page.
pub(super) fn open_widget_settings(cx: &mut gpui_kit::App) {
    open_hub(Some(crate::settings_app::WIDGETS_PAGE), cx);
}

pub(crate) fn open_hub(page: Option<&'static str>, cx: &mut gpui_kit::App) {
    if rf_win::single_instance::send_to(crate::settings_app::SETTINGS_APP, page.unwrap_or("focus")) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        for candidate in ["EasySpaceHub.exe", "EasyShellHub.exe", "EasyDockHub.exe"] {
            let hub_exe = exe.with_file_name(candidate);
            if hub_exe.is_file() {
                std::thread::spawn(move || {
                    if let Err(e) = std::process::Command::new(hub_exe).args(page.map(|p| format!("--{p}"))).spawn() {
                        log::warn!("dock: cannot start Hub executable: {e}");
                        super::osd::failed(t!("Hub açılamadı"), e);
                    }
                });
                return;
            }
        }
    }
    crate::settings_app::open_window(cx);
    if page.is_some() {
        crate::settings_app::show_widgets_page(cx);
    }
}

/// What became of opening `what` through the shell: a failure, or no answer in time (`None`), is shown with its reason.
pub(super) fn report_open<T>(done: Option<anyhow::Result<T>>, what: &str) {
    let why = match done {
        Some(Ok(_)) => return,
        Some(Err(e)) => e.root_cause().to_string(),
        None => t!("Windows yanıt vermedi").to_string(),
    };
    log::warn!("dock: cannot open {what}: {why}");
    super::osd::failed(t!("Açılamadı"), why);
}

pub fn open_place(place: Place) {
    std::thread::spawn(move || {
        let arg = match place {
            Place::RecycleBin => "shell:RecycleBinFolder".to_string(),
            Place::Downloads => dirs::download_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "shell:Downloads".to_string()),
        };
        if let Err(e) = std::process::Command::new("explorer.exe").arg(arg).spawn() {
            log::warn!("dock: cannot open place {place:?}: {e}");
            super::osd::failed(t!("Klasör açılamadı"), e);
        }
    });
}

/// The Dock's Recycle Bin menu: Windows empties the bin after its own question (discussion 1439). Off the interface thread.
pub fn empty_bin() {
    std::thread::spawn(|| {
        rf_win::shell::ensure_com();
        if let Err(e) = rf_win::recycle::empty(true) {
            log::warn!("dock: empty the Recycle Bin: {e:#}");
            // (Windows answers "unexpected" for a bin that is empty already, and "cancelled" for a No to its question)
            if !format!("{e:#}").contains("0x8000FFFF") && !rf_win::dock::startapps::is_cancelled(&e) {
                super::osd::failed(t!("Geri Dönüşüm Kutusu boşaltılamadı"), e.root_cause());
            }
        }
    });
}

/// The Dock's Recycle Bin menu: the item deleted last goes back where it was, as the sidebar's Recycle Bin menu does it. Off the
/// interface thread.
pub fn restore_last_deleted() {
    std::thread::spawn(|| {
        rf_win::shell::ensure_com();
        match rf_win::recycle::list().map(|all| all.into_iter().max_by_key(|it| it.deleted_ms)) {
            Ok(Some(it)) => {
                if let Err(e) = rf_win::recycle::restore(std::slice::from_ref(&it)) {
                    log::warn!("dock: restore the last deleted item: {e:#}");
                    super::osd::failed(t!("Dosya geri yüklenemedi"), e.root_cause());
                }
            }
            Ok(None) => {}
            Err(e) => {
                log::warn!("dock: list the Recycle Bin: {e:#}");
                super::osd::failed(t!("Dosya geri yüklenemedi"), e.root_cause());
            }
        }
    });
}

/// Whether a start of Task Manager is under way or has just been made (a second right click in that moment must not start another).
static TASK_MANAGER: std::sync::Mutex<rf_win::dock::taskmgr::StartGate> = std::sync::Mutex::new(rf_win::dock::taskmgr::StartGate::new());

/// The clock the gate is timed on: milliseconds since the first look at it.
fn gate_ms() -> u64 {
    use std::sync::LazyLock;
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    START.elapsed().as_millis() as u64
}

/// A right click on the empty glass of an island: Windows' Task Manager, as a right click on Windows' taskbar offers it. Started
/// through the shell's "open" (no elevation is asked for by us: Task Manager's own manifest decides what it needs), once: a second
/// right click while it starts, or in the moment after, starts nothing. If Task Manager is already open, starting it again brings it
/// forward. The shell call is made on the shell thread (`rf_win::sta`), not on a thread of our own: a worker that calls the shell
/// becomes an apartment that never pumps, which that module's comment says the shell does not survive. The gate is opened from the
/// same job when the call returns, so it stays shut for as long as the call is held (an elevation prompt waiting for an answer).
///
pub fn open_task_manager() {
    let go = TASK_MANAGER.lock().map(|mut g| g.begin(gate_ms())).unwrap_or(false);
    if !go {
        return;
    }
    rf_win::sta::run(move |_| {
        match rf_win::dock::launch::start(&rf_win::dock::taskmgr::launch()) {
            Ok(()) => {}
            Err(e) if rf_win::dock::taskmgr::was_cancelled(&e) => log::debug!("dock: Task Manager was not started: the prompt was declined"),
            Err(e) => {
                log::warn!("dock: cannot start Task Manager: {e:#}");
                super::osd::failed(t!("Görev Yöneticisi açılamadı"), e.root_cause());
            }
        }
        if let Ok(mut g) = TASK_MANAGER.lock() {
            g.finished(gate_ms());
        }
    });
}

/// A click on an app: start, bring forward or minimise, as `rf_win::dock::model::click_action` decides.
pub fn click_app(app: &DockApp, foreground: isize) {
    perform(rf_win::dock::model::click_action(&app.windows, foreground, rf_win::window::is_minimized(foreground)), app.launch.clone(), |_| {});
}

/// [`click_app`] that says how it went: `done` is called from the worker thread when the action is over, with `None` when it worked and
/// with the sentence for the user (`shellless::start_failure_text`, the one the Start panel shows) when it failed. The dock's icon shakes
/// on it.
pub fn click_app_reporting(app: &DockApp, foreground: isize, done: impl FnOnce(Option<String>) + Send + 'static) {
    perform(rf_win::dock::model::click_action(&app.windows, foreground, rf_win::window::is_minimized(foreground)), app.launch.clone(), done);
}

/// A middle click on an app: another instance.
pub fn middle_click_app(app: &DockApp) {
    perform(rf_win::dock::model::middle_click_action(), app.launch.clone(), |_| {});
}

fn perform(action: ClickAction, launch: Option<Launch>, done: impl FnOnce(Option<String>) + Send + 'static) {
    // Every action talks to another program: starting it, or sending a window of it a show / minimise request. A program that
    // hangs would hold up whichever thread asks, so none of it runs on the UI thread. Any thread of this process may bring a window
    // forward: what lets it is that the process has just received the user's click, not which thread handles it.
    std::thread::spawn(move || {
        match rf_win::dock::launch::perform(action, launch.as_ref()) {
            Ok(()) => done(None),
            Err(e) => {
                log::warn!("dock: {action:?} failed: {e:#}");
                let what = if matches!(action, ClickAction::Start) { t!("Uygulama başlatılamadı") } else { t!("Pencere öne getirilemedi") };
                super::osd::failed(what, e.root_cause());
                done(Some(crate::shellless::start_failure_text(&e)));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn task_manager_is_started_on_the_shell_thread_and_not_on_a_thread_of_our_own() {
        let src = include_str!("actions.rs");
        let body = src.split("pub fn open_task_manager()").nth(1).and_then(|rest| rest.split("\n}").next()).expect("the function is there");
        assert!(body.contains("rf_win::sta::run("), "the shell call belongs on the shell thread");
        assert!(!body.contains("thread::spawn"), "a worker that calls the shell becomes an apartment that never pumps");
    }
}
