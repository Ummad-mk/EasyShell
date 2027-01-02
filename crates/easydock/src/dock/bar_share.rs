//! EasyBar file drops use the agent directly. Nothing is sent before a click.
use gpui_kit::*;
use rf_win::easyconnect_ipc as ipc;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) fn open(files: &[PathBuf], cx: &mut App) {
    if files.is_empty() {
        return;
    }
    let files = files.to_vec();
    let bounds = Bounds::centered(None, size(px(386.), px(326.)), cx);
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
        let op = format!("{}-{}", self.operation, peer.id);
        let task = cx.background_executor().spawn(async move {
            ipc::send_local_files(&op, &op, &peer.id, &paths)
                .or_else(|err| ipc::get_transfer_by_operation(&op, &op).map_err(|_| err))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |me, cx| {
                me.busy = false;
                me.message = match result {
                    Ok(_) => {
                        me.sent = true;
                        format!("Queued for {}", peer.name)
                    }
                    Err(e) => format!("Could not queue files. {e}"),
                };
                cx.notify();
            });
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
                let state = if peer.online { "Connected" } else { "Paired" };
                list = list.child(
                    div()
                        .id(("share", i))
                        .flex()
                        .items_center()
                        .justify_between()
                        .mb(px(7.))
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(rgb(0x19353f))
                        .hover(|s| s.bg(rgb(0x15565c)))
                        .cursor_pointer()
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
            .p(px(20.))
            .gap(px(12.))
            .bg(rgb(0x0e1c27))
            .text_color(rgb(0xf3fcff))
            .text_size(px(15.))
            .child(
                div()
                    .text_size(px(23.))
                    .font_weight(FontWeight::BOLD)
                    .child(format!("Share {n} file{}", if n == 1 { "" } else { "s" })),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(0xb7ced8))
                    .child(self.message.clone()),
            )
            .child(list)
            .child(
                div()
                    .id("dismiss")
                    .flex()
                    .justify_center()
                    .py(px(8.))
                    .rounded_full()
                    .bg(rgb(0x107f7c))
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
