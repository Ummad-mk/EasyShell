//! EasyStart 4th option (`MacTab::Search`): ATON-style universal search view with dedicated
//! category pills (`All`, `Applications`, `Files`, `Actions`), immediately highlighted Best Match,
//! optional side preview panel with `Open file` / `Open location` (EasyFiles + Explorer fallback),
//! and subtle `Powered by ATON` footer branding.
//!
//! Reuses `StartView`'s existing instant search (`self.entries`), installed apps (`self.apps`),
//! recent files (`self.recs`), and quick actions (`mac::ACTIONS`) with zero extra background
//! processes or blocking disk scans.

use std::path::PathBuf;

use rf_win::dock::startrecent::Source;

use super::mac::{self, QuickAction, SearchCat};
use super::*;

#[derive(Clone)]
enum SearchHit {
    File {
        title: String,
        subtitle: String,
        badge: String,
        badge_rgb: u32,
        meta: String,
        path: PathBuf,
        is_dir: bool,
        kind_label: String,
        size_bytes: Option<u64>,
    },
    App {
        app: AppEntry,
        subtitle: String,
        meta: String,
    },
    Action {
        action: QuickAction,
        icon: L,
        tint_hex: u32,
        title: String,
        subtitle: String,
    },
    Setting {
        entry: Entry,
        title: String,
        subtitle: String,
    },
}

impl SearchHit {
    fn title(&self) -> &str {
        match self {
            Self::File { title, .. } | Self::Action { title, .. } | Self::Setting { title, .. } => title,
            Self::App { app, .. } => &app.name,
        }
    }

    fn subtitle(&self) -> &str {
        match self {
            Self::File { subtitle, .. }
            | Self::App { subtitle, .. }
            | Self::Action { subtitle, .. }
            | Self::Setting { subtitle, .. } => subtitle,
        }
    }

    fn meta(&self) -> &str {
        match self {
            Self::File { meta, .. } | Self::App { meta, .. } => meta,
            Self::Action { .. } => "Action",
            Self::Setting { .. } => "Setting",
        }
    }

    fn is_file_like(&self) -> bool {
        matches!(self, Self::File { .. })
    }
}

fn file_badge(path: &std::path::Path, is_dir: bool) -> (String, u32, String) {
    if is_dir {
        return ("DIR".into(), 0xEAB308, "Folder".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => ("PDF".into(), 0xDC2626, "PDF document".into()),
        "doc" | "docx" | "odt" | "rtf" => ("W".into(), 0x2563EB, "Document".into()),
        "xls" | "xlsx" | "csv" | "ods" => ("X".into(), 0x16A34A, "Spreadsheet".into()),
        "ppt" | "pptx" | "odp" => ("P".into(), 0xEA580C, "Presentation".into()),
        "rs" | "cpp" | "c" | "h" | "hpp" | "py" | "js" | "ts" | "tsx" | "json" | "toml" | "md" => {
            ("</>".into(), 0x7C3AED, format!("{} Source", ext.to_uppercase()))
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => ("IMG".into(), 0x0891B2, "Image".into()),
        "zip" | "7z" | "rar" | "tar" | "gz" => ("ZIP".into(), 0xD97706, "Archive".into()),
        "exe" | "msi" | "msix" => ("EXE".into(), 0x475569, "Executable".into()),
        "" => ("FILE".into(), 0x475569, "File".into()),
        other => (other.chars().take(4).collect::<String>().to_uppercase(), 0x475569, format!("{} file", other.to_uppercase())),
    }
}

fn short_breadcrumb(path: &std::path::Path) -> String {
    let parent = match path.parent() {
        Some(p) => p,
        None => return String::new(),
    };
    let parts: Vec<String> = parent
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(String::from))
        .filter(|s| s != "\\" && !s.ends_with(':'))
        .collect();
    if parts.is_empty() {
        return parent.display().to_string();
    }
    let start = parts.len().saturating_sub(3);
    parts[start..].join(" / ")
}

fn format_size(bytes: u64) -> String {
    rf_core::format::size(bytes)
}

impl StartView {
    fn collect_search_hits(&self) -> Vec<SearchHit> {
        let q = self.query.trim().to_lowercase();
        let cat = self.search_cat;
        let mut hits = Vec::new();

        if !q.is_empty() {
            for entry in &self.entries {
                let Entry::Item(item) = entry;
                match &item.target {
                    Target::Path { path, dir } if matches!(cat, SearchCat::All | SearchCat::Files) => {
                        let (badge, badge_rgb, kind_label) = file_badge(path, *dir);
                        let meta = if *dir { "Folder".into() } else { kind_label.clone() };
                        hits.push(SearchHit::File {
                            title: item.title.clone(),
                            subtitle: short_breadcrumb(path),
                            badge,
                            badge_rgb,
                            meta,
                            path: path.clone(),
                            is_dir: *dir,
                            kind_label,
                            size_bytes: None,
                        });
                    }
                    Target::App { id, name } if matches!(cat, SearchCat::All | SearchCat::Apps) => {
                        hits.push(SearchHit::App {
                            app: AppEntry { id: id.clone(), name: name.clone() },
                            subtitle: "Application".into(),
                            meta: mac::classify_app(name).label().into(),
                        });
                    }
                    Target::Setting { .. } | Target::Url { .. } | Target::Web { .. } | Target::Calc { .. }
                        if matches!(cat, SearchCat::All | SearchCat::Actions) =>
                    {
                        hits.push(SearchHit::Setting {
                            entry: entry.clone(),
                            title: item.title.clone(),
                            subtitle: item.detail.clone(),
                        });
                    }
                    _ => {}
                }
            }
            if matches!(cat, SearchCat::All | SearchCat::Actions) {
                for (act, icon, tint, title, sub) in mac::ACTIONS {
                    let hay = format!("{title} {sub}").to_lowercase();
                    if hay.contains(&q) {
                        hits.push(SearchHit::Action {
                            action: act,
                            icon,
                            tint_hex: tint,
                            title: title.into(),
                            subtitle: sub.into(),
                        });
                    }
                }
            }
        } else {
            // Empty query on Search tab: surface recent files, top apps, and quick actions.
            if matches!(cat, SearchCat::All | SearchCat::Files) {
                for rec in self.recs.iter().take(if cat == SearchCat::Files { 10 } else { 4 }) {
                    if let Source::File(path) = &rec.pick.source {
                        let is_dir = path.is_dir();
                        let (badge, badge_rgb, kind_label) = file_badge(path, is_dir);
                        hits.push(SearchHit::File {
                            title: rec.pick.name.clone(),
                            subtitle: short_breadcrumb(path),
                            badge,
                            badge_rgb,
                            meta: rec.line.to_string(),
                            path: path.clone(),
                            is_dir,
                            kind_label,
                            size_bytes: None,
                        });
                    }
                }
            }
            if matches!(cat, SearchCat::All | SearchCat::Apps) {
                for app in self.apps.iter().take(if cat == SearchCat::Apps { 12 } else { 4 }) {
                    hits.push(SearchHit::App {
                        app: app.clone(),
                        subtitle: "Application".into(),
                        meta: mac::classify_app(&app.name).label().into(),
                    });
                }
            }
            if matches!(cat, SearchCat::All | SearchCat::Actions) {
                for (act, icon, tint, title, sub) in mac::ACTIONS.into_iter().take(if cat == SearchCat::Actions { 12 } else { 4 }) {
                    hits.push(SearchHit::Action {
                        action: act,
                        icon,
                        tint_hex: tint,
                        title: title.into(),
                        subtitle: sub.into(),
                    });
                }
            }
        }
        hits
    }

    pub(super) fn search_view_move(&mut self, key: &str, cx: &mut Context<Self>) {
        let n = self.collect_search_hits().len();
        if n == 0 {
            self.search_sel = 0;
            cx.notify();
            return;
        }
        let cur = self.search_sel.min(n - 1);
        self.search_sel = match key {
            "up" => cur.saturating_sub(1),
            "down" => (cur + 1).min(n - 1),
            _ => cur,
        };
        cx.notify();
    }

    pub(super) fn search_view_activate(&mut self, idx: usize, how: How, cx: &mut Context<Self>) {
        let hits = self.collect_search_hits();
        let Some(hit) = hits.get(idx).cloned() else { return };
        match hit {
            SearchHit::File { path, .. } => match how {
                How::ShowInFolder => {
                    let _ = rf_win::easyfiles_launch::reveal_file(&path);
                    self.finish(cx);
                }
                _ => {
                    Self::open_in_shell(path);
                    self.finish(cx);
                }
            },
            SearchHit::App { app, .. } => self.activate_app(app, how, cx),
            SearchHit::Action { action, .. } => self.run_quick_action(action, cx),
            SearchHit::Setting { entry, .. } => {
                if let Some(pos) = self.entries.iter().position(|e| e.key() == entry.key()) {
                    self.selection = Selection::at(&self.entries, pos);
                    self.sel_ix = pos;
                    self.activate(how, cx);
                }
            }
        }
    }

    fn hit_icon_badge(&mut self, hit: &SearchHit, size_px: f32, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        match hit {
            SearchHit::File { badge, badge_rgb, is_dir, .. } => {
                if *is_dir {
                    div()
                        .size(px(size_px))
                        .rounded(px(8.0))
                        .bg(rgba(0xEAB30824))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(L::Folder).size(px(size_px * 0.58)).text_color(rgb(0xFACC15)))
                        .into_any_element()
                } else {
                    div()
                        .size(px(size_px))
                        .rounded(px(7.0))
                        .bg(rgb(*badge_rgb))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .text_size(px((size_px * 0.30).max(8.5)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(gpui_kit::white())
                        .child(badge.clone())
                        .into_any_element()
                }
            }
            SearchHit::App { app, .. } => self.app_picture(app, size_px, pal, cx),
            SearchHit::Action { icon, tint_hex, .. } => {
                let fg: Hsla = if *tint_hex == 0xFFD60A { rgb(0x1C1C1E).into() } else { gpui_kit::white() };
                div()
                    .size(px(size_px))
                    .rounded(px(8.0))
                    .bg(rgb(*tint_hex))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(Icon::new(*icon).size(px(size_px * 0.54)).text_color(fg))
                    .into_any_element()
            }
            SearchHit::Setting { .. } => div()
                .size(px(size_px))
                .rounded(px(8.0))
                .bg(pal.placeholder_fill().hsla())
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(Icon::new(L::Settings).size(px(size_px * 0.54)).text_color(pal.text_secondary().hsla()))
                .into_any_element(),
        }
    }

    /// Renders the 4th EasyStart option (`Search`): calm high-readability cards, category tabs,
    /// Best Match highlight, optional side preview panel, and subtle `Powered by ATON` footer.
    pub(super) fn render_mac_search(&mut self, pal: Palette, _theme: ThemePalette, cx: &mut Context<Self>) -> AnyElement {
        let dark = pal.mix < 0.5;
        let show_preview = cx.try_global::<Settings>().is_none_or(|s| s.dock_start_preview_pane);
        let cyan: Hsla = if dark { rgb(0x38BDF8).into() } else { rgb(0x0284C7).into() };
        let cyan_bg: Hsla = if dark { rgba(0x38BDF81E).into() } else { rgba(0x0284C714).into() };
        let cyan_border: Hsla = if dark { rgba(0x38BDF880).into() } else { rgba(0x0284C766).into() };
        let card_bg: Hsla = if dark { rgba(0x0D161FDE).into() } else { rgba(0xF8FAFCFA).into() };
        let card_border: Hsla = if dark { rgba(0xFFFFFF16).into() } else { rgba(0x0F172A14).into() };
        let hover_bg: Hsla = if dark { rgba(0xFFFFFF0D).into() } else { rgba(0x0F172A0A).into() };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();

        let hits = self.collect_search_hits();
        if self.search_sel >= hits.len() {
            self.search_sel = 0;
        }
        let sel_idx = self.search_sel;

        // Category pills row + Preview toggle button
        let mut pills = h_flex().gap(px(4.0)).items_center();
        for cat in SearchCat::ALL {
            let on = self.search_cat == cat;
            pills = pills.child(
                h_flex()
                    .id(("aton-cat", cat as usize))
                    .px(px(10.0))
                    .h(px(26.0))
                    .gap(px(5.0))
                    .items_center()
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { cyan_border } else { transparent_black() })
                    .bg(if on { cyan_bg } else { transparent_black() })
                    .when(!on, |d| d.hover(move |s| s.bg(hover_bg)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.search_cat = cat;
                        me.search_sel = 0;
                        cx.notify();
                    }))
                    .child(Icon::new(cat.icon()).size(px(12.5)).text_color(if on { cyan } else { secondary }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(if on { text } else { secondary })
                            .child(cat.label()),
                    ),
            );
        }

        let preview_toggle = h_flex()
            .id("aton-preview-toggle")
            .px(px(8.0))
            .h(px(24.0))
            .gap(px(4.0))
            .items_center()
            .rounded(px(7.0))
            .cursor_pointer()
            .border_1()
            .border_color(if show_preview { cyan_border } else { card_border })
            .bg(if show_preview { cyan_bg } else { transparent_black() })
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                crate::settings::update(cx, |st| st.dock_start_preview_pane = !st.dock_start_preview_pane);
            }))
            .child(Icon::new(L::PanelRight).size(px(12.0)).text_color(if show_preview { cyan } else { secondary }))
            .child(div().text_size(px(10.5)).text_color(if show_preview { text } else { secondary }).child("Preview"));

        let top_strip = h_flex()
            .w_full()
            .flex_shrink_0()
            .pb(px(8.0))
            .mb(px(6.0))
            .border_b_1()
            .border_color(card_border)
            .justify_between()
            .items_center()
            .child(pills)
            .child(preview_toggle);

        // Left column: Best match + More results
        let mut left = v_flex()
            .id("aton-search-list")
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(4.0))
            .pr(px(if show_preview { 10.0 } else { 0.0 }));

        if hits.is_empty() {
            left = left.child(
                div()
                    .w_full()
                    .py(px(42.0))
                    .text_center()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child("No matching items"),
            );
        } else {
            for (idx, hit) in hits.iter().enumerate() {
                if idx == 0 {
                    left = left.child(
                        div()
                            .pb(px(2.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text)
                            .child("Best match"),
                    );
                } else if idx == 1 {
                    left = left.child(
                        div()
                            .pt(px(8.0))
                            .pb(px(2.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(secondary)
                            .child(if self.search_cat == SearchCat::Files { "More files" } else { "More results" }),
                    );
                }
                let is_sel = idx == sel_idx;
                let is_best = idx == 0;
                let icon_el = self.hit_icon_badge(hit, 30.0, pal, cx);
                let title = hit.title().to_string();
                let sub = hit.subtitle().to_string();
                let meta = hit.meta().to_string();
                left = left.child(
                    h_flex()
                        .id(("aton-hit", idx))
                        .w_full()
                        .min_h(px(if is_best { 52.0 } else { 44.0 }))
                        .px(px(10.0))
                        .py(px(6.0))
                        .gap(px(10.0))
                        .items_center()
                        .rounded(px(10.0))
                        .cursor_pointer()
                        .border_1()
                        .border_color(if is_sel || is_best { cyan_border } else { transparent_black() })
                        .bg(if is_sel {
                            cyan_bg
                        } else if is_best {
                            if dark { rgba(0x38BDF812).into() } else { rgba(0x0284C70D).into() }
                        } else {
                            transparent_black()
                        })
                        .when(!is_sel, |d| d.hover(move |s| s.bg(hover_bg)))
                        .on_click(cx.listener(move |me, ev: &ClickEvent, _, cx| {
                            me.search_sel = idx;
                            if ev.click_count() >= 2 {
                                me.search_view_activate(idx, How::Open, cx);
                            } else {
                                cx.notify();
                            }
                        }))
                        .child(icon_el)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(if is_best || is_sel { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(text)
                                        .truncate()
                                        .child(title),
                                )
                                .when(!sub.is_empty(), |d| {
                                    d.child(div().text_size(px(10.5)).text_color(secondary).truncate().child(sub))
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .text_color(secondary)
                                .child(meta),
                        ),
                );
            }
        }

        // Right column: optional side preview panel
        let preview_panel = (show_preview && !hits.is_empty()).then(|| {
            let active_hit = hits[sel_idx].clone();
            let preview_card_visual: AnyElement = match &active_hit {
                SearchHit::File { badge, badge_rgb, is_dir, title, .. } => {
                    if *is_dir {
                        div()
                            .w(px(116.0))
                            .h(px(116.0))
                            .rounded(px(14.0))
                            .bg(rgba(0xEAB3081C))
                            .border_1()
                            .border_color(rgba(0xEAB30844))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(L::Folder).size(px(54.0)).text_color(rgb(0xFACC15)))
                            .into_any_element()
                    } else {
                        v_flex()
                            .relative()
                            .w(px(108.0))
                            .h(px(132.0))
                            .p(px(10.0))
                            .gap(px(6.0))
                            .rounded(px(10.0))
                            .bg(rgb(0xF8FAFC))
                            .border_1()
                            .border_color(rgba(0x00000018))
                            .child(
                                div()
                                    .self_end()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(rgb(*badge_rgb))
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(gpui_kit::white())
                                    .child(badge.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0x0F172A))
                                    .line_clamp(2)
                                    .child(title.clone()),
                            )
                            .child(div().h(px(3.0)).w_full().rounded_full().bg(rgba(0x0F172A22)))
                            .child(div().h(px(3.0)).w(px(70.0)).rounded_full().bg(rgba(0x0F172A18)))
                            .child(div().h(px(3.0)).w(px(56.0)).rounded_full().bg(rgba(0x0F172A14)))
                            .into_any_element()
                    }
                }
                other => self.hit_icon_badge(other, 64.0, pal, cx),
            };

            let detail_line = match &active_hit {
                SearchHit::File { kind_label, path, is_dir, size_bytes, .. } => {
                    let size = (*size_bytes).or_else(|| (!*is_dir).then(|| std::fs::metadata(path).ok().map(|m| m.len())).flatten());
                    match size {
                        Some(b) => format!("{kind_label} · {}", format_size(b)),
                        None => kind_label.clone(),
                    }
                }
                SearchHit::App { meta, .. } => format!("Application · {meta}"),
                SearchHit::Action { subtitle, .. } => subtitle.clone(),
                SearchHit::Setting { subtitle, .. } => subtitle.clone(),
            };

            let location_line = match &active_hit {
                SearchHit::File { subtitle, .. } => Some(subtitle.clone()),
                _ => None,
            };

            let has_location = active_hit.is_file_like();
            let open_label = if active_hit.is_file_like() { "Open file" } else { "Open" };

            v_flex()
                .w(px(236.0))
                .flex_shrink_0()
                .h_full()
                .p(px(14.0))
                .gap(px(10.0))
                .rounded(px(14.0))
                .bg(card_bg)
                .border_1()
                .border_color(card_border)
                .items_center()
                .justify_center()
                .child(preview_card_visual)
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text)
                                .line_clamp(2)
                                .child(active_hit.title().to_string()),
                        )
                        .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(detail_line))
                        .when_some(location_line, |d, loc| {
                            d.child(
                                h_flex()
                                    .pt(px(2.0))
                                    .gap(px(4.0))
                                    .items_center()
                                    .child(Icon::new(L::Folder).size(px(11.5)).text_color(secondary))
                                    .child(div().text_size(px(10.5)).text_color(secondary).truncate().child(loc)),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap(px(6.0))
                        .pt(px(4.0))
                        .child(
                            h_flex()
                                .id("aton-open-btn")
                                .flex_1()
                                .h(px(32.0))
                                .gap(px(5.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .bg(cyan)
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if dark { Hsla::from(rgb(0x082F49)) } else { gpui_kit::white() })
                                .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.search_view_activate(sel_idx, How::Open, cx);
                                }))
                                .child(Icon::new(L::ExternalLink).size(px(12.5)).text_color(if dark { Hsla::from(rgb(0x082F49)) } else { gpui_kit::white() }))
                                .child(open_label),
                        )
                        .when(has_location, |d| {
                            d.child(
                                h_flex()
                                    .id("aton-locate-btn")
                                    .flex_1()
                                    .h(px(32.0))
                                    .gap(px(5.0))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(8.0))
                                    .bg(hover_bg)
                                    .border_1()
                                    .border_color(card_border)
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text)
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.search_view_activate(sel_idx, How::ShowInFolder, cx);
                                    }))
                                    .child(Icon::new(L::FolderOpen).size(px(12.0)).text_color(secondary))
                                    .child("Open location"),
                            )
                        }),
                )
        });

        // Subtle footer: Powered by ATON + keycap hints
        let keycap = |label: &'static str| {
            div()
                .px(px(5.0))
                .py(px(1.5))
                .rounded(px(4.5))
                .bg(hover_bg)
                .border_1()
                .border_color(card_border)
                .text_size(px(9.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text)
                .child(label)
        };

        let footer = h_flex()
            .w_full()
            .flex_shrink_0()
            .pt(px(8.0))
            .mt(px(6.0))
            .border_t_1()
            .border_color(card_border)
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .gap(px(4.0))
                    .items_center()
                    .text_size(px(10.5))
                    .text_color(secondary)
                    .child("Powered by")
                    .child(div().font_weight(FontWeight::BOLD).text_color(text).child("ATON")),
            )
            .child(
                h_flex()
                    .gap(px(10.0))
                    .items_center()
                    .text_size(px(10.0))
                    .text_color(secondary)
                    .child(h_flex().gap(px(3.0)).items_center().child(keycap("↑")).child(keycap("↓")).child("Navigate"))
                    .child(h_flex().gap(px(4.0)).items_center().child(keycap("Enter")).child("Open")),
            );

        v_flex()
            .size_full()
            .min_h_0()
            .child(top_strip)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_start()
                    .child(left)
                    .children(preview_panel),
            )
            .child(footer)
            .into_any_element()
    }
}
