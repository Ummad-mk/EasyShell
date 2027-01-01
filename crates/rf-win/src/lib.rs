//! rf-win: Windows platform layer (fast enumeration, Shell COM, icons/thumbnails, file ops, watcher).
//!
//! Every function here may block (disk, network, shell extensions). Never call them on the UI thread.

pub mod accent;
pub mod activate;
pub mod appvolume;
pub mod tr;
pub mod apps;
pub mod autoplay;
pub mod datefmt;
pub mod apps_direct;
pub mod bench;
pub mod collate;
pub mod ctxmenu;
pub mod extpin;
pub mod menu_theme;
pub mod mission;
pub mod desktop;
pub mod design;
pub mod psd_thumb;
pub mod dc_thumb;
pub mod embedded_thumb;
pub mod dialogs;
pub mod dnd;
pub mod dock;
pub mod drives;
pub mod downloads_watch;
pub mod easy_audio;
pub mod easy_connect;
pub mod easyconnect_ipc;
pub mod easyfiles_launch;
pub mod encoding;
pub mod island_model;
pub mod looks;
pub mod native_osd_hide;
pub mod otp_codes;
pub mod system_osd_watch;
pub mod token_usage;
pub mod engine_guard;
pub mod fastcopy;
pub mod fastdelete;
pub mod fastrecycle;
pub mod fileops;
pub mod flash_watch;
pub mod github_activity;
pub mod everything;
pub mod gestures;
pub mod sysparams;
/// The glass backdrop lives in its own crate (rf-glass) so the HyperTask add-on can use it without the rest of rf-win.
pub use rf_glass as glass;
pub mod inputlang;
pub mod known;
pub mod keys;
pub mod explorer_catch;
pub mod look;
pub mod listing;
pub mod localized;
pub mod organize;
pub mod osver;
pub mod portable;
pub mod power_lifecycle;
pub mod taskbar_autohide;
pub mod taskbar_hide;
pub mod ethernet;
pub mod network;
pub mod netprobe;
pub mod pe;
pub mod security;
pub mod shell_switch;
pub mod desktop_colour;
pub mod folder_custom;
pub mod glass_folders;
pub mod fileactions;
pub mod journal;
pub mod jumplists;
pub mod recycle;
pub mod runcmd;
pub mod runfind;
pub mod settingscat;
pub mod shell;
pub mod shellfolder;
pub mod sysstatus;
pub mod shortcut;
pub mod app_icon;
pub mod device_eject;
pub mod sendto;
pub mod startup;
pub mod single_instance;
// the text in a picture, read by Windows' own OCR engine (the snip's Copy text)
pub mod shellhost;
pub mod sta;
pub mod stayup;
pub mod suite_settings;
pub mod switcher;
pub mod holders;
pub mod pane_picture;
pub mod rotate;
pub mod thumb_disk;
pub mod thumbs;
pub mod tray_wire;
pub mod trayhost;
pub mod watch;
pub mod weather;
// the weather from Windows' location service instead of a typed city (see the module)
pub mod weather_location;
pub mod window;
pub mod winkey;
pub mod volume;
pub mod wallpaper_accent;
pub mod wallpaper_catalog;
pub mod tasklist;
// (not called `notify`: that is the name of a crate this one uses)
pub mod sound;
pub mod toast_post;
pub mod toasts;
pub mod ui_watch;
pub mod vault;
pub mod wide;
pub mod workfit;

/// Held by tests that measure short times and by tests that load every core (the glass tests, now in rf-glass's own test binary,
/// drew with the software renderer, which uses them all), so the two kinds never run at the same moment: with both in one parallel run the keyboard hook's "under one
/// millisecond" test failed in half of the runs.
#[cfg(test)]
pub(crate) static TEST_QUIET: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub use drives::{Drive, DriveKind, list_drives};
pub use known::{KnownFolder, known_folders};
pub use listing::{ListError, has_subfolder, list_dir, stat_entry};

/// Milliseconds since Explorer's process was created (the one whose taskbar it is). `None` without an Explorer taskbar. For the
/// start-up timing at sign-in: Explorer is the first thing of the desktop Windows starts, so this is "how long after the sign-in".
pub fn explorer_age_ms() -> Option<u64> {
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    let live = rf_shellguard::win::tbwin::list_taskbar_windows().ok()?;
    let start = live.iter().find(|w| w.class == rf_shellguard::tbmodel::PRIMARY && w.explorer && w.start != 0)?.start;
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    let now = ((now.dwHighDateTime as u64) << 32) | now.dwLowDateTime as u64;
    Some(now.saturating_sub(start) / 10_000)
}

/// Milliseconds since this process was created (start-up timing).
pub fn process_age_ms() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut created, mut a, mut b, mut c) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut created, &mut a, &mut b, &mut c).is_err() {
            return 0;
        }
        let now = GetSystemTimePreciseAsFileTime();
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        t(now).saturating_sub(t(created)) / 10_000
    }
}
