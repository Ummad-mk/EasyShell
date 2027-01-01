pub mod calc;
pub mod dock;
pub mod fluent_menu;
pub mod glass;
pub mod glass_watch;
pub mod i18n;
pub mod i18n_en;
pub mod liquid;
pub mod logfile;
pub mod look {
    pub mod window;
}
pub mod quick_search;
pub mod run_names;
pub mod seasonal;
pub mod select_box;
pub mod settings;
pub mod settings_app;
pub mod settings_merge;
pub mod settings_rows;
pub mod settings_view;
pub mod shell;
pub mod shellless;
pub mod suite_hub;
pub mod text_menu;
pub mod theme;

pub mod background {
    use std::sync::atomic::AtomicBool;
    pub static DOCK_PROCESS: AtomicBool = AtomicBool::new(true);
}

pub mod actions {
    pub const DIALOG_CTX: &str = "Dialog";
    #[derive(Clone, PartialEq, gpui_kit::Action)]
    pub struct DialogNext;
    #[derive(Clone, PartialEq, gpui_kit::Action)]
    pub struct DialogPrev;
}

pub mod installer {
    pub const APP_ID: &str = "com.easydock.app";
}

#[cfg(test)]
pub(crate) fn while_turkish(body: impl Fn()) {
    for _ in 0..400 {
        if crate::i18n::is_tr() {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&body));
            if crate::i18n::is_tr() {
                if let Err(e) = result {
                    std::panic::resume_unwind(e);
                }
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the interface language did not settle on Turkish");
}

pub mod icons {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Category {
        Folder,
        Image,
        Video,
        Audio,
        Archive,
        Code,
        Document,
        Spreadsheet,
        Pdf,
        Executable,
        Text,
        Other,
    }

    pub fn windows_theme_icon_glyph(_icon: gpui_kit::assets::IconName) -> Option<&'static str> {
        None
    }

    pub fn windows_theme_glyph(_glyph: &str, _size: gpui_kit::Pixels) -> gpui_kit::AnyElement {
        gpui_kit::IntoElement::into_any_element(gpui_kit::div())
    }

    pub fn type_label_of(is_dir: bool, ext: &str) -> String {
        if is_dir {
            crate::t!("Klasör").to_string()
        } else if ext.is_empty() {
            crate::t!("Dosya").to_string()
        } else {
            ext.to_uppercase()
        }
    }
}

pub(crate) fn log_drive_holders(letter: char) {
    let _ = std::thread::Builder::new().name("drive-holders".into()).spawn(move || {
        let held = rf_win::holders::own_handles_on(letter);
        if held.is_empty() {
            log::warn!("{letter}: none of EasyDock's own processes holds a file open on it: another program does");
        }
        for line in held {
            log::warn!("{letter}: held open by {line}");
        }
    });
}

pub fn run_dock() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some(shell::safe_wake::ARG) => {
            if let Some(pid) = args.next().and_then(|value| value.parse().ok()) {
                shell::safe_wake::run(pid);
            }
            return;
        }
        Some(shell::safe_wake::RESUME_ARG) if !shell::safe_wake::may_resume() => return,
        _ => {}
    }
    if std::env::args().nth(1).as_deref() == Some(shell::restart::NOTICE_ARG) {
        shell::restart::notice();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some(shell::restart::AFTER_CRASH_ARG) {
        // the one that panicked is still ending: taken for a running dock, it would make this one leave
        let _ = rf_win::single_instance::wait_until_gone(dock::control::APP);
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if std::env::args().nth(1).as_deref() == Some(rf_win::inputlang::SETTINGS_ARG) {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(rf_win::inputlang::settings_helper_main(&rest));
    }
    if std::env::args().nth(1).as_deref() == Some(shell::probe::ARG) {
        std::process::exit(shell::probe::run());
    }
    if std::env::args().nth(1).as_deref() == Some("--beside-guard") {
        std::process::exit(rf_shellguard::run_beside_cli(std::env::args_os().skip(1)));
    }
    if std::env::args().nth(1).as_deref().is_some_and(|a| a == "--hub" || a == "--settings" || a.starts_with("--settings=")) {
        if rf_win::single_instance::send_to(settings_app::SETTINGS_APP, "focus") {
            return;
        }
        if let Ok(exe) = std::env::current_exe() {
            for candidate in ["EasySpaceHub.exe", "EasyShellHub.exe", "EasyDockHub.exe"] {
                let hub_exe = exe.with_file_name(candidate);
                if hub_exe.is_file() && std::process::Command::new(&hub_exe).spawn().is_ok() {
                    return;
                }
            }
        }
        if rf_win::single_instance::send_to(dock::control::APP, "settings") {
            return;
        }
        run_settings_app();
        return;
    }

    logfile::init(logfile::DOCK_LOG);
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        shell::exits::on_panic(info);
        prev_hook(info);
        shell::restart::after_panic();
    }));
    rf_win::window::set_app_id("com.easydock.app");
    rf_win::shell::suppress_critical_error_dialogs();
    rf_win::thumbs::keep_gdiplus_alive();
    rf_win::startup::autostart::refresh_if_enabled();

    let Some((_dock_guard, dock_messages)) = dock::acquire() else {
        shell::exits::log_exit(shell::exits::Exit::AnotherHost, "");
        return;
    };

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        rf_win::shell::mark_ui_thread();
        gpui_kit::init(cx);
        rf_win::ui_watch::start("easydock");

        // (no settings file: this is the first start, and the Hub's setup is opened below)
        let first_run = settings::path().is_some_and(|p| !p.exists());

        cx.set_global({
            let try_mode = std::env::args().any(|a| a == "--try");
            let mut s = settings::Settings::load();
            if try_mode {
                // Safe side-by-side preview mode: leave the Windows taskbar and global hotkeys untouched.
                log::info!("EasySpace started in --try safe preview mode");
                s.shell_hide_taskbar = false;
                s.dock_own_start = false;
                s.dock_own_control_centre = false;
                s.dock_own_calendar = false;
                s.dock_own_notifications = false;
                s.easy_clip_policy.win_v_replace = false;
            } else {
                // A dock that runs has the switch on, and the file must say so: the Hub reads the file, and a Hub that read "off" told
                // the dock to stop with the next change of anything. (Saved before `hold_on_as_shell`, whose changes are not for the file.)
                if !s.dock_enabled {
                    s.dock_enabled = true;
                    s.save();
                }
                dock::parts::hold_on_as_shell(&mut s);
            }
            s
        });

        shell::safe_wake::configure(cx.global::<settings::Settings>().shell_safe_wake);

        rf_core::sort::set_turkish_collation(rf_win::encoding::user_locale_is_turkish());
        rf_core::sort::set_char_collator(rf_win::collate::compare_chars);
        if !rf_win::encoding::user_locale_is_turkish() {
            rf_core::textload::set_locale_hint(None);
        }

        settings::apply_component_theme(cx);
        theme::follow_system_accent(cx);

        dock::run(Some(dock_messages), cx);
        if first_run {
            dock::actions::open_hub(None, cx);
        }
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
    });
    settings::flush_saves();
    shell::exits::after_run();
}

pub fn run_settings_app() {
    settings_app::run_settings_app();
}
