//! Hub-only **EasySystem** suite entry point (`EasySystem.exe`).
//!
//! Design guarantees (Queue Item 4):
//! - Does NOT call `Settings::load()`, create shell config files, install shell hooks,
//!   start `EasySpace` / dock, or auto-start `easyconnect-agent`.
//! - Exits cleanly when the window closes (`QuitMode::LastWindowClosed`); zero resident broker.
//! - Uses its own single-instance group (`easysystem-hub`), separate from standalone `EasySpaceHub`.
//! - Runs read-only module and IPC discovery strictly off the UI thread with bounded timeouts.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::easyconnect_ipc::{self, AgentProbeState, ConsentDecision, PeerSummary, PendingOffer, SurfaceOwner};
use rf_win::easyfiles_launch;
use rf_win::suite_settings::{self, SuiteSettings, SuiteThemeMode};

use crate::theme::Palette;

pub const SUITE_HUB_APP: &str = "easysystem-hub";
const PROBE_TIMEOUT_MS: u32 = 500;
const SUPPORTED_IPC_VERSION: u32 = 1;

static SUITE_LOGO_PNG: &[u8] = include_bytes!("../../../assests/EasySystem.png");

fn suite_logo_image() -> Option<Arc<gpui_kit::Image>> {
    static CACHE: OnceLock<Option<Arc<gpui_kit::Image>>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            Some(Arc::new(gpui_kit::Image::from_bytes(
                gpui_kit::ImageFormat::Png,
                SUITE_LOGO_PNG.to_vec(),
            )))
        })
        .clone()
}

fn suite_root_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let hub_dir = exe.parent()?;
    hub_dir.parent().map(PathBuf::from)
}

#[derive(Clone, Debug)]
struct DiscoverySnapshot {
    easyspace_exe: Option<PathBuf>,
    easyspace_hub: Option<PathBuf>,
    easyfiles_exe: Option<PathBuf>,
    easyconnect_ui: Option<PathBuf>,
    agent_pipe: String,
    agent: AgentProbeState,
    pending_offers: Vec<PendingOffer>,
    peers: Vec<PeerSummary>,
}

impl DiscoverySnapshot {
    fn gather() -> Self {
        let root = suite_root_dir();
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let first_file = |candidates: Vec<Option<PathBuf>>| -> Option<PathBuf> {
            candidates.into_iter().flatten().find(|p| p.is_file())
        };
        let easyspace_exe = first_file(vec![
            root.as_ref().map(|r| r.join("easyspace").join("EasySpace.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySystem").join("easyspace").join("EasySpace.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySpace").join("EasySpace.exe")),
        ]);
        let easyspace_hub = first_file(vec![
            root.as_ref().map(|r| r.join("easyspace").join("EasySpaceHub.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySystem").join("easyspace").join("EasySpaceHub.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySpace").join("EasySpaceHub.exe")),
        ]);
        let easyfiles_exe = first_file(vec![
            root.as_ref().map(|r| r.join("easyfiles").join("easyfiles.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySystem").join("easyfiles").join("easyfiles.exe")),
            easyfiles_launch::find_easyfiles(),
        ]);
        let easyconnect_ui = first_file(vec![
            root.as_ref().map(|r| r.join("easyconnect").join("easyconnect-ui.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasySystem").join("easyconnect").join("easyconnect-ui.exe")),
            local.as_ref().map(|d| d.join("Programs").join("EasyConnect").join("easyconnect-ui.exe")),
        ]);
        let agent_pipe = easyconnect_ipc::pipe_name();
        let agent = easyconnect_ipc::probe_status_timeout(&agent_pipe, PROBE_TIMEOUT_MS, SUPPORTED_IPC_VERSION);
        let (pending_offers, peers) = if matches!(agent, AgentProbeState::Ready { .. }) {
            (
                easyconnect_ipc::list_pending_offers("hub-offers").unwrap_or_default(),
                easyconnect_ipc::list_peers().unwrap_or_default(),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        Self {
            easyspace_exe,
            easyspace_hub,
            easyfiles_exe,
            easyconnect_ui,
            agent_pipe,
            agent,
            pending_offers,
            peers,
        }
    }
}

pub struct SuiteHubView {
    snapshot: Option<DiscoverySnapshot>,
    refreshing: bool,
    last_message: Option<String>,
    suite_prefs: SuiteSettings,
    prefs_read_only: bool,
    prefs_recovered: bool,
}

impl SuiteHubView {
    fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let loaded = suite_settings::default_path()
            .map(|p| suite_settings::load_from(&p))
            .unwrap_or(suite_settings::LoadedSuiteSettings {
                settings: SuiteSettings::default(),
                read_only: false,
                recovered_from_backup: false,
            });
        let mut view = Self {
            snapshot: None,
            refreshing: false,
            last_message: None,
            suite_prefs: loaded.settings,
            prefs_read_only: loaded.read_only,
            prefs_recovered: loaded.recovered_from_backup,
        };
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let snap = cx.background_executor().spawn(async { DiscoverySnapshot::gather() }).await;
            let _ = this.update(cx, |me, cx| {
                me.snapshot = Some(snap);
                me.refreshing = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_downloads(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = easyfiles_launch::default_downloads_dir() else {
            self.last_message = Some("Downloads folder not found.".into());
            cx.notify();
            return;
        };
        match easyfiles_launch::open_folder(&dir) {
            Ok(out) => {
                let via = match out.target {
                    easyfiles_launch::LaunchTarget::EasyFiles => "EasyFiles",
                    easyfiles_launch::LaunchTarget::Explorer => "Explorer (fallback)",
                };
                self.last_message = Some(format!("Opened {} in {via}.", dir.display()));
            }
            Err(e) => self.last_message = Some(format!("Could not open folder: {e}")),
        }
        cx.notify();
    }

    fn reveal_downloads(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = easyfiles_launch::default_downloads_dir() else {
            self.last_message = Some("Downloads folder not found.".into());
            cx.notify();
            return;
        };
        match easyfiles_launch::reveal_file(&dir) {
            Ok(out) => {
                let via = match out.target {
                    easyfiles_launch::LaunchTarget::EasyFiles => "EasyFiles --select",
                    easyfiles_launch::LaunchTarget::Explorer => "Explorer /select (fallback)",
                };
                self.last_message = Some(format!("Revealed {} via {via}.", dir.display()));
            }
            Err(e) => self.last_message = Some(format!("Could not reveal path: {e}")),
        }
        cx.notify();
    }

    fn launch_app(&mut self, path: Option<PathBuf>, name: &'static str, cx: &mut Context<Self>) {
        let Some(path) = path else {
            self.last_message = Some(format!("{name} is not installed yet."));
            cx.notify();
            return;
        };
        match std::process::Command::new(&path).spawn() {
            Ok(_) => self.last_message = Some(format!("Launched {name}.")),
            Err(e) => self.last_message = Some(format!("Could not launch {name}: {e}")),
        }
        cx.notify();
    }

    fn open_easyspace(&mut self, cx: &mut Context<Self>) {
        let path = self.snapshot.as_ref().and_then(|s| s.easyspace_exe.clone());
        self.launch_app(path, "EasySpace", cx);
    }

    fn open_easyspace_hub(&mut self, cx: &mut Context<Self>) {
        let path = self.snapshot.as_ref().and_then(|s| s.easyspace_hub.clone());
        self.launch_app(path, "EasySpace Hub", cx);
    }

    fn open_easyfiles(&mut self, cx: &mut Context<Self>) {
        let path = self.snapshot.as_ref().and_then(|s| s.easyfiles_exe.clone());
        self.launch_app(path, "EasyFiles", cx);
    }

    fn open_easyconnect(&mut self, cx: &mut Context<Self>) {
        let path = self.snapshot.as_ref().and_then(|s| s.easyconnect_ui.clone());
        self.launch_app(path, "EasyConnect", cx);
    }

    fn decide_pending_offer(&mut self, offer_id: String, decision: ConsentDecision, cx: &mut Context<Self>) {
        let op_id = format!(
            "hub-{}-{}",
            offer_id,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        self.last_message = Some("Submitting consent decision...".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let claimed = easyconnect_ipc::claim_offer("hub-claim", &offer_id, SurfaceOwner::Hub, 30)?;
                    if !claimed {
                        return Err(easyconnect_ipc::IpcError::Agent("Another surface owns this offer prompt.".into()));
                    }
                    easyconnect_ipc::decide_offer("hub-decide", &op_id, &offer_id, decision, SurfaceOwner::Hub)
                })
                .await;
            let _ = this.update(cx, |me, cx| {
                match result {
                    Ok(r) => me.last_message = Some(format!("Offer {} -> {} (already_decided={}).", r.offer_id, r.state, r.already_decided)),
                    Err(e) => me.last_message = Some(format!("Consent action failed: {e}")),
                }
                me.refresh(cx);
            });
        })
        .detach();
    }

    fn revoke_trusted_peer(&mut self, device_id: String, peer_name: String, cx: &mut Context<Self>) {
        self.last_message = Some(format!("Revoking {peer_name}..."));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { easyconnect_ipc::revoke_peer(&device_id) })
                .await;
            let _ = this.update(cx, |me, cx| {
                match result {
                    Ok(msg) => me.last_message = Some(format!("Revoked {peer_name}: {msg}")),
                    Err(e) => me.last_message = Some(format!("Revoke failed: {e}")),
                }
                me.refresh(cx);
            });
        })
        .detach();
    }

    fn set_peer_clipboard(&mut self, device_id: String, peer_name: String, decision: &'static str, cx: &mut Context<Self>) {
        self.last_message = Some(format!("Updating clipboard permission for {peer_name}..."));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { easyconnect_ipc::set_permission(&device_id, "clipboard_receive", decision) })
                .await;
            let _ = this.update(cx, |me, cx| {
                match result {
                    Ok(msg) => me.last_message = Some(format!("{peer_name}: {msg}")),
                    Err(e) => me.last_message = Some(format!("Permission update failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn mutate_suite_prefs(&mut self, f: impl FnOnce(&mut SuiteSettings), cx: &mut Context<Self>) {
        if self.prefs_read_only {
            self.last_message = Some("Suite settings are read-only (newer schema version).".into());
            cx.notify();
            return;
        }
        f(&mut self.suite_prefs);
        if let Some(path) = suite_settings::default_path() {
            match suite_settings::save_to(&path, &mut self.suite_prefs) {
                Ok(()) => self.last_message = Some(format!("Saved suite preferences (rev {}).", self.suite_prefs.revision)),
                Err(e) => self.last_message = Some(format!("Could not save suite preferences: {e}")),
            }
        }
        cx.notify();
    }
}

fn suite_palette(window: &Window, prefs: &SuiteSettings) -> Palette {
    if prefs.theme.sync_enabled {
        return match prefs.theme.mode {
            SuiteThemeMode::Light => Palette::light(),
            SuiteThemeMode::Dark => Palette::dark(),
            SuiteThemeMode::System => match window.appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Palette::dark(),
                _ => Palette::light(),
            },
        };
    }
    match window.appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Palette::dark(),
        _ => Palette::light(),
    }
}

fn action_btn(id: &'static str, p: &Palette, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1p5()
        .rounded(px(8.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text)
        .cursor_pointer()
        .hover(|st| st.bg(p.hover))
        .active(|st| st.opacity(0.74))
        .child(label)
}

fn module_card(
    p: &Palette,
    icon: L,
    title: &'static str,
    status: String,
    detail: String,
    actions: Vec<AnyElement>,
) -> AnyElement {
    h_flex()
        .w_full()
        .p_4()
        .gap_3()
        .items_center()
        .justify_between()
        .rounded(px(12.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .items_center()
                .child(
                    div()
                        .size(px(36.))
                        .rounded(px(10.))
                        .bg(p.selection)
                        .border_1()
                        .border_color(p.selection_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).size(px(18.)).text_color(p.accent)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(title))
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.selection)
                                        .text_xs()
                                        .text_color(p.text)
                                        .child(status),
                                ),
                        )
                        .child(div().text_xs().text_color(p.text_secondary).child(detail)),
                ),
        )
        .child(h_flex().gap_2().items_center().children(actions))
        .into_any_element()
}

impl Render for SuiteHubView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = suite_palette(window, &self.suite_prefs);
        let snap = self.snapshot.as_ref();

        let (space_status, space_detail, space_installed) = match snap.and_then(|s| s.easyspace_hub.as_ref()) {
            Some(path) => ("Installed".to_string(), path.display().to_string(), true),
            None if snap.is_none() => ("Checking...".to_string(), "Discovering local install...".to_string(), false),
            None => ("Not installed".to_string(), "Optional desktop shell module.".to_string(), false),
        };

        let (files_status, files_detail) = match snap.and_then(|s| s.easyfiles_exe.as_ref()) {
            Some(path) => ("Installed".to_string(), path.display().to_string()),
            None if snap.is_none() => ("Checking...".to_string(), "Discovering local install...".to_string()),
            None => ("Not installed".to_string(), "Explorer fallback is active for open/reveal.".to_string()),
        };

        let (conn_status, conn_detail) = match snap {
            None => ("Checking...".to_string(), format!("Probing agent pipe (timeout {PROBE_TIMEOUT_MS} ms)...")),
            Some(s) => match &s.agent {
                AgentProbeState::Absent => ("Stopped / Absent".to_string(), format!("No running agent on {}", s.agent_pipe)),
                AgentProbeState::Ready { version, trusted_count, active_sessions } => (
                    "Ready".to_string(),
                    format!("IPC v{version} · {trusted_count} trusted peer(s) · {active_sessions} active session(s)"),
                ),
                AgentProbeState::Stalled => ("Stalled".to_string(), format!("Agent timed out after {PROBE_TIMEOUT_MS} ms.")),
                AgentProbeState::Outdated { version } => (
                    "Outdated".to_string(),
                    format!("Agent IPC v{version} is older than supported v{SUPPORTED_IPC_VERSION}."),
                ),
                AgentProbeState::Incompatible { version, reason } => (
                    "Incompatible".to_string(),
                    match version {
                        Some(v) => format!("IPC v{v}: {reason}"),
                        None => reason.clone(),
                    },
                ),
            },
        };

        let mut space_actions = Vec::new();
        if snap.and_then(|s| s.easyspace_exe.as_ref()).is_some() {
            space_actions.push(
                action_btn("suite-launch-space", &p, "Launch EasySpace")
                    .on_click(cx.listener(|me, _, _, cx| me.open_easyspace(cx)))
                    .into_any_element(),
            );
        }
        if space_installed {
            space_actions.push(
                action_btn("suite-open-space", &p, "Settings Hub")
                    .on_click(cx.listener(|me, _, _, cx| me.open_easyspace_hub(cx)))
                    .into_any_element(),
            );
        }

        let mut files_actions = Vec::new();
        if snap.and_then(|s| s.easyfiles_exe.as_ref()).is_some() {
            files_actions.push(
                action_btn("suite-launch-files", &p, "Open EasyFiles")
                    .on_click(cx.listener(|me, _, _, cx| me.open_easyfiles(cx)))
                    .into_any_element(),
            );
        }
        files_actions.push(
            action_btn("suite-open-downloads", &p, "Downloads")
                .on_click(cx.listener(|me, _, _, cx| me.open_downloads(cx)))
                .into_any_element(),
        );
        files_actions.push(
            action_btn("suite-reveal-downloads", &p, "Reveal")
                .on_click(cx.listener(|me, _, _, cx| me.reveal_downloads(cx)))
                .into_any_element(),
        );

        let mut conn_actions = Vec::new();
        if snap.and_then(|s| s.easyconnect_ui.as_ref()).is_some() {
            conn_actions.push(
                action_btn("suite-launch-connect", &p, "Open EasyConnect")
                    .on_click(cx.listener(|me, _, _, cx| me.open_easyconnect(cx)))
                    .into_any_element(),
            );
        }

        let offers: Vec<PendingOffer> = snap.map(|s| s.pending_offers.clone()).unwrap_or_default();
        let offer_cards: Vec<AnyElement> = offers
            .into_iter()
            .enumerate()
            .map(|(idx, offer)| {
                let accept_id = offer.offer_id.clone();
                let reject_id = offer.offer_id.clone();
                let label = format!("Incoming from {}", offer.peer_name);
                let detail = format!(
                    "{} item(s) · {} bytes · offer {}",
                    offer.item_count, offer.total_bytes, offer.offer_id
                );
                let actions = vec![
                    div()
                        .id(("suite-offer-accept", idx))
                        .px_3()
                        .py_1p5()
                        .rounded(px(8.))
                        .bg(p.accent)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent_text)
                        .cursor_pointer()
                        .on_click(cx.listener(move |me, _, _, cx| {
                            me.decide_pending_offer(accept_id.clone(), ConsentDecision::Accept, cx);
                        }))
                        .child("Accept")
                        .into_any_element(),
                    div()
                        .id(("suite-offer-reject", idx))
                        .px_3()
                        .py_1p5()
                        .rounded(px(8.))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .cursor_pointer()
                        .hover(|st| st.bg(p.hover))
                        .on_click(cx.listener(move |me, _, _, cx| {
                            me.decide_pending_offer(reject_id.clone(), ConsentDecision::Reject, cx);
                        }))
                        .child("Reject")
                        .into_any_element(),
                ];
                module_card(&p, L::Download, "Pending transfer", "Awaiting approval".into(), format!("{label} · {detail}"), actions)
            })
            .collect();

        let peers: Vec<PeerSummary> = snap.map(|s| s.peers.clone()).unwrap_or_default();
        let peer_cards: Vec<AnyElement> = peers
            .into_iter()
            .enumerate()
            .map(|(idx, peer)| {
                let status = if !peer.trusted {
                    "Revoked"
                } else if peer.online {
                    "Online"
                } else {
                    "Offline"
                };
                let id_allow = peer.id.clone();
                let name_allow = peer.name.clone();
                let id_deny = peer.id.clone();
                let name_deny = peer.name.clone();
                let id_rev = peer.id.clone();
                let name_rev = peer.name.clone();
                let mut actions = Vec::new();
                if peer.trusted {
                    actions.push(
                        div()
                            .id(("suite-peer-clip-allow", idx))
                            .px_2p5()
                            .py_1()
                            .rounded(px(7.))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .cursor_pointer()
                            .hover(|st| st.bg(p.hover))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                me.set_peer_clipboard(id_allow.clone(), name_allow.clone(), "allow", cx);
                            }))
                            .child("Allow clip")
                            .into_any_element(),
                    );
                    actions.push(
                        div()
                            .id(("suite-peer-clip-deny", idx))
                            .px_2p5()
                            .py_1()
                            .rounded(px(7.))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .cursor_pointer()
                            .hover(|st| st.bg(p.hover))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                me.set_peer_clipboard(id_deny.clone(), name_deny.clone(), "deny", cx);
                            }))
                            .child("Deny clip")
                            .into_any_element(),
                    );
                    actions.push(
                        div()
                            .id(("suite-peer-revoke", idx))
                            .px_2p5()
                            .py_1()
                            .rounded(px(7.))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.danger)
                            .text_xs()
                            .text_color(p.danger)
                            .cursor_pointer()
                            .hover(|st| st.bg(p.hover))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                me.revoke_trusted_peer(id_rev.clone(), name_rev.clone(), cx);
                            }))
                            .child("Revoke")
                            .into_any_element(),
                    );
                }
                module_card(
                    &p,
                    L::Monitor,
                    "Paired device",
                    status.into(),
                    format!("{} ({}) · {}", peer.name, peer.os, peer.id),
                    actions,
                )
            })
            .collect();

        let mode_label = match self.suite_prefs.theme.mode {
            SuiteThemeMode::System => "System",
            SuiteThemeMode::Light => "Light",
            SuiteThemeMode::Dark => "Dark",
        };
        let prefs_detail = if self.prefs_read_only {
            format!("Read-only: schema v{} is newer than supported v1.", self.suite_prefs.schema_version)
        } else if self.prefs_recovered {
            format!("Recovered from backup · rev {} · settings.json", self.suite_prefs.revision)
        } else {
            format!(
                "rev {} · theme_sync={} · reduced_motion={} · clipboard_sharing={}",
                self.suite_prefs.revision,
                self.suite_prefs.theme.sync_enabled,
                self.suite_prefs.theme.reduced_motion,
                self.suite_prefs.features.clipboard_sharing
            )
        };
        let prefs_card = module_card(
            &p,
            L::Palette,
            "Suite preferences",
            if self.prefs_read_only { "Read-only".into() } else { format!("Theme: {mode_label}") },
            prefs_detail,
            vec![
                action_btn("suite-pref-mode", &p, "Cycle theme")
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.mutate_suite_prefs(|s| {
                            s.theme.sync_enabled = true;
                            s.features.theme_sync = true;
                            s.theme.mode = match s.theme.mode {
                                SuiteThemeMode::System => SuiteThemeMode::Light,
                                SuiteThemeMode::Light => SuiteThemeMode::Dark,
                                SuiteThemeMode::Dark => SuiteThemeMode::System,
                            };
                        }, cx);
                    }))
                    .into_any_element(),
                action_btn("suite-pref-motion", &p, if self.suite_prefs.theme.reduced_motion { "Motion: Reduced" } else { "Motion: Full" })
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.mutate_suite_prefs(|s| s.theme.reduced_motion = !s.theme.reduced_motion, cx);
                    }))
                    .into_any_element(),
                action_btn("suite-pref-clip", &p, if self.suite_prefs.features.clipboard_sharing { "Clip: On" } else { "Clip: Off" })
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.mutate_suite_prefs(|s| s.features.clipboard_sharing = !s.features.clipboard_sharing, cx);
                    }))
                    .into_any_element(),
            ],
        );

        v_flex()
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .child(TitleBar::new().child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("EasySystem Hub")))
            .child(
                div()
                    .id("suite-scroll")
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(860.))
                            .mx_auto()
                            .p_6()
                            .gap_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .gap_3()
                                            .items_center()
                                            .when_some(suite_logo_image(), |row, logo| {
                                                row.child(img(logo).size(px(44.)).rounded(px(11.)))
                                            })
                                            .child(
                                                v_flex()
                                                    .gap_0p5()
                                                    .child(div().text_xl().font_weight(FontWeight::BOLD).child("EasySystem"))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.text_secondary)
                                                            .child("Unified desktop suite for EasySpace, EasyFiles & EasyConnect"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        action_btn("suite-refresh", &p, if self.refreshing { "Checking..." } else { "Refresh" })
                                            .on_click(cx.listener(|me, _, _, cx| me.refresh(cx))),
                                    ),
                            )
                            .child(module_card(&p, L::LayoutGrid, "EasySpace", space_status, space_detail, space_actions))
                            .child(module_card(&p, L::Folder, "EasyFiles", files_status, files_detail, files_actions))
                            .child(module_card(&p, L::Radio, "EasyConnect", conn_status, conn_detail, conn_actions))
                            .children(offer_cards)
                            .children(peer_cards)
                            .child(prefs_card)
                            .when_some(self.last_message.clone(), |d, msg| {
                                d.child(
                                    div()
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(p.card_bg)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.text_secondary)
                                        .child(msg),
                                )
                            }),
                    ),
            )
    }
}

pub fn open_suite_window(cx: &mut App) {
    if let Some(handle) = cx.windows().into_iter().find_map(|h| h.downcast::<SuiteHubView>()) {
        let _ = handle.update(cx, |_, window, _| {
            let hwnd = crate::look::window::hwnd_of(window);
            if hwnd != 0 {
                rf_win::window::bring_to_front(hwnd);
            }
            window.activate_window();
        });
        return;
    }
    let bounds = Bounds::centered(None, size(px(900.), px(560.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasySystem Hub".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(640.), px(420.))),
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    let _ = cx.open_window(opts, |window, cx| cx.new(|cx| SuiteHubView::new(window, cx)));
}

pub fn run_suite_hub() {
    crate::background::DOCK_PROCESS.store(false, Ordering::Relaxed);
    rf_win::window::set_app_id("com.easysystem.hub");

    let (guard, mut rx) = match rf_win::single_instance::acquire_app(SUITE_HUB_APP, "focus") {
        rf_win::single_instance::Role::Forwarded => return,
        rf_win::single_instance::Role::Primary(guard) => {
            let (tx, rx) = futures::channel::mpsc::unbounded::<String>();
            rf_win::single_instance::serve_app(SUITE_HUB_APP, move |m| {
                let _ = tx.unbounded_send(m);
            });
            (guard, rx)
        }
    };

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        let _keep_guard = &guard;
        rf_win::shell::mark_ui_thread();
        gpui_kit::init(cx);
        open_suite_window(cx);

        cx.spawn(async move |cx| {
            while let Some(msg) = rx.next().await {
                if msg.trim() == "focus" {
                    let _ = cx.update(open_suite_window);
                }
            }
        })
        .detach();

        cx.set_quit_mode(gpui_kit::QuitMode::LastWindowClosed);
    });
}
