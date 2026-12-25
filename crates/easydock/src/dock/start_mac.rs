//! macOS Launchpad + Tahoe Spotlight Start Menu (`start_mac.rs`): a child module of `start.rs`
//! rendering the segmented mode switcher (`Launchpad` / `Apps` / `Actions`), smart app category
//! pills with a 6-column Launchpad icon grid, and 1-click Spotlight Actions.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum MacTab {
    #[default]
    Launchpad,
    Apps,
    Actions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum AppCategory {
    #[default]
    All,
    Productivity,
    Dev,
    Media,
    Browser,
    System,
    Utilities,
    Social,
}

impl AppCategory {
    pub const ALL: [AppCategory; 8] = [
        AppCategory::All,
        AppCategory::Browser,
        AppCategory::Dev,
        AppCategory::Productivity,
        AppCategory::Media,
        AppCategory::Social,
        AppCategory::Utilities,
        AppCategory::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AppCategory::All => "All",
            AppCategory::Browser => "Web",
            AppCategory::Dev => "Dev",
            AppCategory::Productivity => "Work",
            AppCategory::Media => "Media",
            AppCategory::Social => "Social",
            AppCategory::Utilities => "Tools",
            AppCategory::System => "System",
        }
    }
}

/// Lightweight keyword classifier grouping installed Windows apps into macOS-style categories.
pub(super) fn classify_app(name: &str) -> AppCategory {
    let n = name.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| n.contains(k));
    if has(&["chrome", "edge", "firefox", "brave", "opera", "vivaldi", "arc", "safari", "tor browser", "waterfox"]) {
        AppCategory::Browser
    } else if has(&[
        "code", "visual studio", "studio", "terminal", "powershell", "cmd", "git", "docker", "postman",
        "insomnia", "pycharm", "intellij", "webstorm", "rider", "clion", "goland", "android", "xcode",
        "sublime", "notepad++", "neovim", "vim", "cursor", "windsurf", "antigravity", "wsl", "python",
        "node", "rust", "cargo", "cmake", "wireshark", "putty", "winscp", "filezilla",
    ]) {
        AppCategory::Dev
    } else if has(&[
        "discord", "slack", "teams", "zoom", "telegram", "whatsapp", "signal", "skype", "messenger",
        "outlook", "thunderbird", "mail", "meet", "webex", "x ", "twitter", "reddit",
    ]) {
        AppCategory::Social
    } else if has(&[
        "spotify", "vlc", "music", "media", "video", "youtube", "netflix", "plex", "obs", "audacity",
        "photoshop", "illustrator", "premiere", "after effects", "blender", "gimp", "inkscape", "krita",
        "figma", "canva", "da vinci", "davinci", "photos", "movies", "netflix", "twitch", "apple music",
    ]) {
        AppCategory::Media
    } else if has(&[
        "word", "excel", "powerpoint", "onenote", "notion", "obsidian", "logseq", "evernote", "todo",
        "tasks", "calendar", "libreoffice", "acrobat", "pdf", "foxit", "sumatra", "typora", "bear",
        "docs", "sheets", "slides", "office", "365", "linear", "jira", "trello", "asana", "clickup",
    ]) {
        AppCategory::Productivity
    } else if has(&[
        "settings", "control panel", "task manager", "registry", "device manager", "disk management",
        "services", "event viewer", "resource monitor", "system", "windows security", "defender",
        "update", "bios", "vantage", "armoury", "nvidia", "amd", "intel", "realtek", "bluetooth",
    ]) {
        AppCategory::System
    } else {
        AppCategory::Utilities
    }
}

#[derive(Clone, Copy)]
enum QuickAction {
    Snip,
    Pocket,
    Note,
    ControlCentre,
    DarkMode,
    ShowDesktop,
    TaskView,
    Lock,
    SleepDisplay,
    Settings,
    Clipboard,
    Hub,
}

impl StartView {
    /// Segmented macOS Tahoe pill header (`Launchpad` · `Apps` · `Actions`).
    pub(super) fn render_mac_tabs(&self, pal: Palette, theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let track_bg: Hsla = if pal.mix < 0.5 { rgba(0xFFFFFF12).into() } else { rgba(0x0000000C).into() };
        let active_bg: Hsla = if pal.mix < 0.5 { rgba(0xFFFFFF24).into() } else { rgba(0xFFFFFFCC).into() };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let accent = theme.accent;

        let tabs = [
            (MacTab::Launchpad, L::LayoutGrid, "Launchpad"),
            (MacTab::Apps, L::Grid2x2, "Apps"),
            (MacTab::Actions, L::Sparkles, "Actions"),
        ];

        let mut bar = h_flex()
            .id("mac-start-tabs")
            .p(px(3.0))
            .gap(px(2.0))
            .rounded(px(10.0))
            .bg(track_bg)
            .items_center();

        for (tab, icon, label) in tabs {
            let on = self.mac_tab == tab;
            bar = bar.child(
                h_flex()
                    .id(("mac-tab", tab as usize))
                    .px(px(10.0))
                    .h(px(24.0))
                    .gap(px(5.0))
                    .rounded(px(7.0))
                    .items_center()
                    .cursor_pointer()
                    .when(on, |d| d.bg(active_bg).shadow_xs())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.mac_tab = tab;
                        me.spot = None;
                        cx.notify();
                    }))
                    .child(Icon::new(icon).size(px(12.0)).text_color(if on { accent } else { secondary }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(if on { text } else { secondary })
                            .child(label),
                    ),
            );
        }

        h_flex()
            .w_full()
            .h(px(38.0))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .child(bar)
            .into_any_element()
    }

    /// Categorized 6-column macOS Applications grid.
    pub(super) fn render_mac_apps(&mut self, pal: Palette, theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover = pal.hover_fill().hsla();
        let pill_bg: Hsla = if pal.mix < 0.5 { rgba(0xFFFFFF10).into() } else { rgba(0x0000000A).into() };
        let accent = theme.accent;

        let mut cat_row = h_flex()
            .id("mac-cat-pills")
            .w_full()
            .flex_shrink_0()
            .gap(px(4.0))
            .pb(px(8.0))
            .items_center()
            .justify_center();

        for cat in AppCategory::ALL {
            let on = self.mac_cat == cat;
            cat_row = cat_row.child(
                div()
                    .id(("mac-cat", cat as usize))
                    .px(px(9.0))
                    .h(px(22.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if on { accent } else { pill_bg })
                    .text_size(px(10.5))
                    .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if on { gpui_kit::white() } else { secondary })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.mac_cat = cat;
                        cx.notify();
                    }))
                    .child(cat.label()),
            );
        }

        let filtered: Vec<AppEntry> = self
            .apps
            .iter()
            .filter(|a| self.mac_cat == AppCategory::All || classify_app(&a.name) == self.mac_cat)
            .cloned()
            .collect();

        let mut grid = v_flex()
            .id("mac-apps-grid")
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .gap(px(4.0));

        if filtered.is_empty() {
            grid = grid.child(
                div()
                    .w_full()
                    .py(px(36.0))
                    .text_center()
                    .text_size(px(12.0))
                    .text_color(secondary)
                    .child("No apps in this category."),
            );
        } else {
            for (ri, chunk) in filtered.chunks(page::COLS).enumerate() {
                let mut line = h_flex().w_full().h(px(page::TILE_H)).flex_shrink_0();
                for (ci, app) in chunk.iter().enumerate() {
                    let idx = ri * page::COLS + ci;
                    let icon = self.app_picture(app, page::TILE_ICON, pal, cx);
                    let a_open = app.clone();
                    let a_menu = app.clone();
                    line = line.child(
                        v_flex()
                            .id(("mac-app-tile", idx))
                            .w(px(CELL_W))
                            .h(px(page::TILE_H))
                            .flex_shrink_0()
                            .items_center()
                            .pt(px(12.0))
                            .gap(px(6.0))
                            .rounded(px(10.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icon)
                            .child(
                                div()
                                    .w_full()
                                    .h(px(30.0))
                                    .px(px(6.0))
                                    .text_size(px(11.5))
                                    .line_height(px(14.5))
                                    .text_center()
                                    .text_color(text)
                                    .line_clamp(2)
                                    .child(app.name.clone()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.click_allowed() {
                                    this.launch_app(a_open.clone(), cx);
                                }
                            }))
                            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.open_menu(a_menu.clone(), ev.position, cx);
                            })),
                    );
                }
                grid = grid.child(line);
            }
        }

        v_flex().size_full().child(cat_row).child(grid).into_any_element()
    }

    /// macOS 26 Tahoe-inspired Spotlight Actions grid (1-click system & EasyShell actions).
    pub(super) fn render_mac_actions(&mut self, pal: Palette, theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let card_bg: Hsla = if pal.mix < 0.5 { rgba(0xFFFFFF10).into() } else { rgba(0x00000008).into() };
        let card_hover = pal.hover_fill().hsla();
        let accent = theme.accent;

        let actions: [(QuickAction, L, &'static str, &'static str); 12] = [
            (QuickAction::Snip, L::Scissors, "EasySnip", "Capture, OCR & color picker"),
            (QuickAction::Pocket, L::FolderOpen, "EasyPocket", "Drag & drop staging shelf"),
            (QuickAction::Note, L::StickyNote, "EasyNote", "Floating quick scratchpad"),
            (QuickAction::Clipboard, L::Copy, "Clipboard", "Open Windows Win+V history"),
            (QuickAction::ControlCentre, L::SlidersHorizontal, "Control Centre", "Wi-Fi, audio & brightness"),
            (QuickAction::DarkMode, L::Moon, "Toggle Theme", "Switch Windows Light/Dark"),
            (QuickAction::ShowDesktop, L::Monitor, "Show Desktop", "Toggle minimized desktop"),
            (QuickAction::TaskView, L::LayoutGrid, "Spaces / Task View", "Manage virtual desktops"),
            (QuickAction::Lock, L::Lock, "Lock Screen", "Lock Windows workstation"),
            (QuickAction::SleepDisplay, L::MoonStar, "Sleep Display", "Turn off monitors now"),
            (QuickAction::Settings, L::Settings, "Windows Settings", "Open system preferences"),
            (QuickAction::Hub, L::Sparkles, "EasyDock Hub", "Customize bar, dock & style"),
        ];

        let mut list = v_flex().id("mac-actions-list").w_full().flex_1().overflow_y_scroll().gap(px(8.0)).pt(px(4.0));
        for (ri, pair) in actions.chunks(2).enumerate() {
            let mut line = h_flex().w_full().gap(px(8.0));
            for (ci, (act, icon, title, sub)) in pair.iter().copied().enumerate() {
                let id = ri * 2 + ci;
                line = line.child(
                    h_flex()
                        .id(("mac-act", id))
                        .flex_1()
                        .min_w_0()
                        .h(px(58.0))
                        .px(px(12.0))
                        .gap(px(10.0))
                        .items_center()
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(card_hover))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                            cx.stop_propagation();
                            me.run_quick_action(act, cx);
                        }))
                        .child(
                            div()
                                .size(px(34.0))
                                .rounded(px(9.0))
                                .bg(Hsla { a: 0.16, ..accent })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(Icon::new(icon).size(px(16.0)).text_color(accent)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.0))
                                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(text).truncate().child(title))
                                .child(div().text_size(px(10.5)).text_color(secondary).truncate().child(sub)),
                        ),
                );
            }
            list = list.child(line);
        }
        list.into_any_element()
    }

    fn run_quick_action(&mut self, action: QuickAction, cx: &mut Context<Self>) {
        let mon = super::super::host::MonId::HOME;
        super::super::panel::close(CloseCause::Button, cx);
        match action {
            QuickAction::Snip => super::super::snip::launch(cx),
            QuickAction::Pocket => super::super::drop_pocket::toggle(mon, cx),
            QuickAction::Note => super::super::quick_note::toggle(mon, cx),
            QuickAction::Clipboard => { let _ = rf_win::dock::triggers::clipboard_history(); }
            QuickAction::ControlCentre => super::super::panel::toggle_control_centre_on(mon, cx),
            QuickAction::DarkMode => {
                let d = rf_win::sysstatus::toggles::is_dark();
                rf_win::sysstatus::toggles::set_dark(!d);
                cx.refresh_windows();
            }
            QuickAction::ShowDesktop => crate::shell::keylayer::toggle_show_desktop(),
            QuickAction::TaskView => rf_win::dock::spaces::open_task_view(),
            QuickAction::Lock => {
                #[cfg(windows)]
                unsafe {
                    let _ = windows::Win32::System::Shutdown::LockWorkStation();
                }
            }
            QuickAction::SleepDisplay => {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND};
                    let _ = PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
                }
            }
            QuickAction::Settings => super::super::panel_parts::open_uri("ms-settings:"),
            QuickAction::Hub => super::super::actions::open_dock_settings_app(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_windows_apps() {
        assert_eq!(classify_app("Google Chrome"), AppCategory::Browser);
        assert_eq!(classify_app("Visual Studio Code"), AppCategory::Dev);
        assert_eq!(classify_app("Discord"), AppCategory::Social);
        assert_eq!(classify_app("Spotify"), AppCategory::Media);
        assert_eq!(classify_app("Microsoft Excel"), AppCategory::Productivity);
        assert_eq!(classify_app("Task Manager"), AppCategory::System);
        assert_eq!(classify_app("Calculator"), AppCategory::Utilities);
    }
}
