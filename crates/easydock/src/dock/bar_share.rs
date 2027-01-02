//! EasySpace Share Picker (`bar_share.rs`): native frameless HyperGlass floating sheet triggered
//! when files are dropped onto EasyBar. Follows EasySpace's active theme (Light, Dark, OLED Black,
//! Translucent, Acrylic, Emperor, Emperor Dark) and Apple-design critically damped motion.
//! Nothing is sent before the user explicitly selects a paired device.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::easyconnect_ipc as ipc;

use super::{card, host, look, motion};
use crate::glass_watch::{self, PopupGlass};

const SHEET_W: f32 = 396.0;
const SHEET_H: f32 = 384.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SharePhase {
    Loading,
    Ready,
    Empty,
    Sending,
    Delivered,
    Failed,
}

pub(super) fn open(files: &[PathBuf], cx: &mut App) {
    if files.is_empty() {
        return;
    }
    let files = files.to_vec();
    let dark = host::is_dark(cx);

    // Anchor cleanly under EasyBar on the primary monitor when available; otherwise center.
    let bounds = anchored_bounds(cx)
        .unwrap_or_else(|| Bounds::centered(None, size(px(SHEET_W), px(SHEET_H)), cx));

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };

    cx.defer(move |cx| {
        if let Err(e) = cx.open_window(opts, move |window, cx| {
            window.activate_window();
            let hwnd = crate::look::window::hwnd_of(window);
            cx.new(|cx| Picker::new(files, hwnd, dark, window, cx))
        }) {
            log::warn!("Could not open EasySpace share picker: {e}");
        }
    });
}

fn anchored_bounds(cx: &App) -> Option<Bounds<Pixels>> {
    let (scale, work) = host::monitor_work(cx)?;
    let s = scale.max(0.5);
    let glass = host::visible_glass_rect(host::Kind::Right, cx)
        .or_else(|| host::visible_glass_rect(host::Kind::Middle, cx))?;
    let w_dev = (SHEET_W * s).round() as i32;
    let h_dev = (SHEET_H * s).round() as i32;
    let gap = (8.0 * s).round() as i32;
    let left_dev = (glass.right - w_dev).clamp(work.left + gap, (work.right - gap - w_dev).max(work.left));
    let top_dev = match host::dock_edge(cx) {
        rf_win::dock::layout::DockEdge::Top => (glass.bottom + gap).min((work.bottom - gap - h_dev).max(work.top)),
        _ => (glass.top - gap - h_dev).clamp(work.top + gap, (work.bottom - gap - h_dev).max(work.top)),
    };
    Some(Bounds::new(
        point(px(left_dev as f32 / s), px(top_dev as f32 / s)),
        size(px(SHEET_W), px(SHEET_H)),
    ))
}

fn find_easyconnect_exe(name: &str) -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let dir = here.parent()?;
    [
        dir.join(name),
        dir.join("EasyConnect").join(name),
        dir.join("..").join("EasyConnect").join(name),
        PathBuf::from(r"D:\EasySystem\EasyConnect\target\release").join(name),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn launch_easyconnect_ui() {
    if let Some(ui) = find_easyconnect_exe("easyconnect-ui.exe") {
        let _ = std::process::Command::new(ui).spawn();
    }
}

fn trusted_devices() -> Result<Vec<ipc::PeerSummary>, String> {
    if ipc::status().is_err() {
        use std::os::windows::process::CommandExt;
        let agent = find_easyconnect_exe("easyconnect-agent.exe")
            .ok_or("Start the EasyConnect agent to share files.")?;
        std::process::Command::new(agent)
            .args(["listen", "--bind", "0.0.0.0:44550"])
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| e.to_string())?;
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(100));
            if ipc::status().is_ok() {
                break;
            }
        }
    }
    let mut peers = ipc::list_peers().map_err(|e| e.to_string())?;
    peers.retain(|p| p.trusted);
    peers.sort_by_key(|p| (!p.online, p.name.to_lowercase()));
    Ok(peers)
}

fn total_file_bytes(files: &[PathBuf]) -> u64 {
    files
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
        .sum()
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn is_mobile_os(os: &str) -> bool {
    let lower = os.to_ascii_lowercase();
    lower.contains("android") || lower.contains("ios") || lower.contains("phone")
}

struct Picker {
    paths: Vec<String>,
    total_bytes: u64,
    peers: Vec<ipc::PeerSummary>,
    active_peer: Option<String>,
    phase: SharePhase,
    message: String,
    operation: String,
    phase_seq: usize,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    focus: FocusHandle,
}

impl Picker {
    fn new(
        files: Vec<PathBuf>,
        hwnd: isize,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let total_bytes = total_file_bytes(&files);
        let paths: Vec<String> = files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();

        let popup = if hwnd != 0 {
            Some(PopupGlass::start_dock_panel(hwnd, dark))
        } else {
            None
        };
        let _watch = popup
            .as_ref()
            .map(|_| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));

        let focus = cx.focus_handle();
        focus.focus(window, cx);

        let task = cx.background_executor().spawn(async move {
            if files.len() > 100 || files.iter().any(|p| !p.is_file()) {
                return Err("Drop up to 100 regular files.".to_owned());
            }
            trusted_devices()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |me, cx| {
                match result {
                    Ok(peers) if peers.is_empty() => {
                        me.phase = SharePhase::Empty;
                        me.message = "Pair a device in EasyConnect first.".into();
                    }
                    Ok(peers) => {
                        me.peers = peers;
                        me.phase = SharePhase::Ready;
                        me.message = "Choose a paired device to send".into();
                    }
                    Err(e) => {
                        me.phase = SharePhase::Failed;
                        me.message = e;
                    }
                }
                me.phase_seq += 1;
                cx.notify();
            });
        })
        .detach();

        Self {
            paths,
            total_bytes,
            peers: Vec::new(),
            active_peer: None,
            phase: SharePhase::Loading,
            message: "Looking for paired devices…".into(),
            operation: format!("easybar-{stamp}"),
            phase_seq: 0,
            popup,
            _watch,
            focus,
        }
    }

    fn reset_to_list(&mut self, cx: &mut Context<Self>) {
        self.active_peer = None;
        self.phase = if self.peers.is_empty() {
            SharePhase::Empty
        } else {
            SharePhase::Ready
        };
        self.message = "Choose a paired device to send".into();
        self.phase_seq += 1;
        cx.notify();
    }

    fn send(&mut self, peer: ipc::PeerSummary, cx: &mut Context<Self>) {
        if matches!(self.phase, SharePhase::Sending | SharePhase::Delivered) {
            return;
        }
        self.active_peer = Some(peer.name.clone());
        self.phase = SharePhase::Sending;
        self.message = format!("Connecting to {}…", peer.name);
        self.phase_seq += 1;
        cx.notify();

        let paths = self.paths.clone();
        let op = format!(
            "{}-{}-{}",
            self.operation,
            peer.id,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let request = op.clone();
        let task = cx.background_executor().spawn(async move {
            ipc::send_local_files(&request, &request, &peer.id, &paths)
                .or_else(|err| ipc::get_transfer_by_operation(&request, &request).map_err(|_| err))
        });

        cx.spawn(async move |this, cx| {
            let mut status = task.await;
            let mut checks = 0;
            loop {
                let (next_phase, message, done) = match &status {
                    Ok(receipt) => match receipt.state.as_deref() {
                        Some("completed") => (
                            SharePhase::Delivered,
                            format!("Delivered to {}", peer.name),
                            true,
                        ),
                        Some("failed" | "denied" | "cancelled") => (
                            SharePhase::Failed,
                            "Transfer ended. Check EasyConnect Activity for details.".into(),
                            true,
                        ),
                        Some("transferring" | "running") => (
                            SharePhase::Sending,
                            format!("Sending to {}…", peer.name),
                            false,
                        ),
                        None => (
                            SharePhase::Delivered,
                            "Request accepted. Follow progress in EasyConnect.".into(),
                            true,
                        ),
                        _ => (
                            SharePhase::Sending,
                            format!("Waiting for {} to accept…", peer.name),
                            false,
                        ),
                    },
                    Err(error) if checks == 0 => (
                        SharePhase::Failed,
                        format!("Couldn't start the transfer. {error}"),
                        true,
                    ),
                    Err(_) => (SharePhase::Sending, "Reconnecting to EasyConnect…".into(), false),
                };

                let timed_out = checks >= 360;
                if this
                    .update(cx, |me, cx| {
                        let phase_changed = me.phase != next_phase;
                        me.phase = if timed_out && !done {
                            SharePhase::Delivered
                        } else {
                            next_phase
                        };
                        me.message = if timed_out && !done {
                            "Transfer continues in EasyConnect.".into()
                        } else {
                            message
                        };
                        if phase_changed {
                            me.phase_seq += 1;
                        }
                        cx.notify();
                    })
                    .is_err()
                    || done
                    || timed_out
                {
                    break;
                }
                checks += 1;
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                let request = op.clone();
                status = cx
                    .background_executor()
                    .spawn(async move { ipc::get_transfer_by_operation(&request, &request) })
                    .await;
            }
        })
        .detach();
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_pref = crate::settings::dock_theme_override();
        let opacity = look::translucent_opacity();
        let emperor = look::emperor()
            || matches!(
                theme_pref,
                crate::settings::ThemePref::Emperor | crate::settings::ThemePref::EmperorDark
            );
        let emp_dark = look::emperor_dark()
            || matches!(theme_pref, crate::settings::ThemePref::EmperorDark);
        let sys_dark = host::is_dark(cx);

        let dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark
            | crate::settings::ThemePref::Black
            | crate::settings::ThemePref::EmperorDark => true,
            _ => {
                if emperor {
                    emp_dark
                } else {
                    sys_dark
                }
            }
        };

        let pal = look::Palette {
            mix: if dark { 0.0 } else { 1.0 },
        };
        let theme = match theme_pref {
            crate::settings::ThemePref::Emperor => crate::theme::Palette::emperor(),
            crate::settings::ThemePref::EmperorDark => crate::theme::Palette::emperor_dark(),
            crate::settings::ThemePref::Black => crate::theme::Palette::black(),
            crate::settings::ThemePref::Light => crate::theme::Palette::light(),
            crate::settings::ThemePref::Dark => crate::theme::Palette::dark(),
            crate::settings::ThemePref::Translucent => {
                crate::theme::Palette::translucent(dark, opacity)
            }
            crate::settings::ThemePref::Acrylic => crate::theme::Palette::acrylic(dark, opacity),
            crate::settings::ThemePref::System => {
                if dark {
                    crate::theme::Palette::dark()
                } else {
                    crate::theme::Palette::light()
                }
            }
        };

        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => rgb(0x09090B).into(),
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = rgb(look::EMPEROR_GOLD).into();
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let field: Hsla = if dark {
            rgba(0xFFFFFF12).into()
        } else {
            rgba(0x00000009).into()
        };
        let row_hover: Hsla = if dark {
            rgba(0xFFFFFF1E).into()
        } else {
            rgba(0x00000012).into()
        };
        let (btn_bg, btn_hover) = card::buttons(dark);
        let sep = if emperor {
            Hsla { a: 0.55, ..gold }
        } else {
            pal.separator().hsla()
        };
        let sep_soft = Hsla {
            a: (sep.a * 0.60).clamp(0.08, 0.32),
            ..sep
        };
        let outer_border = if emperor { gold } else { sep };
        let emerald: Hsla = rgb(0x34D399).into();
        let danger: Hsla = theme.danger;
        let anim_on = crate::settings::animations();

        let n = self.paths.len();
        let first_name = self
            .paths
            .first()
            .and_then(|p| Path::new(p).file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let size_label = format_bytes(self.total_bytes);

        // Header: EasyConnect pill + title + subtle circular close button
        let header = h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .gap(px(10.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(2.5))
                            .rounded_full()
                            .bg(Hsla { a: 0.14, ..accent })
                            .border_1()
                            .border_color(Hsla { a: 0.30, ..accent })
                            .w(Length::Auto)
                            .self_start()
                            .child(Icon::new(L::Send).size(px(10.5)).text_color(accent))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child("EasyConnect"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .child(format!("Share {n} file{}", if n == 1 { "" } else { "s" })),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(secondary)
                            .truncate()
                            .child(self.message.clone()),
                    ),
            )
            .child(
                div()
                    .id("share-close-x")
                    .size(px(28.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(btn_bg)
                    .hover(move |s| s.bg(btn_hover))
                    .active(|s| s.opacity(motion::PRESS_OPACITY))
                    .cursor_pointer()
                    .child(Icon::new(L::X).size(px(13.0)).text_color(secondary))
                    .on_click(|_, window, _| window.remove_window()),
            );

        // File summary strip
        let file_strip = h_flex()
            .w_full()
            .items_center()
            .gap(px(10.0))
            .px(px(11.0))
            .py(px(9.0))
            .rounded(px(11.0))
            .bg(field)
            .border_1()
            .border_color(sep_soft)
            .child(
                div()
                    .size(px(30.0))
                    .flex_shrink_0()
                    .rounded(px(8.0))
                    .bg(Hsla { a: 0.14, ..accent })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(L::FileText).size(px(14.5)).text_color(accent)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(first_name),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(secondary)
                            .child(size_label),
                    ),
            )
            .when(n > 1, |row| {
                row.child(
                    div()
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(Hsla { a: 0.16, ..accent })
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(format!("+{} more", n.saturating_sub(1))),
                )
            });

        // Main body switches cleanly by SharePhase
        let body: AnyElement = match self.phase {
            SharePhase::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(120.0))
                        .h(px(4.0))
                        .rounded_full()
                        .bg(field)
                        .overflow_hidden()
                        .child({
                            let bar = div().h_full().w(px(46.0)).rounded_full().bg(accent);
                            if anim_on {
                                bar.with_animation(
                                    "share-scan-bar",
                                    Animation::new(Duration::from_millis(1050))
                                        .repeat()
                                        .with_easing(ease_in_out),
                                    |el, t| {
                                        let x = -46.0 + t * 166.0;
                                        el.relative().left(px(x))
                                    },
                                )
                                .into_any_element()
                            } else {
                                bar.into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(secondary)
                        .child("Scanning paired devices…"),
                )
                .into_any_element(),

            SharePhase::Empty => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .px(px(14.0))
                .rounded(px(12.0))
                .bg(field)
                .border_1()
                .border_color(sep_soft)
                .child(
                    div()
                        .size(px(36.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.14, ..accent })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(L::Send).size(px(16.0)).text_color(accent)),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child("No paired devices yet"),
                )
                .child(
                    div()
                        .id("share-open-pair")
                        .px(px(14.0))
                        .py(px(6.5))
                        .rounded_full()
                        .bg(accent)
                        .text_color(theme.accent_text)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .active(|s| s.opacity(motion::PRESS_OPACITY))
                        .cursor_pointer()
                        .child("Open EasyConnect")
                        .on_click(|_, _, _| launch_easyconnect_ui()),
                )
                .into_any_element(),

            SharePhase::Ready => {
                let mut list = v_flex()
                    .id("destinations")
                    .flex_1()
                    .min_h(px(0.0))
                    .gap(px(7.0))
                    .overflow_y_scroll();

                for (i, peer) in self.peers.iter().cloned().enumerate() {
                    let label = peer.name.clone();
                    let online = peer.online;
                    let state = if online { "Online" } else { "Paired" };
                    let dot_color = if online { emerald } else { secondary };
                    let dev_icon = if is_mobile_os(&peer.os) {
                        L::Send
                    } else {
                        L::Monitor
                    };
                    let subtitle = if peer.os.trim().is_empty() {
                        state.to_owned()
                    } else {
                        format!("{} · {state}", peer.os)
                    };

                    let row = h_flex()
                        .id(("share-peer", i))
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(11.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(12.0))
                        .bg(field)
                        .border_1()
                        .border_color(sep_soft)
                        .hover(move |s| {
                            s.bg(row_hover)
                                .border_color(Hsla { a: 0.45, ..accent })
                        })
                        .active(|s| s.opacity(motion::PRESS_CARD_OPACITY))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(34.0))
                                .flex_shrink_0()
                                .rounded(px(9.5))
                                .bg(Hsla { a: 0.16, ..accent })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(dev_icon).size(px(15.5)).text_color(accent)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.5))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(label),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child({
                                            let dot = div().size(px(6.5)).rounded_full().bg(dot_color);
                                            if anim_on && online {
                                                dot.with_animation(
                                                    ("peer-online-pulse", i),
                                                    Animation::new(Duration::from_millis(1600))
                                                        .repeat()
                                                        .with_easing(pulsating_between(0.45, 1.0)),
                                                    |el, a| el.opacity(a),
                                                )
                                                .into_any_element()
                                            } else {
                                                dot.into_any_element()
                                            }
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(if online { emerald } else { secondary })
                                                .truncate()
                                                .child(subtitle),
                                        ),
                                ),
                        )
                        .child(
                            Icon::new(L::ArrowRight)
                                .size(px(14.0))
                                .text_color(secondary),
                        )
                        .on_click(cx.listener(move |me, _, _, cx| me.send(peer.clone(), cx)));

                    let animated_row: AnyElement = if anim_on {
                        let dur_ms = (motion::TAB_MS + (i as u64).min(5) * 32).min(340);
                        row.with_animation(
                            ("share-row-in", self.phase_seq * 64 + i),
                            Animation::new(Duration::from_millis(dur_ms))
                                .with_easing(ease_out_quint()),
                            |el, t| {
                                el.relative()
                                    .top(px((1.0 - t) * 7.0))
                                    .opacity(0.20 + 0.80 * t)
                            },
                        )
                        .into_any_element()
                    } else {
                        row.into_any_element()
                    };

                    list = list.child(animated_row);
                }

                list.into_any_element()
            }

            SharePhase::Sending => {
                let target = self
                    .active_peer
                    .clone()
                    .unwrap_or_else(|| "Paired device".into());
                let card_body = v_flex()
                    .flex_1()
                    .justify_center()
                    .gap(px(12.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(field)
                    .border_1()
                    .border_color(Hsla { a: 0.35, ..accent })
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .size(px(34.0))
                                    .rounded(px(9.5))
                                    .bg(Hsla { a: 0.16, ..accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(L::Send).size(px(15.5)).text_color(accent)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(target),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(secondary)
                                            .truncate()
                                            .child(self.message.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.18, ..accent })
                            .overflow_hidden()
                            .child({
                                let bar = div().h_full().w(px(110.0)).rounded_full().bg(accent);
                                if anim_on {
                                    bar.with_animation(
                                        "share-send-shimmer",
                                        Animation::new(Duration::from_millis(1150))
                                            .repeat()
                                            .with_easing(ease_in_out),
                                        |el, t| {
                                            let x = -110.0 + t * 440.0;
                                            el.relative().left(px(x))
                                        },
                                    )
                                    .into_any_element()
                                } else {
                                    bar.into_any_element()
                                }
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(secondary)
                            .child("You can close this card — a Windows notification will confirm completion."),
                    );
                motion::enter_tab_flex(card_body, ("share-sending", self.phase_seq), 6.0)
            }

            SharePhase::Delivered => {
                let check_col = if emperor { gold } else { emerald };
                let card_body = v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(field)
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..check_col })
                    .child(
                        div()
                            .size(px(42.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.18, ..check_col })
                            .border_1()
                            .border_color(Hsla { a: 0.45, ..check_col })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(L::Check).size(px(20.0)).text_color(check_col)),
                    )
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .child(self.message.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(secondary)
                            .child("Saved on the receiving device"),
                    );
                motion::enter_tab_flex(card_body, ("share-delivered", self.phase_seq), 6.0)
            }

            SharePhase::Failed => {
                let card_body = v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(field)
                    .border_1()
                    .border_color(Hsla { a: 0.42, ..danger })
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(danger)
                            .child("Transfer couldn't finish"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(secondary)
                            .child(self.message.clone()),
                    )
                    .when(!self.peers.is_empty(), |col| {
                        col.child(
                            div()
                                .id("share-retry")
                                .px(px(14.0))
                                .py(px(6.0))
                                .rounded_full()
                                .bg(btn_bg)
                                .hover(move |s| s.bg(btn_hover))
                                .active(|s| s.opacity(motion::PRESS_OPACITY))
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Choose another device")
                                .on_click(cx.listener(|me, _, _, cx| me.reset_to_list(cx))),
                        )
                    });
                motion::enter_tab_flex(card_body, ("share-failed", self.phase_seq), 6.0)
            }
        };

        // Quiet Apple-style footer: Open EasyConnect on left, subtle Cancel/Done on right
        let dismiss_label = match self.phase {
            SharePhase::Delivered => "Done",
            SharePhase::Sending => "Close",
            _ => "Cancel",
        };
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .pt(px(4.0))
            .border_t_1()
            .border_color(sep_soft)
            .child(
                h_flex()
                    .id("share-open-app")
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .hover(move |s| s.bg(row_hover))
                    .active(|s| s.opacity(motion::PRESS_OPACITY))
                    .cursor_pointer()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child("Open EasyConnect"),
                    )
                    .child(Icon::new(L::ExternalLink).size(px(11.5)).text_color(accent))
                    .on_click(|_, _, _| launch_easyconnect_ui()),
            )
            .child(
                div()
                    .id("dismiss")
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded(px(9.0))
                    .bg(if self.phase == SharePhase::Delivered {
                        accent
                    } else {
                        btn_bg
                    })
                    .text_color(if self.phase == SharePhase::Delivered {
                        theme.accent_text
                    } else {
                        text
                    })
                    .border_1()
                    .border_color(if emperor && self.phase != SharePhase::Delivered {
                        gold
                    } else {
                        sep_soft
                    })
                    .hover(move |b| b.bg(btn_hover))
                    .active(|s| s.opacity(motion::PRESS_OPACITY))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(dismiss_label)
                    .on_click(|_, window, _| window.remove_window()),
            );

        let shell = v_flex()
            .id("easyspace-share-sheet")
            .track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, window, _| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .size_full()
            .p(px(16.0))
            .gap(px(11.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(outer_border)
            .text_color(text)
            .child(header)
            .child(file_strip)
            .child(body)
            .child(footer);

        if anim_on {
            shell
                .with_animation(
                    "share-sheet-appear",
                    Animation::new(Duration::from_millis(motion::PANEL_MS))
                        .with_easing(ease_out_quint()),
                    |el, t| {
                        el.relative()
                            .top(px((1.0 - t) * 8.0))
                            .opacity(0.25 + 0.75 * t)
                    },
                )
                .into_any_element()
        } else {
            shell.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{format_bytes, is_mobile_os};

    #[test]
    fn formats_file_sizes_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(2_500_000), "2.4 MB");
        assert_eq!(format_bytes(2_147_483_648), "2.00 GB");
    }

    #[test]
    fn detects_mobile_peer_os() {
        assert!(is_mobile_os("Android 15"));
        assert!(is_mobile_os("iOS"));
        assert!(!is_mobile_os("Windows 11"));
    }
}
