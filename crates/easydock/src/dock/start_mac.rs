//! Exact macOS 26 Tahoe Spotlight + Launchpad Start Menu (`start_mac.rs`): a child module of
//! `start.rs` delivering an authentic macOS Applications & Actions experience:
//! - Sleek centered frosted pill switcher (`Apps` · `Launchpad` · `Actions`) with macOS blue accents
//! - Authentic macOS Applications category strip + airy 6-column icon grid (large crisp icons,
//!   soft rounded hover highlight, strict clipping above the footer break line)
//! - Authentic macOS Spotlight Quick Actions rows with colored squircle badges, subtle hairline
//!   separators, and trailing chevron affordances

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum MacTab {
    /// Authentic macOS Launchpad spatial pinned grid + custom folders.
    #[default]
    Launchpad,
    /// Authentic macOS 26 Tahoe Spotlight Applications view with categories.
    Apps,
    /// Authentic macOS Spotlight Quick Actions list.
    Actions,
    /// 4th option: universal ATON-style Search view with Best Match + optional preview side panel.
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum SearchCat {
    #[default]
    All,
    Apps,
    Files,
    Actions,
}

impl SearchCat {
    pub const ALL: [SearchCat; 4] = [SearchCat::All, SearchCat::Apps, SearchCat::Files, SearchCat::Actions];

    pub fn label(self) -> &'static str {
        match self {
            SearchCat::All => "All",
            SearchCat::Apps => "Applications",
            SearchCat::Files => "Files",
            SearchCat::Actions => "Actions",
        }
    }

    pub fn icon(self) -> L {
        match self {
            SearchCat::All => L::LayoutGrid,
            SearchCat::Apps => L::Grid2x2,
            SearchCat::Files => L::Folder,
            SearchCat::Actions => L::Zap,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum AppCategory {
    #[default]
    All,
    Browser,
    Dev,
    Productivity,
    Media,
    Social,
    Utilities,
    System,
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
            AppCategory::Browser => "Internet",
            AppCategory::Dev => "Developer",
            AppCategory::Productivity => "Productivity",
            AppCategory::Media => "Media",
            AppCategory::Social => "Social",
            AppCategory::Utilities => "Utilities",
            AppCategory::System => "System",
        }
    }
}

/// Lightweight keyword classifier grouping installed Windows apps into authentic macOS App categories.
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
        "figma", "canva", "da vinci", "davinci", "photos", "movies", "twitch", "apple music",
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
pub(super) enum QuickAction {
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
    /// Authentic macOS 26 Tahoe frosted segmented control (`1 Launchpad` · `2 Applications` · `3 Actions`).
    pub(super) fn render_mac_tabs(&self, pal: Palette, _theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let dark = pal.mix < 0.5;
        let soft_blue: Hsla = if dark { rgb(0x7CC4FF).into() } else { rgb(0x2B82F6).into() };
        let track_top: Hsla = if dark { rgba(0xFFFFFF16).into() } else { rgba(0x0000000C).into() };
        let track_bot: Hsla = if dark { rgba(0xFFFFFF0B).into() } else { rgba(0x00000007).into() };
        let track_border: Hsla = if dark { rgba(0xFFFFFF22).into() } else { rgba(0x00000012).into() };
        let active_bg: Hsla = if dark { rgba(0x7CC4FF1E).into() } else { rgba(0xFFFFFFF2).into() };
        let active_border: Hsla = if dark { rgba(0x90CAF942).into() } else { rgba(0x2B82F636).into() };
        let keycap_bg_on: Hsla = if dark { rgba(0x7CC4FF24).into() } else { rgba(0x2B82F614).into() };
        let keycap_bg_off: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x0000000A).into() };
        let keycap_border_on: Hsla = if dark { rgba(0x90CAF940).into() } else { rgba(0x2B82F630).into() };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();

        let tabs: [(MacTab, L, &'static str, &'static str); 4] = [
            (MacTab::Launchpad, L::LayoutGrid, "Launchpad", "1"),
            (MacTab::Apps, L::Grid2x2, "Applications", "2"),
            (MacTab::Actions, L::Sparkles, "Actions", "3"),
            (MacTab::Search, L::Search, "Search", "4"),
        ];

        let mut bar = h_flex()
            .id("mac-start-tabs")
            .flex_shrink_0()
            .p(px(3.0))
            .gap(px(2.0))
            .rounded_full()
            .bg(linear_gradient(
                180.0,
                linear_color_stop(track_top, 0.0),
                linear_color_stop(track_bot, 1.0),
            ))
            .border_1()
            .border_color(track_border)
            .shadow(vec![BoxShadow::new(px(0.0), px(3.0), rgba(0x0000001E).into()).blur_radius(px(12.0))])
            .items_center();

        for (tab, icon, label, keycap) in tabs {
            let on = self.mac_tab == tab;
            bar = bar.child(
                h_flex()
                    .id(("mac-tab", tab as usize))
                    .flex_shrink_0()
                    .pl(px(8.5))
                    .pr(px(6.0))
                    .h(px(28.0))
                    .gap(px(5.0))
                    .rounded_full()
                    .items_center()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { active_border } else { transparent_black() })
                    .when(on, |d| {
                        d.bg(active_bg).shadow(vec![BoxShadow::new(px(0.0), px(1.0), rgba(0x0000001A).into()).blur_radius(px(6.0))])
                    })
                    .when(!on, |d| {
                        let hover_bg = if dark { rgba(0xFFFFFF10) } else { rgba(0x00000008) };
                        d.hover(move |s| s.bg(hover_bg))
                    })
                    .active(|s| s.opacity(0.74))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.mac_tab = tab;
                        me.spot = None;
                        me.mac_hi = None;
                        me.mac_scroll = ScrollHandle::new();
                        cx.notify();
                    }))
                    .child(Icon::new(icon).size(px(12.5)).text_color(if on { soft_blue } else { secondary }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(if on { text } else { secondary })
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.5))
                            .bg(if on { keycap_bg_on } else { keycap_bg_off })
                            .border_1()
                            .border_color(if on { keycap_border_on } else { track_border })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if on { soft_blue } else { secondary })
                            .child(keycap),
                    ),
            );
        }

        h_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(2.0))
            .pt(px(2.0))
            .pb(px(11.0))
            .items_center()
            .justify_center()
            .child(bar)
            .into_any_element()
    }

    /// Authentic macOS 26 Tahoe Spotlight Applications view: clean hairline category strip +
    /// airy 6-column icon grid with soft Launchpad hover highlights and strict bottom clipping.
    /// The mac-style tab with tiles of its own that is on the screen ("Applications", "Actions"); `None` for the pinned grid.
    pub(super) fn mac_list(&self, cx: &App) -> Option<MacTab> {
        let mac = cx.try_global::<Settings>().is_none_or(|s| s.dock_start_style == crate::settings::StartStyle::MacOS);
        (mac && self.mac_tab != MacTab::Launchpad).then_some(self.mac_tab)
    }

    fn mac_shown(&self) -> impl Iterator<Item = &AppEntry> {
        self.apps.iter().filter(|a| self.mac_cat == AppCategory::All || classify_app(&a.name) == self.mac_cat)
    }

    /// An arrow on such a tab: the cursor moves over what is drawn, and the list follows it.
    pub(super) fn mac_move(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.mac_tab == MacTab::Search {
            self.search_view_move(key, cx);
            return;
        }
        let (n, cols) = match self.mac_tab {
            MacTab::Apps => (self.mac_shown().count(), page::COLS),
            _ => (ACTIONS.len(), 1),
        };
        self.mac_hi = grid_step(self.mac_hi, key, n, cols);
        if let Some(i) = self.mac_hi {
            self.mac_scroll.scroll_to_item(i / cols);
        }
        cx.notify();
    }

    /// Enter on the tile or row the cursor is on.
    pub(super) fn mac_activate(&mut self, tab: MacTab, i: usize, how: How, cx: &mut Context<Self>) {
        match tab {
            MacTab::Apps => {
                let app = self.mac_shown().nth(i).cloned();
                if let Some(app) = app {
                    self.activate_app(app, how, cx);
                }
            }
            MacTab::Search => self.search_view_activate(self.search_sel, how, cx),
            _ => {
                if let Some(a) = ACTIONS.get(i) {
                    self.run_quick_action(a.0, cx);
                }
            }
        }
    }

    pub(super) fn render_mac_apps(&mut self, pal: Palette, theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let dark = pal.mix < 0.5;
        let chip_on_bg: Hsla = if dark { rgba(0x7CC4FF28).into() } else { rgba(0x2B82F61A).into() };
        let chip_on_border: Hsla = if dark { rgba(0x90CAF94D).into() } else { rgba(0x2B82F640).into() };
        let chip_on_fg: Hsla = if dark { rgb(0xEAF4FF).into() } else { rgb(0x1659B8).into() };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover_bg: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x0000000A).into() };
        let divider: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x0000000C).into() };
        let chip_hover: Hsla = if dark { rgba(0xFFFFFF0E).into() } else { rgba(0x00000007).into() };

        // Authentic macOS pill category filter row
        let mut cat_row = h_flex()
            .id("mac-cat-pills")
            .w_full()
            .flex_shrink_0()
            .gap(px(3.0))
            .pb(px(8.0))
            .mb(px(6.0))
            .border_b_1()
            .border_color(divider)
            .items_center()
            .justify_center();

        for cat in AppCategory::ALL {
            let on = self.mac_cat == cat;
            cat_row = cat_row.child(
                div()
                    .id(("mac-cat", cat as usize))
                    .flex_shrink_0()
                    .px(px(9.0))
                    .h(px(22.0))
                    .rounded_full()
                    .border_1()
                    .border_color(if on { chip_on_border } else { transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if on { chip_on_bg } else { transparent_black() })
                    .when(!on, |d| d.hover(move |s| s.bg(chip_hover)))
                    .active(|s| s.opacity(0.72))
                    .text_size(px(11.0))
                    .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if on { chip_on_fg } else { secondary })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.mac_cat = cat;
                        me.mac_hi = None;
                        me.mac_scroll = ScrollHandle::new();
                        cx.notify();
                    }))
                    .child(cat.label()),
            );
        }

        let filtered: Vec<AppEntry> = self.mac_shown().cloned().collect();

        let mut grid = v_flex()
            .id("mac-apps-grid")
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .overflow_y_scroll()
            .track_scroll(&self.mac_scroll)
            .pt(px(2.0))
            .pb(px(8.0))
            .gap(px(2.0));

        if filtered.is_empty() {
            grid = grid.child(
                div()
                    .w_full()
                    .py(px(56.0))
                    .text_center()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child("No Applications"),
            );
        } else {
            for (ri, chunk) in filtered.chunks(page::COLS).enumerate() {
                let mut line = h_flex().w_full().h(px(page::TILE_H)).flex_shrink_0();
                for (ci, app) in chunk.iter().enumerate() {
                    let idx = ri * page::COLS + ci;
                    let icon = self.app_picture(app, 48.0, pal, cx);
                    let a_open = app.clone();
                    let a_menu = app.clone();
                    line = line.child(
                        v_flex()
                            .id(("mac-app-tile", idx))
                            .w(px(CELL_W))
                            .h(px(page::TILE_H))
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .rounded(px(14.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .active(|s| s.opacity(0.76))
                            .when(self.mac_hi == Some(idx), |d| d.bg(theme.selection))
                            .child(icon)
                            .child(
                                div()
                                    .w_full()
                                    .h(px(28.0))
                                    .px(px(6.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(13.5))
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

        let grid_el: AnyElement = if crate::settings::animations() {
            let anim = Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint());
            grid.with_animation(SharedString::from(format!("mac-cat-grid-{}", self.mac_cat as usize)), anim, |el, t| {
                el.relative().top(px((1.0 - t) * 5.0)).opacity(0.35 + 0.65 * t)
            })
            .into_any_element()
        } else {
            grid.into_any_element()
        };

        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(cat_row)
            .child(grid_el)
            .into_any_element()
    }

    /// Authentic macOS Spotlight Quick Actions list: crisp full-width grouped rows with colored
    /// rounded-square app-style icon badges, subtle hairline dividers, and trailing chevrons.
    pub(super) fn render_mac_actions(&mut self, pal: Palette, theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let dark = pal.mix < 0.5;
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let row_hover: Hsla = if dark { rgba(0x7CC4FF22).into() } else { rgba(0x2B82F614).into() };
        let sep: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x0000000C).into() };
        let group_bg: Hsla = if dark { rgba(0xFFFFFF08).into() } else { rgba(0x00000005).into() };
        let group_border: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x0000000E).into() };


        let mut group = v_flex()
            .id("mac-actions-list")
            .w_full()
            .max_h_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.mac_scroll)
            .rounded(px(14.0))
            .bg(group_bg)
            .border_1()
            .border_color(group_border);

        let total = ACTIONS.len();
        for (idx, (act, icon, tint_hex, title, sub)) in ACTIONS.into_iter().enumerate() {
            let tint: Hsla = rgb(tint_hex).into();
            let fg_on_badge: Hsla = if tint_hex == 0xFFD60A { rgb(0x1C1C1E).into() } else { gpui_kit::white() };
            group = group.child(
                h_flex()
                    .id(("mac-act", idx))
                    .w_full()
                    .h(px(46.0))
                    .px(px(12.0))
                    .gap(px(12.0))
                    .items_center()
                    .cursor_pointer()
                    .when(idx + 1 < total, |d| d.border_b_1().border_color(sep))
                    .flex_shrink_0()
                    .hover(move |s| s.bg(row_hover))
                    .active(|s| s.opacity(0.76))
                    .when(self.mac_hi == Some(idx), |d| d.bg(theme.selection))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.run_quick_action(act, cx);
                    }))
                    .child(
                        div()
                            .size(px(28.0))
                            .rounded(px(7.5))
                            .bg(tint)
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(px(15.0)).text_color(fg_on_badge)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(0.5))
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(text).truncate().child(title))
                            .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(sub)),
                    )
                    .child(Icon::new(L::ChevronRight).size(px(13.0)).text_color(Hsla { a: 0.55, ..secondary })),
            );
        }

        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .pb(px(8.0))
            .child(group)
            .into_any_element()
    }

    pub(super) fn run_quick_action(&mut self, action: QuickAction, cx: &mut Context<Self>) {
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

/// The "Actions" tab's rows.
pub(super) const ACTIONS: [(QuickAction, L, u32, &str, &str); 12] = [
    (QuickAction::Snip, L::Scissors, 0x0A84FF, "Capture Screen Region", "EasySnip · Screenshot, OCR & color picker"),
    (QuickAction::Pocket, L::FolderOpen, 0x30D158, "Open EasyPocket Shelf", "Stage files for copy-only drag & drop"),
    (QuickAction::Note, L::StickyNote, 0xFFD60A, "New Quick Note", "EasyNote · Checkboxes & color tags"),
    (QuickAction::Clipboard, L::Copy, 0x5E5CE6, "Clipboard History", "Browse recent copied text & images (Win+V)"),
    (QuickAction::ControlCentre, L::SlidersHorizontal, 0x64D2FF, "Control Center", "Wi-Fi, Bluetooth, audio & brightness"),
    (QuickAction::DarkMode, L::Moon, 0xBF5AF2, "Switch Appearance", "Toggle Windows Light & Dark mode"),
    (QuickAction::ShowDesktop, L::Monitor, 0x32ADE6, "Show Desktop", "Reveal desktop files instantly"),
    (QuickAction::TaskView, L::LayoutGrid, 0x0A84FF, "Mission Control / Spaces", "Switch and manage virtual desktops"),
    (QuickAction::Lock, L::Lock, 0xFF453A, "Lock Screen", "Lock Windows workstation immediately"),
    (QuickAction::SleepDisplay, L::MoonStar, 0xFF375F, "Sleep Display", "Turn off connected monitors now"),
    (QuickAction::Settings, L::Settings, 0x8E8E93, "System Settings", "Open Windows Settings"),
    (QuickAction::Hub, L::Sparkles, 0xD4AF37, "EasySpace Hub", "Customize bar, dock, widgets & themes"),
];

/// Where an arrow takes the cursor among `n` tiles, `cols` to a row. From the field (`None`) Up and Down go to the first; Up from
/// the first row goes back to the field.
fn grid_step(cur: Option<usize>, key: &str, n: usize, cols: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let Some(i) = cur.filter(|&i| i < n) else { return matches!(key, "up" | "down").then_some(0) };
    match key {
        "left" => Some(i.saturating_sub(1)),
        "right" => Some((i + 1).min(n - 1)),
        "up" => i.checked_sub(cols),
        // (a shorter last row is reached from any column above it)
        _ if i / cols < (n - 1) / cols => Some((i + cols).min(n - 1)),
        _ => Some(i),
    }
}

#[cfg(test)]
mod tests {
    use super::{AppCategory, classify_app, grid_step};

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

    #[::core::prelude::v1::test]
    fn the_arrows_stay_on_what_is_drawn() {
        assert_eq!(grid_step(None, "down", 8, 6), Some(0));
        assert_eq!(grid_step(None, "left", 8, 6), None);
        assert_eq!(grid_step(Some(0), "up", 8, 6), None, "above the first row is the field");
        assert_eq!(grid_step(Some(4), "down", 8, 6), Some(7), "a shorter last row");
        assert_eq!(grid_step(Some(7), "down", 8, 6), Some(7));
        assert_eq!(grid_step(Some(7), "right", 8, 6), Some(7));
        assert_eq!(grid_step(Some(6), "up", 8, 6), Some(0));
        assert_eq!(grid_step(Some(20), "down", 8, 6), Some(0), "a cursor past the end starts again");
        assert_eq!(grid_step(None, "down", 0, 6), None);
    }
}
