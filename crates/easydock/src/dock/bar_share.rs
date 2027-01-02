//! EasyBar file drops use the agent directly. Nothing is sent before a click.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rf_win::easyconnect_ipc as ipc;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) fn open(files: &[PathBuf], cx: &mut App) {
    if files.is_empty() {
        return;
    }
    let files = files.to_vec();
    let bounds = Bounds::centered(None, size(px(430.), px(360.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasyConnect".into()),
            ..Default::default()
        }),
        is_resizable: false,
        ..Default::default()
    };
    cx.defer(move |cx| {
        if let Err(e) = cx.open_window(opts, move |window, cx| {
            window.activate_window();
            cx.new(|cx| Picker::new(files, cx))
        }) {
            log::warn!("Could not open share picker: {e}");
        }
    });
}

fn trusted_devices() -> Result<Vec<ipc::PeerSummary>, String> {
    if ipc::status().is_err() {
        use std::os::windows::process::CommandExt;
        let here = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = here.parent().ok_or("Missing EasySpace folder")?;
        let agent = [
            dir.join("easyconnect-agent.exe"),
            dir.join("EasyConnect/easyconnect-agent.exe"),
            dir.join("../EasyConnect/easyconnect-agent.exe"),
        ]
        .into_iter()
        .find(|p| p.is_file())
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

struct Picker {
    paths: Vec<String>,
    peers: Vec<ipc::PeerSummary>,
    message: String,
    operation: String,
    sent: bool,
    busy: bool,
}

impl Picker {
    fn new(files: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let paths = files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let task = cx.background_executor().spawn(async move {
            if files.len() > 100 || files.iter().any(|p| !p.is_file()) {
                return Err("Drop up to 100 regular files.".to_owned());
            }
            trusted_devices()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |me, cx| {
                me.message = match result {
                    Ok(peers) if peers.is_empty() => "Pair a device in EasyConnect first.".into(),
                    Ok(peers) => {
                        me.peers = peers;
                        "Choose a paired device to send".into()
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            paths,
            peers: Vec::new(),
            message: "Looking for devices…".into(),
            operation: format!("easybar-{stamp}"),
            sent: false,
            busy: false,
        }
    }

    fn send(&mut self, peer: ipc::PeerSummary, cx: &mut Context<Self>) {
        if self.busy || self.sent {
            return;
        }
        self.busy = true;
        self.message = format!("Queueing for {}…", peer.name);
        cx.notify();
        let paths = self.paths.clone();
        // Use a fresh operation for each attempt after a terminal failure.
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
                let (message, done, retry) = match &status {
                    Ok(receipt) => match receipt.state.as_deref() {
                        Some("completed") => (format!("Delivered to {}", peer.name), true, false),
                        Some("failed" | "denied" | "cancelled") => (
                            "Transfer ended. Check EasyConnect Activity for details.".into(),
                            true,
                            true,
                        ),
                        Some("transferring" | "running") => {
                            (format!("Sending to {}", peer.name), false, false)
                        }
                        None => (
                            "Request accepted. Follow progress in EasyConnect.".into(),
                            true,
                            false,
                        ),
                        _ => (format!("Waiting for {}", peer.name), false, false),
                    },
                    Err(error) if checks == 0 => {
                        (format!("Couldn’t start the transfer. {error}"), true, true)
                    }
                    Err(_) => ("Reconnecting to EasyConnect…".into(), false, false),
                };
                let timed_out = checks >= 360;
                if this
                    .update(cx, |me, cx| {
                        me.busy = !done && !timed_out;
                        me.sent = !retry;
                        me.message = if timed_out && !done {
                            "Follow this transfer in EasyConnect.".into()
                        } else {
                            message
                        };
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
        let n = self.paths.len();
        let mut list = div()
            .id("destinations")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll();
        if !self.sent && !self.busy {
            for (i, peer) in self.peers.iter().cloned().enumerate() {
                let label = peer.name.clone();
                let state = if peer.online { "Online" } else { "Paired" };
                list = list.child(
                    div()
                        .id(("share", i))
                        .flex()
                        .items_center()
                        .justify_between()
                        .mb(px(7.))
                        .px(px(14.))
                        .py(px(12.))
                        .border_1()
                        .border_color(rgb(0x31525b))
                        .rounded(px(12.))
                        .bg(rgb(0x19353f))
                        .hover(|s| s.bg(rgb(0x15565c)))
                        .cursor_pointer()
                        .child(
                            div()
                                .mr(px(12.))
                                .size(px(36.))
                                .rounded(px(10.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(0x15565c))
                                .text_color(rgb(0x90f4e1))
                                .font_weight(FontWeight::BOLD)
                                .child(
                                    label
                                        .chars()
                                        .next()
                                        .unwrap_or('?')
                                        .to_uppercase()
                                        .to_string(),
                                ),
                        )
                        .child(div().flex_1().truncate().child(label))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(0x70ecde))
                                .child(state),
                        )
                        .on_click(cx.listener(move |me, _, _, cx| me.send(peer.clone(), cx))),
                );
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(22.))
            .gap(px(12.))
            .bg(rgb(0x101e29))
            .text_color(rgb(0xf3fcff))
            .text_size(px(15.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0x83dfd5))
                    .child("EasyConnect"),
            )
            .child(
                div()
                    .text_size(px(25.))
                    .font_weight(FontWeight::BOLD)
                    .child(format!("Share {n} file{}", if n == 1 { "" } else { "s" })),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(0xb7ced8))
                    .child(self.message.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .bg(rgb(0x192d3a))
                    .text_size(px(13.))
                    .child(div().text_color(rgb(0x70ecde)).child("File"))
                    .child(
                        div().flex_1().truncate().child(
                            self.paths
                                .first()
                                .and_then(|p| std::path::Path::new(p).file_name())
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        ),
                    )
                    .when(n > 1, |row| row.child(format!("+{}", n.saturating_sub(1)))),
            )
            .child(list)
            .child(
                div()
                    .id("dismiss")
                    .flex()
                    .justify_center()
                    .py(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(0x31525b))
                    .hover(|button| button.bg(rgb(0x19353f)))
                    .cursor_pointer()
                    .child(if self.sent || self.busy {
                        "Close"
                    } else {
                        "Cancel"
                    })
                    .on_click(|_, window, _| window.remove_window()),
            )
    }
}
