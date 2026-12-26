//! "Save window layout" and "Restore window layout" (11.7). One layout for each set of screens, so that the desk with two screens
//! and the laptop on its own each keep theirs. Kept in `window-layouts.json` beside the settings.

use std::collections::BTreeMap;
use std::path::Path;

use gpui_kit::App;
use gpui_kit::assets::IconName as L;
use rf_win::dock::layouts::{self, Placed};

use super::osd;
use crate::t;

type Layouts = BTreeMap<String, Vec<Placed>>;

/// What names a set of screens: their rectangles.
fn screens() -> String {
    let mut all: Vec<String> = rf_win::dock::monitors::displays()
        .iter()
        .map(|d| format!("{},{},{}x{}", d.info.rect.left, d.info.rect.top, d.info.rect.width(), d.info.rect.height()))
        .collect();
    all.sort();
    all.join(";")
}

fn read(path: &Path) -> Layouts {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn path() -> Option<std::path::PathBuf> {
    crate::settings::app_dir().map(|d| d.join("window-layouts.json"))
}

pub fn save(cx: &mut App) {
    let Some(path) = path() else { return };
    let key = screens();
    cx.spawn(async move |cx| {
        let done = cx
            .background_executor()
            .spawn(async move {
                let mut all = read(&path);
                all.insert(key, layouts::capture());
                serde_json::to_string(&all).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&path, s).map_err(|e| e.to_string()))
            })
            .await;
        cx.update(|_| match done {
            Ok(()) => osd::show(osd::OsdKind::Done(L::LayoutGrid, t!("Pencere düzeni kaydedildi"), true)),
            Err(e) => osd::failed(t!("Pencere düzeni kaydedilemedi"), e),
        });
    })
    .detach();
}

pub fn restore(cx: &mut App) {
    let Some(path) = path() else { return };
    let key = screens();
    cx.spawn(async move |cx| {
        let moved = cx.background_executor().spawn(async move { read(&path).get(&key).map(|saved| layouts::restore(saved)) }).await;
        cx.update(|_| match moved {
            Some(_) => osd::show(osd::OsdKind::Done(L::LayoutGrid, t!("Pencere düzeni geri yüklendi"), true)),
            None => osd::show(osd::OsdKind::Done(L::LayoutGrid, t!("Bu ekranlar için kayıtlı düzen yok"), false)),
        });
    })
    .detach();
}
