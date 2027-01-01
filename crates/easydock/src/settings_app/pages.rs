//! The Hub's pages. ONE table of rows builds both the ten pages and the search (PLAN.md 10.3, 10.4): a setting that is a row
//! here is on its page and can be searched for, and there is no second list to forget.

use super::*;
use crate::t;

/// What a row's control is drawn from.
pub(super) struct Ctx<'a> {
    pub p: &'a Palette,
    pub s: &'a Settings,
    pub hub: &'a SettingsAppView,
    pub view: WeakEntity<SettingsAppView>,
}

#[derive(Clone, Copy)]
pub(super) enum Body {
    /// A section's name on its page.
    Heading,
    /// A part of the bar, on or off.
    BarPart(fn(&crate::settings::TopPillSettings) -> bool, fn(&mut Settings, bool)),
    /// On or off.
    Switch(fn(&Settings) -> bool, fn(&mut Settings, bool)),
    /// A card with a control at its right.
    Control(fn(&Ctx, &mut App) -> AnyElement),
    /// Something that draws all of itself.
    Block(fn(&Ctx, &mut App) -> AnyElement),
}

pub(super) struct Row {
    pub page: Category,
    pub id: &'static str,
    pub icon: L,
    pub title: &'static str,
    pub desc: &'static str,
    pub body: Body,
    /// Not drawn on its page (the page shows these together in another way), found by the search.
    pub search_only: bool,
}

fn row(page: Category, id: &'static str, icon: L, title: &'static str, desc: &'static str, body: Body) -> Row {
    Row { page, id, icon, title, desc, body, search_only: false }
}

fn draw(r: &Row, c: &Ctx, cx: &mut App) -> AnyElement {
    match r.body {
        Body::Heading => section(c.p, r.title),
        Body::BarPart(get, set) => bento_sw(r.id, c.p, r.icon, r.title, r.desc, get(&c.s.dock_top_pill), set),
        Body::Switch(get, set) => bento_sw(r.id, c.p, r.icon, r.title, r.desc, get(c.s), set),
        Body::Control(f) => card(c.p, r.icon, r.title, (!r.desc.is_empty()).then_some(r.desc), f(c, cx)),
        Body::Block(f) => f(c, cx),
    }
}

/// Switches that follow each other stand two to a line, so that no page is a long list.
fn laid_out<'a>(rows: impl Iterator<Item = &'a Row>, c: &Ctx, cx: &mut App) -> Vec<AnyElement> {
    let (mut out, mut pairs) = (Vec::new(), Vec::new());
    for r in rows {
        if matches!(r.body, Body::Switch(..) | Body::BarPart(..)) {
            pairs.push(draw(r, c, cx));
        } else {
            out.extend(bento_pairs(std::mem::take(&mut pairs)));
            out.push(draw(r, c, cx));
        }
    }
    out.extend(bento_pairs(pairs));
    out
}

pub(super) fn page(cat: Category, c: &Ctx, cx: &mut App) -> Vec<AnyElement> {
    laid_out(rows().iter().filter(|r| r.page == cat && !r.search_only), c, cx)
}

/// The rows that have every word of `query` (lowercase) in their words or their page's.
pub(super) fn matching<'a>(rows: &'a [Row], query: &str) -> Vec<&'a Row> {
    let words: Vec<&str> = query.split_whitespace().collect();
    rows.iter()
        .filter(|r| !matches!(r.body, Body::Heading))
        .filter(|r| {
            let hay = format!("{} {} {} {}", r.title, r.desc, r.page.title(), r.id).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

pub(super) fn search(query: &str, c: &Ctx, cx: &mut App) -> Vec<AnyElement> {
    let all = rows();
    laid_out(matching(&all, query).into_iter(), c, cx)
}

fn corner_options() -> Vec<(HotCornerAction, String)> {
    use HotCornerAction as A;
    vec![
        (A::None, t!("Kapalı").into()),
        (A::ShowDesktop, t!("Masaüstünü göster").into()),
        (A::EasySwitcher, "EasySwitcher".into()),
        (A::EasyStart, "EasyStart".into()),
        (A::EasySnip, "EasySnip".into()),
        (A::EasyPocket, "EasyPocket".into()),
        (A::EasyNote, "EasyNote".into()),
        (A::EasyClip, "EasyClip".into()),
        (A::Notifications, t!("Bildirimler").into()),
        (A::QuickSettings, t!("Hızlı ayarlar").into()),
        (A::TaskManager, t!("Görev Yöneticisi").into()),
        (A::LockScreen, t!("Ekranı kilitle").into()),
        (A::SleepDisplay, t!("Ekranı uyut").into()),
    ]
}

/// The slider of a number kept as `min + pos * step`.
macro_rules! slider {
    ($c:ident, $cx:ident, $id:expr, $icon:ident, $title:expr, $desc:expr, $label:expr, $min:expr, $step:expr, $max:expr, $($field:ident).+) => {{
        fn pos(st: &Settings) -> u8 {
            ((st.$($field).+ as f32 - $min as f32) / $step as f32).round().clamp(0.0, $max as f32) as u8
        }
        let at = pos($c.s);
        live_slider_row(
            $c.p,
            $id,
            L::$icon,
            $title,
            $desc,
            $label,
            at,
            $max,
            ($max / 7).max(1),
            Rc::new(|cx: &App| pos(cx.global::<Settings>())),
            Rc::new(|p: u8, cx: &mut App| settings::update_live(cx, |st| st.$($field).+ = ($min as f32 + f32::from(p) * $step as f32) as _)),
            $cx,
        )
    }};
}

fn reset_row(c: &Ctx, _: &mut App) -> AnyElement {
    let v = c.view.clone();
    let reset = button("sa-reset-defaults", c.p, if c.hub.reset_armed { t!("Sıfırlamak için yine tıklayın") } else { t!("Varsayılanlara dön") }, move |_, cx| {
        let Some(hub) = v.upgrade() else { return };
        let confirmed = hub.update(cx, |me, cx| {
            cx.notify();
            me.reset_armed = !me.reset_armed;
            !me.reset_armed
        });
        if confirmed {
            reset_looks(cx);
        }
    });
    let undo = before_reset_path().is_some_and(|path| path.exists()).then(|| button("sa-reset-undo", c.p, t!("Son sıfırlamayı geri al"), |_, cx| undo_reset(cx)));
    card(
        c.p,
        L::RotateCcw,
        t!("EasySpace ayarlarını sıfırla"),
        Some(t!("Tema, düzen, araçlar, köşeler ve hareket varsayılana döner. Hava durumu şehri, takvim bağlantısı ve sabitlenenler kalır.")),
        h_flex().gap_2().child(reset).children(undo).into_any_element(),
    )
}

/// The first run's choices in one place (11.1); it goes when "Done" is pressed.
fn setup(c: &Ctx, cx: &mut App) -> AnyElement {
    if c.s.setup_done {
        return div().into_any_element();
    }
    let all = rows();
    let ids = ["sa-mode", "sa-dock-theme", "sa-weather-city", "sa-run-at-startup", "sa-own-sw", "sa-win-key"];
    let chosen = ids.iter().filter_map(|id| all.iter().find(|r| r.id == *id));
    let cards = laid_out(chosen, c, cx);
    v_flex()
        .w_full()
        .gap_2p5()
        .p_3p5()
        .rounded(px(12.))
        .border_1()
        .border_color(c.p.accent)
        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(c.p.text).child(t!("EasySpace'i kurun")))
        .child(div().text_xs().text_color(c.p.text_secondary).child(t!("Düzen, tema, hava durumu şehri, başlangıç ve kısayollar. Hepsi sonradan değiştirilebilir.")))
        .children(cards)
        .child(h_flex().justify_end().child(button("sa-setup-done", c.p, t!("Bitti"), |_, cx| settings::update(cx, |st| st.setup_done = true))))
        .into_any_element()
}

/// Updates, and the settings as a file (11.4, 11.5).
fn update_row(c: &Ctx, _: &mut App) -> AnyElement {
    let v = c.view.clone();
    let (said, open) = match &c.hub.update {
        Update::NotAsked => (String::new(), false),
        Update::Asking => (t!("Denetleniyor…").to_string(), false),
        Update::Latest => (t!("En son sürüm kullanılıyor").to_string(), false),
        Update::New(tag) => (t!("Yeni sürüm var: {v}").replace("{v}", tag), true),
        Update::Failed => (t!("Denetlenemedi").to_string(), false),
    };
    h_flex()
        .gap_2()
        .items_center()
        .child(div().text_xs().text_color(c.p.text_secondary).child(said))
        .children(open.then(|| button("sa-update-open", c.p, t!("İndirme sayfası"), |_, cx| cx.open_url(RELEASES_PAGE))))
        .child(button("sa-update-check", c.p, t!("Denetle"), move |_, cx| {
            let _ = v.update(cx, |me, cx| me.check_for_updates(cx));
        }))
        .into_any_element()
}

fn files_row(c: &Ctx, _: &mut App) -> AnyElement {
    let (out, back) = (c.view.clone(), c.view.clone());
    h_flex()
        .gap_2()
        .items_center()
        .child(div().max_w(px(220.)).text_xs().truncate().text_color(c.p.text_secondary).child(c.hub.file_note.clone()))
        .child(button("sa-export", c.p, t!("Dışa aktar"), move |_, cx| {
            let _ = out.update(cx, |me, cx| me.export_settings(cx));
        }))
        .child(button("sa-import", c.p, t!("İçe aktar"), move |_, cx| {
            let _ = back.update(cx, |me, cx| me.import_settings(cx));
        }))
        .into_any_element()
}

/// What is true of the shell now (10.10).
fn state_of_the_shell(c: &Ctx, _: &mut App) -> AnyElement {
    let hub = c.hub;
    let running = match hub.dock_running {
        Some(true) => t!("Dock çalışıyor"),
        Some(false) => t!("Dock çalışmıyor"),
        None => t!("Denetleniyor…"),
    };
    let none = t!("Kayıtta yok");
    let wake = hub.last_wake.clone().unwrap_or_else(|| none.to_string());
    let crash = hub.last_panic.clone().unwrap_or_else(|| none.to_string());
    let mut left: Vec<&str> = Vec::new();
    if c.s.dock_weather_city.is_empty() && !c.s.dock_weather_location {
        left.push(t!("hava durumu şehri"));
    }
    if c.s.dock_calendar_url.is_empty() {
        left.push(t!("takvim bağlantısı"));
    }
    if !hub.run_at_startup {
        left.push(t!("Windows ile başlatma"));
    }
    let left = if left.is_empty() { t!("Eksik yok").to_string() } else { left.join(", ") };
    let line = |name: &'static str, value: String| {
        h_flex()
            .gap_3()
            .items_start()
            .child(div().w(px(130.)).flex_shrink_0().text_xs().text_color(c.p.text_secondary).child(name))
            .child(div().flex_1().min_w_0().text_xs().truncate().text_color(c.p.text).child(value))
    };
    shell(c.p)
        .p_3p5()
        .gap_1p5()
        .child(line(t!("Durum"), running.to_string()))
        .child(line(t!("Son uyanma"), wake))
        .child(line(t!("Son çökme"), crash))
        .child(line(t!("Kurulumda kalan"), left))
        .into_any_element()
}

fn preset_cards(c: &Ctx, _: &mut App) -> AnyElement {
    let (p, s) = (c.p, c.s);
    let mut cards: Vec<AnyElement> = Vec::new();
    for preset in HubPreset::ALL {
        let is_active = c.hub.active_preset == Some(preset) || matches_preset(s, preset);
        let (bg_hex, acc_hex) = preset.swatch();
        let v = c.view.clone();
        cards.push(
            v_flex()
                .id(("sa-preset", preset as usize))
                .size_full()
                .p_3p5()
                .gap_2p5()
                .rounded(px(12.))
                .bg(if is_active { p.selection } else { p.card_bg })
                .border_1()
                .border_color(if is_active { p.selection_border } else { p.border })
                .cursor_pointer()
                .tab_index(0)
                .focus_visible(|st| st.border_color(p.accent))
                .hover(|st| st.bg(p.tile_hover))
                .on_click(move |_, _, cx| {
                    let before = cx.global::<Settings>().clone();
                    if let Some(ent) = v.upgrade() {
                        ent.update(cx, |me, _| {
                            me.saved_snapshot.get_or_insert(before);
                            me.active_preset = Some(preset);
                        });
                    }
                    settings::update(cx, |st| apply_preset(st, preset));
                })
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().size(px(28.)).rounded(px(7.)).bg(rgb(bg_hex)).border_1().border_color(rgb(acc_hex)).flex().items_center().justify_center().child(Icon::new(preset.icon()).size(px(14.)).text_color(rgb(acc_hex))))
                                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(preset.title())),
                        )
                        .child(pill_tag(p, if is_active { t!("Etkin") } else { preset.badge() }, is_active)),
                )
                .child(div().text_xs().text_color(p.text_secondary).child(preset.desc()))
                .into_any_element(),
        );
    }
    v_flex().w_full().gap_2p5().children(bento_pairs(cards)).into_any_element()
}

fn widget_gallery(c: &Ctx, _: &mut App) -> AnyElement {
    let (p, wd) = (c.p, c.s.dock_widgets);
    let mut cards: Vec<AnyElement> = Vec::new();
    for (i, id) in MacWidgetId::ALL.into_iter().enumerate() {
        let (on_desk, in_drawer) = (wd.on_desktop(id), wd.in_drawer(id));
        let line = |name: &'static str, control: AnyElement| h_flex().w_full().justify_between().items_center().child(div().text_xs().text_color(p.text_secondary).child(name)).child(control);
        cards.push(
            v_flex()
                .size_full()
                .p_3()
                .gap_2()
                .justify_between()
                .rounded(px(12.))
                .bg(if on_desk || in_drawer { p.selection } else { p.card_bg })
                .border_1()
                .border_color(if on_desk { p.selection_border } else { p.border })
                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(id.title()))
                .child(div().text_xs().text_color(p.text_secondary).child(id.subtitle()))
                .child(line(t!("Masaüstünde"), switch(("sa-mw-d", i), p, on_desk, move |_, cx| settings::update(cx, |st| st.dock_widgets.set_desktop(id, !on_desk)))))
                .child(line(t!("Bildirim çekmecesinde"), switch(("sa-mw-n", i), p, in_drawer, move |_, cx| settings::update(cx, |st| st.dock_widgets.set_drawer(id, !in_drawer)))))
                .into_any_element(),
        );
    }
    v_flex().w_full().gap_2p5().children(bento_pairs(cards)).into_any_element()
}

fn city_control(c: &Ctx, i: usize) -> AnyElement {
    const IDS: [&str; 4] = ["sa-wc-0", "sa-wc-1", "sa-wc-2", "sa-wc-3"];
    const SET: [fn(&mut Settings, u8); 4] = [
        |st, v| st.dock_widgets.world_cities[0] = v,
        |st, v| st.dock_widgets.world_cities[1] = v,
        |st, v| st.dock_widgets.world_cities[2] = v,
        |st, v| st.dock_widgets.world_cities[3] = v,
    ];
    dropdown(IDS[i], c.p, c.s.dock_widgets.world_cities[i], world_city_options(), SET[i])
}

fn text_box(input: &Entity<InputState>, p: &Palette) -> AnyElement {
    div().w(px(260.)).h(px(32.)).px_2().flex().items_center().rounded(px(8.)).bg(p.content_bg).border_1().border_color(p.border).child(crate::text_menu::input(input).appearance(false)).into_any_element()
}

fn conservation_control(c: &Ctx, rapid: bool) -> AnyElement {
    let cons = c.hub.conservation;
    if !cons.supported {
        // (10.1: a switch that cannot do anything on this PC is not offered)
        return div().text_xs().text_color(c.p.text_secondary).child(t!("Bu bilgisayarda yok")).into_any_element();
    }
    let (id, on) = if rapid { ("sa-rapid-charge", cons.rapid_charge_on) } else { ("sa-conservation-mode", cons.conservation_on) };
    let v = c.view.clone();
    switch(id, c.p, on, move |_, cx| {
        let v = v.clone();
        cx.spawn(async move |cx| {
            let next = cx
                .background_executor()
                .spawn(async move {
                    let done = if rapid { rf_win::dock::sysmon::set_rapid_charge(!on) } else { rf_win::dock::sysmon::set_conservation(!on) };
                    done.unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                })
                .await;
            let _ = v.update(cx, |me, cx| {
                me.conservation = next;
                cx.notify();
            });
        })
        .detach();
    })
}

pub(super) fn rows() -> Vec<Row> {
    use Category as C;
    use Body::{Block, Control, Heading, Switch};
    let mut v = vec![
        // ------------------------------------------------------------- Home
        row(C::Home, "sa-setup", L::Sparkles, t!("EasySpace'i kurun"), t!("İlk kurulum: düzen, tema, şehir, başlangıç, kısayollar"), Block(setup)),
        row(C::Home, "sa-state", L::Activity, t!("Kabuğun durumu"), t!("Dock, son uyanma, son çökme ve kalan kurulum"), Block(state_of_the_shell)),
        row(C::Home, "sa-suite-files", L::Folder, "EasyFiles", "Open or reveal Downloads in EasyFiles (Explorer fallback when absent)", Control(|c, _| {
            h_flex()
                .gap_2()
                .child(button("sa-open-downloads", c.p, "Open Downloads", |_, _| {
                    if let Some(dir) = rf_win::easyfiles_launch::default_downloads_dir() {
                        let _ = rf_win::easyfiles_launch::open_folder(&dir);
                    }
                }))
                .child(button("sa-reveal-downloads", c.p, "Reveal", |_, _| {
                    if let Some(dir) = rf_win::easyfiles_launch::default_downloads_dir() {
                        let _ = rf_win::easyfiles_launch::reveal_file(&dir);
                    }
                }))
                .into_any_element()
        })),
        row(C::Home, "sa-preview", L::Monitor, t!("Canlı önizleme"), t!("Masaüstünün küçük bir görünümü"), Block(|c, _| interactive_mini_desktop_preview(c.p, c.s, c.view.clone()))),
        row(C::Home, "sa-presets-h", L::Sparkles, t!("Hazır düzenler"), "", Heading),
        row(C::Home, "sa-presets", L::Sparkles, t!("Hazır düzenler"), t!("Tek tıkla masaüstü düzeni (preset, minimal, pil)"), Block(preset_cards)),
        // ------------------------------------------------------------- Appearance
        row(C::Appearance, "sa-surface", L::Layers, t!("Malzeme"), t!("Cam, akrilik, düz veya altın yüzey"), Block(|c, _| surface_preset_row("sa-app-surface", c.p, c.s))),
        row(C::Appearance, "sa-dock-theme", L::Palette, t!("Kabuk teması"), t!("Dock ve açılır pencereler için renk teması"), Block(|c, _| theme_swatch_grid("sa-dock-sw", c.p, c.s.dock_theme, theme_options().into_iter().map(|(t, _)| (t, Some(t))).collect(), apply_shell_theme))),
        row(C::Appearance, "sa-hub-theme", L::Palette, t!("Hub teması"), t!("Yalnız bu pencere"), Control(|c, _| dropdown("sa-hub-theme", c.p, c.s.theme, theme_options(), |st, v| {
            st.theme = v;
            st.backdrop = match v {
                ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
            };
        }))),
        row(C::Appearance, "sa-language", L::Globe, t!("Dil"), t!("Arayüzün dili"), Control(|c, _| {
            let mut options = vec![(crate::i18n::Lang::System, t!("Sistem").to_string())];
            options.extend(crate::i18n::Lang::all().into_iter().map(|l| (l, l.native_name().to_string())));
            dropdown("sa-language", c.p, c.s.language, options, |st, v| st.language = v)
        })),
        row(C::Appearance, "sa-opacity", L::Eye, t!("Cam saydamlığı"), t!("Saydam ve akrilik yüzeylerin yoğunluğu"), Block(|c, cx| {
            let pct = (c.s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round();
            let at = ((pct - 15.0) / 5.0).round() as u8;
            live_slider_row(c.p, 15, L::Eye, t!("Cam saydamlığı"), t!("Saydam ve akrilik yüzeylerin yoğunluğu"), format!("{pct}%"), at, 14, 2,
                Rc::new(|cx: &App| ((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8),
                Rc::new(|pos, cx: &mut App| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)), cx)
        })),
        row(C::Appearance, "sa-radius", L::Square, t!("Köşe yuvarlaklığı"), "", Control(|c, _| dropdown("sa-radius", c.p, c.s.dock_corner_radius, [0, 8, 12, 16, 20, 24, 28, 32].into_iter().map(|r| (r, format!("{r} px"))).collect(), |st, v| st.dock_corner_radius = v))),
        row(C::Appearance, "sa-magnify", L::SlidersHorizontal, t!("Simge büyütme"), t!("Üzerine gelince simgeler ne kadar büyür"), Control(|c, _| dropdown("sa-magnify", c.p, c.s.dock_magnify, vec![(DockMagnify::Off, t!("Kapalı").into()), (DockMagnify::Subtle, t!("Hafif").into()), (DockMagnify::Full, t!("Tam").into())], |st, v| st.dock_magnify = v))),
        row(C::Appearance, "sa-adaptive-tone", L::Sun, t!("Uyarlanan karşıtlık"), t!("Yazı rengi arkadaki görüntüye uyar"), Switch(|s| s.dock_adaptive_tone, |st, v| st.dock_adaptive_tone = v)),
        row(C::Appearance, "sa-opaque", L::Layers, t!("Düz yüzey"), t!("Canlı bulanıklık olmadan düz dolgu"), Switch(|s| s.dock_opaque, |st, v| st.dock_opaque = v)),
        row(C::Appearance, "sa-video-wallpaper", L::Monitor, "Video wallpaper", "Loop a local MP4 as a silent desktop background", Control(|c, _| {
            let current = std::path::Path::new(&c.s.desktop_video_path)
                .file_name().and_then(|name| name.to_str()).unwrap_or("Choose MP4");
            button("sa-video-choose", c.p, current.to_string(), |_, cx| crate::shell::cover::choose_video(cx))
        })),
        row(C::Appearance, "sa-video-pause", L::Pause, "Pause video wallpaper", "", Switch(|s| s.desktop_video_paused, |st, value| st.desktop_video_paused = value)),
        row(C::Appearance, "sa-video-reset", L::RotateCcw, "Restore static wallpaper", "", Control(|c, _| {
            button("sa-video-clear", c.p, "Restore", |_, cx| settings::update(cx, |st| st.desktop_video_path.clear()))
        })),
        row(C::Appearance, "sa-glass-folders-h", L::Folder, "Glass Desktop Folders", "Replace Windows' yellow folder icons with Liquid Glass (reversible, no admin)", Heading),
        row(C::Appearance, "sa-glass-folder-style", L::Sparkles, "Folder glass style", "Applies to all folders on your Windows Desktop", Control(|c, _| dropdown(
            "sa-glass-folder-style",
            c.p,
            c.s.glass_folder_style,
            rf_win::glass_folders::GlassFolderStyle::ALL
                .into_iter()
                .map(|st| (st, st.label().into()))
                .collect(),
            |s, v| {
                s.glass_folder_style = v;
                if rf_win::glass_folders::is_active() {
                    let c = rf_win::accent::color();
                    let accent = (((c >> 16) & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, (c & 0xFF) as u8);
                    std::thread::spawn(move || {
                        let _ = rf_win::glass_folders::apply_desktop_folders(v, accent);
                    });
                }
            },
        ))),
        row(C::Appearance, "sa-glass-folder-apply", L::Check, "Apply glass icons to Desktop", "Generates crisp 16–256 px icons and backs up originals", Control(|c, _| {
            let style = c.s.glass_folder_style;
            button("sa-glass-apply-btn", c.p, "Apply to Desktop", move |_, cx| {
                let c = rf_win::accent::color();
                let accent = (((c >> 16) & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, (c & 0xFF) as u8);
                cx.spawn(async move |cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { rf_win::glass_folders::apply_desktop_folders(style, accent) })
                        .await;
                    let _ = cx.update(|cx| match res {
                        Ok(n) => crate::dock::easy_island::push_alert_colored(
                            L::Folder,
                            format!("Glass folders applied ({n})"),
                            style.label().into(),
                            None,
                            0x30D158,
                            true,
                            false,
                            cx,
                        ),
                        Err(e) => crate::dock::osd::failed("Glass folders failed", e),
                    });
                })
                .detach();
            })
        })),
        row(C::Appearance, "sa-glass-folder-restore", L::RotateCcw, "Restore Windows yellow folders", "Reverts Desktop folders back to their original icons", Control(|c, _| {
            button("sa-glass-restore-btn", c.p, "Restore Yellow", |_, cx| {
                cx.spawn(async move |cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { rf_win::glass_folders::restore_desktop_folders() })
                        .await;
                    let _ = cx.update(|cx| match res {
                        Ok(n) => crate::dock::easy_island::push_alert_colored(
                            L::RotateCcw,
                            format!("Restored {n} folders"),
                            "Windows default icons".into(),
                            None,
                            0x0A84FF,
                            true,
                            false,
                            cx,
                        ),
                        Err(e) => crate::dock::osd::failed("Restore failed", e),
                    });
                })
                .detach();
            })
        })),
        row(C::Appearance, "sa-motion-h", L::Zap, t!("Hareket"), "", Heading),
        row(C::Appearance, "sa-anim", L::Zap, t!("Animasyonlar"), t!("Tüm hareketler (yay, geçiş)"), Control(|c, _| dropdown("sa-anim", c.p, c.s.animations, vec![(AnimPref::System, t!("Sistem").into()), (AnimPref::On, t!("Açık").into()), (AnimPref::Off, t!("Kapalı").into())], |st, v| st.animations = v))),
        row(C::Appearance, "sa-expand", L::Zap, t!("Açılma süresi"), t!("Panellerin açılma hareketi (yay)"), Block(|c, cx| slider!(c, cx, 18, Zap, t!("Açılma süresi"), t!("Panellerin açılma hareketi (yay)"), format!("{} ms", c.s.dock_motion.expand_ms), 160, 20, 22, dock_motion.expand_ms))),
        row(C::Appearance, "sa-collapse", L::Zap, t!("Kapanma süresi"), t!("Panellerin kapanma hareketi (yay)"), Block(|c, cx| slider!(c, cx, 19, Zap, t!("Kapanma süresi"), t!("Panellerin kapanma hareketi (yay)"), format!("{} ms", c.s.dock_motion.collapse_ms), 140, 20, 18, dock_motion.collapse_ms))),
        row(C::Appearance, "sa-bounce", L::Activity, t!("Yay zıplaması"), t!("0 düz hareket, 25 en çok zıplama"), Block(|c, cx| slider!(c, cx, 20, Activity, t!("Yay zıplaması"), t!("0 düz hareket, 25 en çok zıplama"), format!("{}%", c.s.dock_motion.spring_bounce_pct), 0, 5, 5, dock_motion.spring_bounce_pct))),
        row(C::Appearance, "sa-hover-ms", L::SlidersHorizontal, t!("Üzerine gelme hızı"), t!("Simge büyümesinin süresi"), Block(|c, cx| slider!(c, cx, 21, SlidersHorizontal, t!("Üzerine gelme hızı"), t!("Simge büyümesinin süresi"), format!("{} ms", c.s.dock_motion.hover_ms), 80, 20, 14, dock_motion.hover_ms))),
        // ------------------------------------------------------------- Bar
        row(C::BarAndDock, "sa-mode", L::PanelTop, t!("Çalışma düzeni"), t!("EasyBar ve kenar paneli veya klasik dock"), Block(|c, _| layout_mode_cards(c.p, c.s))),
        row(C::BarAndDock, "sa-macos-menubar", L::Monitor, t!("EasyBar (tam genişlik)"), t!("Yüzen hap yerine ekranın üstünde çubuk"), Switch(|s| s.dock_top_pill.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v)),
        row(C::BarAndDock, "sa-bar-strip", L::LayoutGrid, t!("Çubuktaki parçalar"), t!("Açıp kapatmak için tıklayın"), Block(|c, _| interactive_bar_slot_strip(c.p, &c.s.dock_top_pill))),
        row(C::BarAndDock, "sa-bar-size", L::PanelTop, t!("Çubuk boyutu"), t!("%50 ile %150 arası"), Control(|c, cx| crate::dock::size_slider::bar_control(c.p, c.s, cx))),
        row(C::BarAndDock, "sa-bar-theme", L::Palette, t!("Çubuk teması"), t!("Çubuğa ayrı tema, veya kabuğu izle"), Block(|c, _| {
            let mut options: Vec<(Option<ThemePref>, Option<ThemePref>)> = vec![(None, None)];
            options.extend(theme_options().into_iter().map(|(t, _)| (Some(t), Some(t))));
            theme_swatch_grid("sa-bar-sw", c.p, c.s.dock_top_pill.menu_bar_theme, options, |st, v| {
                st.dock_top_pill.menu_bar_theme = v;
                st.dock_top_pill.bar_opaque = v.map(|t| matches!(t, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark));
            })
        })),
        row(C::BarAndDock, "sa-bar-opacity", L::Eye, t!("Çubuk saydamlığı"), t!("Yalnız çubuğun saydamlığı"), Block(|c, cx| {
            let op = c.s.dock_top_pill.bar_opacity.unwrap_or(c.s.translucent_opacity).clamp(0.15, 0.85);
            let at = ((op * 100.0 - 15.0) / 5.0).round() as u8;
            live_slider_row(c.p, 24, L::Eye, t!("Çubuk saydamlığı"), t!("Yalnız çubuğun saydamlığı"), format!("{}%", (op * 100.0).round()), at, 14, 2,
                Rc::new(|cx: &App| {
                    let st = cx.global::<Settings>();
                    ((st.dock_top_pill.bar_opacity.unwrap_or(st.translucent_opacity).clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8
                }),
                Rc::new(|pos, cx: &mut App| settings::update_live(cx, |st| st.dock_top_pill.bar_opacity = Some((f32::from(pos) * 5.0 + 15.0) / 100.0))), cx)
        })),
        row(C::BarAndDock, "sa-top-pill-style", L::LayoutGrid, t!("Hapın boştaki hali"), "", Control(|c, _| dropdown("sa-top-pill-style", c.p, c.s.dock_top_pill.idle_style, vec![(TopPillIdleStyle::Adaptive, t!("Uyarlanır").into()), (TopPillIdleStyle::ClockPill, t!("Saat hapı").into()), (TopPillIdleStyle::EdgeStrip, t!("Kenar şeridi").into())], |st, v| st.dock_top_pill.idle_style = v))),
        row(C::BarAndDock, "sa-pill-width", L::SlidersHorizontal, t!("Hap genişliği"), t!("Üstteki hapın boştaki genişliği"), Block(|c, cx| slider!(c, cx, 16, SlidersHorizontal, t!("Hap genişliği"), t!("Üstteki hapın boştaki genişliği"), format!("{} px", c.s.dock_top_pill.idle_width.round()), 100, 10, 20, dock_top_pill.idle_width))),
        row(C::BarAndDock, "sa-pill-height", L::SlidersHorizontal, t!("Hap yüksekliği"), t!("Üstteki hapın boştaki yüksekliği"), Block(|c, cx| slider!(c, cx, 17, SlidersHorizontal, t!("Hap yüksekliği"), t!("Üstteki hapın boştaki yüksekliği"), format!("{} px", c.s.dock_top_pill.idle_height.round()), 24, 2, 12, dock_top_pill.idle_height))),
        row(C::BarAndDock, "sa-clk-sec", L::Clock, t!("Saniyeyi göster"), "", Switch(|s| s.dock_clock_seconds, |st, v| st.dock_clock_seconds = v)),
        row(C::BarAndDock, "sa-idle-sysmon", L::Gauge, t!("Boştaki hapta EasyStats"), "", Switch(|s| s.dock_top_pill.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v)),
        row(C::BarAndDock, "sa-next-event", L::Calendar, t!("Çubukta sıradaki toplantı"), t!("Bir saat içinde başlayan etkinlik tarihin yerinde görünür"), Switch(|s| s.dock_bar_next_event, |st, v| st.dock_bar_next_event = v)),
        row(C::BarAndDock, "sa-show-desk", L::Monitor, t!("Masaüstünü göster şeridi"), t!("Çubuğun ucunda tıklama alanı"), Switch(|s| s.dock_show_desktop, |st, v| st.dock_show_desktop = v)),
        row(C::BarAndDock, "sa-island-h", L::Sparkles, "EasyIsland (Dynamic Island)", "", Heading),
        row(C::BarAndDock, "sa-island-preview", L::Eye, "EasyIsland preview", "Idle, compact media, split, and timer form factors", Block(|c, _| {
            let pure = c.s.dock_top_pill.island_style == rf_win::island_model::IslandStyle::ClassicBlack;
            let (bg, border, fg): (Hsla, Hsla, Hsla) = if pure {
                (rgb(0x000000).into(), rgba(0xFFFFFF28).into(), rgb(0xFFFFFF).into())
            } else {
                (c.p.card_bg, c.p.border, c.p.text)
            };
            let coral: Hsla = rgb(0xFF453A).into();
            let amber: Hsla = rgb(0xFF9F0A).into();
            h_flex()
                .w_full()
                .p_3()
                .gap_3()
                .items_center()
                .justify_center()
                .flex_wrap()
                .rounded(px(12.))
                .bg(c.p.content_bg)
                .border_1()
                .border_color(c.p.border)
                // Idle
                .child(
                    h_flex()
                        .w(px(64.))
                        .h(px(22.))
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(Hsla { a: 0.35, ..fg }))
                        .child(div().w(px(20.)).h(px(3.)).rounded_full().bg(Hsla { a: 0.22, ..fg })),
                )
                // Compact Media
                .child(
                    h_flex()
                        .w(px(164.))
                        .h(px(26.))
                        .px(px(7.))
                        .gap(px(6.))
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .items_center()
                        .justify_between()
                        .child(div().w(px(14.)).h(px(14.)).rounded(px(4.)).bg(Hsla { a: 0.30, ..coral }).flex().items_center().justify_center().child(Icon::new(L::Music).size(px(9.)).text_color(coral)))
                        .child(div().flex_1().truncate().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(fg).child("Now Playing"))
                        .child(
                            h_flex().gap(px(1.5)).items_center()
                                .child(div().w(px(2.)).h(px(6.)).rounded_full().bg(coral))
                                .child(div().w(px(2.)).h(px(11.)).rounded_full().bg(coral))
                                .child(div().w(px(2.)).h(px(7.)).rounded_full().bg(coral))
                                .child(div().w(px(2.)).h(px(9.)).rounded_full().bg(coral)),
                        ),
                )
                // Split (Media + detached Timer bubble)
                .child(
                    h_flex()
                        .gap(px(6.))
                        .items_center()
                        .child(
                            h_flex()
                                .w(px(88.))
                                .h(px(26.))
                                .px(px(7.))
                                .gap(px(5.))
                                .rounded_full()
                                .bg(bg)
                                .border_1()
                                .border_color(border)
                                .items_center()
                                .child(div().w(px(12.)).h(px(12.)).rounded(px(3.)).bg(Hsla { a: 0.30, ..coral }))
                                .child(div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(fg).child("Split")),
                        )
                        .child(
                            div()
                                .w(px(26.))
                                .h(px(26.))
                                .rounded_full()
                                .bg(bg)
                                .border_1()
                                .border_color(Hsla { a: 0.40, ..amber })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(L::Clock).size(px(11.)).text_color(amber)),
                        ),
                )
                // Compact Timer
                .child(
                    h_flex()
                        .w(px(86.))
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(6.))
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(if pure { Hsla { a: 0.36, ..amber } } else { border })
                        .items_center()
                        .justify_between()
                        .child(div().w(px(12.)).h(px(12.)).rounded_full().border_2().border_color(amber))
                        .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(amber).child("4:49")),
                )
                .into_any_element()
        })),
        row(C::BarAndDock, "sa-island-style", L::Palette, "Island style", "Adaptive matches your EasySpace theme; Classic Black is pure iOS black", Control(|c, _| dropdown(
            "sa-island-style",
            c.p,
            c.s.dock_top_pill.island_style,
            vec![
                (rf_win::island_model::IslandStyle::Adaptive, "Adaptive theme".into()),
                (rf_win::island_model::IslandStyle::ClassicBlack, "Classic Black (iOS)".into()),
            ],
            |st, v| st.dock_top_pill.island_style = v,
        ))),
        row(C::BarAndDock, "sa-island-idle-pin", L::Pin, "Relaxed pill shows", "Choose what stays pinned when EasyIsland is idle (media, timers & alerts always override)", Control(|c, _| dropdown(
            "sa-island-idle-pin",
            c.p,
            c.s.dock_top_pill.island_idle_pin,
            rf_win::island_model::IslandIdlePin::ALL
                .into_iter()
                .map(|p| (p, p.label().into()))
                .collect(),
            |st, v| st.dock_top_pill.island_idle_pin = v,
        ))),
        row(C::BarAndDock, "sa-island-osd", L::Volume2, "Volume and brightness in EasyIsland", "Use Island sliders in place of the Windows flyouts", Switch(|s| s.dock_top_pill.island_system_osds, |st, v| st.dock_top_pill.island_system_osds = v)),
        row(C::BarAndDock, "sa-island-status-alerts", L::BatteryCharging, "Keyboard and charger alerts", "Show Caps Lock, Num Lock, Scroll Lock, and charging changes", Switch(|s| s.dock_top_pill.island_status_alerts, |st, v| st.dock_top_pill.island_status_alerts = v)),
        row(C::BarAndDock, "sa-island-usage", L::Sparkles, "AI token usage tracker", "Track multi-app and multi-account token usage locally", Switch(|s| s.dock_top_pill.island_token_usage, |st, v| st.dock_top_pill.island_token_usage = v)),
        row(C::BarAndDock, "sa-island-github", L::GitCommitHorizontal, "GitHub username", "Used for EasyIsland's green activity grid (press Enter)", Control(|c, _| text_box(&c.hub.github_input, c.p))),
        row(C::BarAndDock, "sa-island-timers", L::Clock, "Timers & stopwatch", "Unified Pomodoro focus timer, quick countdowns, and stopwatch", Switch(|s| s.dock_top_pill.island_timers, |st, v| st.dock_top_pill.island_timers = v)),
        row(C::BarAndDock, "sa-island-up-next", L::Calendar, "Calendar Up Next", "Show the next timed EasyCalendar event in EasyIsland", Switch(|s| s.dock_top_pill.island_up_next, |st, v| st.dock_top_pill.island_up_next = v)),
        row(C::BarAndDock, "sa-island-event-title", L::Calendar, "Event title in the pill", "Show the event title alongside its start time when EasyIsland is idle", Switch(|s| s.dock_top_pill.island_up_next_title_in_pill, |st, v| st.dock_top_pill.island_up_next_title_in_pill = v)),
        row(C::BarAndDock, "sa-island-bluetooth", L::Bluetooth, "Bluetooth audio alerts", "Show headset connections, disconnections, and battery levels when available", Switch(|s| s.dock_top_pill.island_bluetooth, |st, v| st.dock_top_pill.island_bluetooth = v)),
        row(C::BarAndDock, "sa-island-shortcut", L::Keyboard, "Open EasyIsland shortcut", "Open EasyIsland on the monitor under the pointer", Control(|c, _| {
            use crate::dock::island_shortcut::Shortcut;
            dropdown("sa-island-shortcut", c.p, c.s.dock_top_pill.island_shortcut,
                vec![(Shortcut::Off, "Off".into()), (Shortcut::CtrlAltI, "Ctrl+Alt+I".into()), (Shortcut::CtrlShiftF12, "Ctrl+Shift+F12".into())],
                |s, shortcut| s.dock_top_pill.island_shortcut = shortcut)
        })),
        // ------------------------------------------------------------- Dock and edge panel
        row(C::Dock, "sa-dock-size", L::Maximize2, t!("Dock boyutu"), t!("Simgeler ve aralıklar, %50 ile %150 arası"), Control(|c, cx| crate::dock::size_slider::control(c.p, c.s, cx))),
        row(C::Dock, "sa-classic-pos", L::PanelBottom, t!("Klasik dock kenarı"), "", Control(|c, _| dropdown("sa-classic-pos", c.p, c.s.dock_position, vec![(DockPosition::Bottom, t!("Alt").into()), (DockPosition::Right, t!("Sağ").into())], |st, v| st.dock_position = v))),
        row(C::Dock, "sa-edge-side", L::PanelRight, t!("Kenar panelinin yanı"), "", Control(|c, _| dropdown("sa-edge-side", c.p, c.s.dock_edge_panel.side, vec![(EdgePanelSide::Left, t!("Sol").into()), (EdgePanelSide::Right, t!("Sağ").into())], |st, v| st.dock_edge_panel.side = v))),
        row(C::Dock, "sa-apps-where", L::Monitor, t!("Açık uygulamalar"), t!("Hangi dock hangi pencereleri gösterir"), Control(|c, _| dropdown("sa-apps-where", c.p, c.s.dock_apps_where, vec![(DockAppsWhere::All, t!("Tüm docklar").into()), (DockAppsWhere::Window, t!("Pencerenin ekranı").into()), (DockAppsWhere::Main, t!("Ana ekran hepsini").into())], |st, v| st.dock_apps_where = v))),
        row(C::Dock, "sa-labels", L::Tag, t!("Uygulama adları"), "", Switch(|s| s.dock_labels, |st, v| st.dock_labels = v)),
        row(C::Dock, "sa-previews", L::Eye, t!("Pencere önizlemeleri"), "", Switch(|s| s.dock_hover_previews, |st, v| st.dock_hover_previews = v)),
        row(C::Dock, "sa-app-menu", L::Menu, t!("Sağ tık menüsü"), "", Switch(|s| s.dock_app_menu, |st, v| st.dock_app_menu = v)),
        row(C::Dock, "sa-win-snap", L::Maximize2, t!("Yaslama komutları"), t!("Uygulama menüsünde sola, sağa, kapla"), Switch(|s| s.dock_win_snap_actions, |st, v| st.dock_win_snap_actions = v)),
        row(C::Dock, "sa-hide-bin", L::Trash, t!("Geri Dönüşüm Kutusu'nu gizle"), "", Switch(|s| s.dock_hide_recycle_bin, |st, v| st.dock_hide_recycle_bin = v)),
        row(C::Dock, "sa-hide-dl", L::Download, t!("İndirilenler'i gizle"), "", Switch(|s| s.dock_hide_downloads, |st, v| st.dock_hide_downloads = v)),
        row(C::Dock, "sa-run-div", L::Minus, t!("Açık uygulama ayracı"), "", Switch(|s| s.dock_running_divider, |st, v| st.dock_running_divider = v)),
        row(C::Dock, "sa-lock-icons", L::Lock, t!("Sırayı kilitle"), "", Switch(|s| s.dock_lock_icons, |st, v| st.dock_lock_icons = v)),
        row(C::Dock, "sa-min-flight", L::Sparkles, t!("Küçültme uçuşu"), t!("Küçülen pencere görev çubuğuna doğru uçar"), Switch(|s| s.dock_minimize_flight, |st, v| st.dock_minimize_flight = v)),
        row(C::Dock, "sa-thin-max", L::Minimize2, t!("Kaplı pencerede daralt"), "", Switch(|s| s.dock_thin_when_maximized, |st, v| st.dock_thin_when_maximized = v)),
        row(C::Dock, "sa-autohide", L::ArrowDownToLine, t!("Otomatik gizle (klasik)"), "", Switch(|s| s.dock_autohide, |st, v| st.dock_autohide = v)),
        row(C::Dock, "sa-ah-slide", L::ArrowDown, t!("Kayarak gizlen"), "", Switch(|s| s.dock_autohide_slide, |st, v| st.dock_autohide_slide = v)),
        row(C::Dock, "sa-ah-win", L::Layers, t!("Yalnız pencere değince gizle"), "", Switch(|s| s.dock_autohide_windows, |st, v| st.dock_autohide_windows = v)),
        row(C::Dock, "sa-reserve", L::Maximize, t!("Ekranda yer ayır (klasik)"), "", Switch(|s| s.dock_reserve, |st, v| st.dock_reserve = v)),
        row(C::Dock, "sa-all-mons", L::Monitor, t!("Tüm ekranlarda göster"), "", Switch(|s| s.dock_all_monitors, |st, v| st.dock_all_monitors = v)),
        row(C::Dock, "sa-edge-visible", L::EyeOff, t!("Kenar tutamacını göster"), t!("Kapalıyken panel en dış pikselden açılır"), Switch(|s| s.dock_edge_panel.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v)),
        row(C::Dock, "sa-handle-w", L::SlidersHorizontal, t!("Tutamaç genişliği"), t!("1 ile 24 px"), Block(|c, cx| slider!(c, cx, 10, SlidersHorizontal, t!("Tutamaç genişliği"), t!("1 ile 24 px"), format!("{} px", c.s.dock_edge_panel.handle_width.round()), 1, 1, 23, dock_edge_panel.handle_width))),
        row(C::Dock, "sa-handle-h", L::SlidersHorizontal, t!("Tutamaç yüksekliği"), t!("60 ile 900 px"), Block(|c, cx| slider!(c, cx, 11, SlidersHorizontal, t!("Tutamaç yüksekliği"), t!("60 ile 900 px"), format!("{} px", c.s.dock_edge_panel.handle_height.round()), 60, 20, 42, dock_edge_panel.handle_height))),
        row(C::Dock, "sa-handle-y", L::SlidersHorizontal, t!("Tutamacın yeri"), t!("Yukarıdan %10 ile %90"), Block(|c, cx| slider!(c, cx, 12, SlidersHorizontal, t!("Tutamacın yeri"), t!("Yukarıdan %10 ile %90"), format!("{}%", c.s.dock_edge_panel.handle_offset_y.round()), 10, 5, 16, dock_edge_panel.handle_offset_y))),
        row(C::Dock, "sa-hidden-zone", L::SlidersHorizontal, t!("Gizli kenar bölgesi"), t!("Tutamaç kapalıyken duyarlılık"), Block(|c, cx| {
            let px_ = c.s.dock_edge_panel.extreme_edge_px.clamp(0.1, 2.0);
            let at = ((px_ - 0.1) / 0.1).round() as u8;
            live_slider_row(c.p, 25, L::SlidersHorizontal, t!("Gizli kenar bölgesi"), t!("Tutamaç kapalıyken duyarlılık"), format!("{px_:.1} px"), at, 19, 3,
                Rc::new(|cx: &App| ((cx.global::<Settings>().dock_edge_panel.extreme_edge_px.clamp(0.1, 2.0) - 0.1) / 0.1).round() as u8),
                Rc::new(|pos, cx: &mut App| settings::update_live(cx, |st| st.dock_edge_panel.extreme_edge_px = ((f32::from(pos) * 0.1 + 0.1) * 10.0).round() / 10.0)), cx)
        })),
        row(C::Dock, "sa-open-delay", L::Clock, t!("Açılma gecikmesi"), t!("Kenar paneli açılmadan önce"), Block(|c, cx| slider!(c, cx, 13, Clock, t!("Açılma gecikmesi"), t!("Kenar paneli açılmadan önce"), format!("{} ms", c.s.dock_edge_panel.hover_open_ms), 0, 20, 15, dock_edge_panel.hover_open_ms))),
        row(C::Dock, "sa-close-delay", L::Clock, t!("Kapanma gecikmesi"), t!("Kenar paneli kapanmadan önce"), Block(|c, cx| slider!(c, cx, 14, Clock, t!("Kapanma gecikmesi"), t!("Kenar paneli kapanmadan önce"), format!("{} ms", c.s.dock_edge_panel.hover_close_ms), 100, 50, 14, dock_edge_panel.hover_close_ms))),
        // ------------------------------------------------------------- Start and search
        row(C::Start, "sa-start-style", L::LayoutGrid, t!("Başlat görünümü"), "", Control(|c, _| dropdown("sa-start-style", c.p, c.s.dock_start_style, vec![(crate::settings::StartStyle::MacOS, "macOS (Launchpad)".into()), (crate::settings::StartStyle::Windows, "Windows 11".into())], |st, v| st.dock_start_style = v))),
        row(C::Start, "sa-start-rec", L::Sparkles, t!("Önerilen dosyalar"), t!("Başlat ve aramada son belgeler"), Switch(|s| s.dock_start_recommended, |st, v| st.dock_start_recommended = v)),
        row(C::Start, "sa-start-preview", L::PanelRight, "Search preview panel", "Show the optional file preview side view with Open and Open location shortcuts", Switch(|s| s.dock_start_preview_pane, |st, v| st.dock_start_preview_pane = v)),
        row(C::Start, "sa-win-key", L::Command, t!("Windows tuşu EasyStart'ı açar"), "", Switch(|s| s.shell_win_key, |st, v| st.shell_win_key = v)),
        // ------------------------------------------------------------- Widgets
        row(C::Widgets, "sa-gallery", L::LayoutGrid, t!("Araç galerisi"), t!("Masaüstü araçları: saat, takvim, pil, hava durumu, müzik, sistem"), Block(widget_gallery)),
        row(C::Widgets, "sa-widget-theme", L::Sparkles, "Widget surface theme", "Glass, Liquid Glass, Clear, Tinted, Translucent, or solid themes", Control(|c, _| dropdown(
            "sa-widget-theme",
            c.p,
            c.s.dock_widgets.surface_style,
            crate::settings::WidgetThemeStyle::ALL
                .iter()
                .map(|&s| (s, s.label().into()))
                .collect(),
            |st, v| st.dock_widgets.surface_style = v,
        ))),
        row(C::Widgets, "sa-weather-city", L::MapPin, t!("Hava durumu şehri"), t!("Yazıp Enter'a basın"), Control(|c, _| text_box(&c.hub.city_input, c.p))),
        row(C::Widgets, "sa-wd-loc", L::MapPin, t!("Windows konumunu kullan"), t!("Hava durumu için şehri kendisi bulur"), Switch(|s| s.dock_weather_location, |st, v| st.dock_weather_location = v)),
        row(C::Widgets, "sa-calendar-url", L::Calendar, t!("Takvim bağlantısı"), t!("Takviminizin gizli iCal (.ics) adresi"), Control(|c, _| text_box(&c.hub.calendar_input, c.p))),
        row(C::Widgets, "sa-cal-timer", L::Timer, t!("Takvimde odak sayacı"), "", Switch(|s| s.dock_cal_timer, |st, v| st.dock_cal_timer = v)),
        row(C::Widgets, "sa-wc-h", L::Globe, t!("Dünya saati şehirleri"), "", Heading),
        row(C::Widgets, "sa-wc-0", L::Globe, t!("1. şehir"), "", Control(|c, _| city_control(c, 0))),
        row(C::Widgets, "sa-wc-1", L::Globe, t!("2. şehir"), "", Control(|c, _| city_control(c, 1))),
        row(C::Widgets, "sa-wc-2", L::Globe, t!("3. şehir"), "", Control(|c, _| city_control(c, 2))),
        row(C::Widgets, "sa-wc-3", L::Globe, t!("4. şehir"), "", Control(|c, _| city_control(c, 3))),
        row(C::Widgets, "sa-mw-reset-pos", L::RotateCcw, t!("Araç yerlerini sıfırla"), "", Control(|c, _| button("sa-mw-reset-pos", c.p, t!("Sıfırla"), |_, cx| settings::update(cx, |st| st.dock_widgets.reset_positions())))),
        // ------------------------------------------------------------- Shortcuts and corners
        row(C::Corners, "sa-own-sw", L::LayoutGrid, t!("Alt+Tab için EasySwitcher"), t!("Canlı küçük resimli pencere değiştirici"), Switch(|s| s.shell_own_switcher, |st, v| st.shell_own_switcher = v)),
        row(C::Corners, "sa-hot-corners", L::Maximize2, t!("Etkin köşeler"), t!("İmleci köşeye götürünce iş yapar"), Switch(|s| s.dock_hot_corners.enabled, |st, v| st.dock_hot_corners.enabled = v)),
        row(C::Corners, "sa-hc-mod", L::Shield, t!("Köşe için tuş"), t!("Yanlışlıkla açılmasın diye"), Control(|c, _| {
            use crate::settings::HotCornerModifier as M;
            dropdown("sa-hc-mod", c.p, c.s.dock_hot_corners.modifier, vec![(M::None, t!("Yok").into()), (M::Shift, "Shift".into()), (M::Ctrl, "Ctrl".into()), (M::Alt, "Alt".into())], |st, v| st.dock_hot_corners.modifier = v)
        })),
        row(C::Corners, "sa-hc-delay", L::Timer, t!("Köşe gecikmesi"), t!("Tam ekran programlara dokunulmaz"), Control(|c, _| dropdown("sa-hc-delay", c.p, c.s.dock_hot_corners.dwell_ms, vec![(100u32, "0.1 s".into()), (250, "0.25 s".into()), (500, "0.5 s".into()), (1000, "1 s".into())], |st, v| st.dock_hot_corners.dwell_ms = v))),
        row(C::Corners, "sa-hc-tl", L::ArrowUpLeft, t!("Sol üst köşe"), "", Control(|c, _| dropdown("sa-hc-tl", c.p, c.s.dock_hot_corners.top_left, corner_options(), |st, v| st.dock_hot_corners.top_left = v))),
        row(C::Corners, "sa-hc-tr", L::ArrowUpRight, t!("Sağ üst köşe"), "", Control(|c, _| dropdown("sa-hc-tr", c.p, c.s.dock_hot_corners.top_right, corner_options(), |st, v| st.dock_hot_corners.top_right = v))),
        row(C::Corners, "sa-hc-bl", L::ArrowDownLeft, t!("Sol alt köşe"), "", Control(|c, _| dropdown("sa-hc-bl", c.p, c.s.dock_hot_corners.bottom_left, corner_options(), |st, v| st.dock_hot_corners.bottom_left = v))),
        row(C::Corners, "sa-hc-br", L::ArrowDownRight, t!("Sağ alt köşe"), "", Control(|c, _| dropdown("sa-hc-br", c.p, c.s.dock_hot_corners.bottom_right, corner_options(), |st, v| st.dock_hot_corners.bottom_right = v))),
        // ------------------------------------------------------------- Notifications and sound
        row(C::Notifications, "sa-island-notif", L::Bell, "EasyIsland app banners", "Turn off Windows banners for the app and keep Notification Center enabled, then select Use Island banners in EasyNotifications", Switch(|s| s.dock_top_pill.island_notifications, |st, v| st.dock_top_pill.island_notifications = v)),
        row(C::Notifications, "sa-island-notif-win", L::Bell, "Windows banner settings", "Manage Windows banners and notification history by app", Control(|c, _| button("sa-island-notif-win", c.p, "Open settings", |_, _| crate::dock::open_windows_notification_settings()))),
        row(C::Notifications, "sa-island-notif-apps", L::Bell, "Apps using EasyIsland banners", "", Block(|c, _| {
            let apps = &c.s.island_notification_apps;
            v_flex().gap(px(8.0))
                .when(apps.is_empty(), |view| view.child(div().text_sm().child("Windows displays app banners by default.")))
                .children(apps.iter().map(|(id, name)| {
                    let mute_id = id.clone();
                    let windows_id = id.clone();
                    let muted = c.s.island_muted_notification_apps.contains(id);
                    h_flex().id(SharedString::from(format!("sa-island-notif-app-{id}"))).gap(px(8.0)).items_center().flex_wrap()
                        .child(div().flex_1().text_sm().child(name.clone()))
                        .child(button("sa-island-notif-mute", c.p, if muted { "Unmute" } else { "Mute" }, move |_, cx| {
                            settings::update(cx, |s| {
                                if muted {
                                    s.island_muted_notification_apps.remove(&mute_id);
                                } else {
                                    s.island_muted_notification_apps.insert(mute_id.clone());
                                }
                            });
                        }))
                        .child(button("sa-island-notif-native", c.p, "Use Windows banners", move |_, cx| {
                            settings::update(cx, |s| { s.island_notification_apps.remove(&windows_id); });
                            crate::dock::open_windows_notification_settings();
                        }))
                }))
                .into_any_element()
        })),
        row(C::Notifications, "sa-dnd", L::BellOff, t!("Rahatsız etme"), t!("Bildirim rozetlerini susturur"), Switch(|s| s.dock_dnd, |st, v| st.dock_dnd = v)),
        row(C::Notifications, "sa-mixer-mute", L::VolumeX, t!("Uygulama başına susturma"), t!("Denetim merkezindeki ses karıştırıcı"), Switch(|s| s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v)),
        row(C::Notifications, "sa-scroll-vol", L::Volume2, t!("Simge üzerinde kaydırınca ses"), "", Switch(|s| s.dock_scroll_volume, |st, v| st.dock_scroll_volume = v)),
        row(C::Notifications, "sa-media-scrub", L::Play, t!("Çalan parçada zaman çizgisi"), "", Switch(|s| s.dock_media_scrub, |st, v| st.dock_media_scrub = v)),
        // ------------------------------------------------------------- Power and stats
        row(C::Power, "sa-bar-pwr-toggle", L::Zap, t!("Çubukta güç düğmesi"), t!("Dengeli ve performans arasında tek tık"), Switch(|s| s.dock_top_pill.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v)),
        row(C::Power, "sa-conservation", L::ShieldCheck, t!("Pil koruma (%80)"), t!("Prizdeyken şarjı yaklaşık %80'de tutar (Lenovo)"), Control(|c, _| conservation_control(c, false))),
        row(C::Power, "sa-rapid", L::Zap, t!("Hızlı şarj"), t!("Pil koruma kapalıyken daha hızlı doldurur (Lenovo)"), Control(|c, _| conservation_control(c, true))),
        row(C::Power, "sa-auto-battery", L::BatteryCharging, t!("Pildeyken verimlilik"), t!("Pilde güç modu verimliliğe geçer, prizde geri döner"), Switch(|s| s.dock_auto_battery, |st, v| st.dock_auto_battery = v)),
        row(C::Power, "sa-easyawake", L::Coffee, t!("EasyAwake (uyanık tut)"), t!("Açıkken bilgisayar uyumaz, ekran kapanmaz"), Control(|c, _| {
            let awake = rf_win::sysstatus::toggles::awake_anywhere();
            switch("sa-easyawake", c.p, awake, move |_, cx| {
                // (the dock holds it where it runs, so that there is one EasyAwake: 10.1)
                if !rf_win::single_instance::send_to(crate::dock::control::APP, if awake { "awake off" } else { "awake on" }) {
                    rf_win::sysstatus::toggles::set_awake(!awake);
                }
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    cx.update(|cx| cx.refresh_windows());
                })
                .detach();
            })
        })),
        row(C::Power, "sa-temp-unit", L::Thermometer, t!("Sıcaklık birimi"), t!("Algılayıcılar, pil ve hava durumu"), Control(|c, _| dropdown("sa-temp-unit", c.p, c.s.temp_unit_fahrenheit, vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())], |st, v| st.temp_unit_fahrenheit = v))),
        row(C::Power, "sa-sysmon-fan", L::Fan, t!("Ekran kartı fanı"), t!("EasyStats'ta NVIDIA fan hızı"), Switch(|s| s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v)),
        row(C::Power, "sa-sysmon-end", L::X, t!("Görevi sonlandır düğmesi"), "", Switch(|s| s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v)),
        row(C::Power, "sa-sysmon-net", L::Wifi, t!("Ağ hızı"), "", Switch(|s| s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v)),
        // ------------------------------------------------------------- System
        row(C::System, "sa-run-at-startup", L::Play, t!("Windows ile başlat"), t!("Oturum açılır açılmaz başlar"), Control(|c, _| {
            let v = c.view.clone();
            switch("sa-run-at-startup", c.p, c.hub.run_at_startup, move |_, cx| {
                let _ = v.update(cx, |me, cx| me.toggle_startup(cx));
            })
        })),
        row(C::System, "sa-dock-enabled", L::Power, t!("EasySpace açık"), t!("Dock sürecini başlatır veya durdurur"), Switch(|s| s.dock_enabled, |st, v| {
            st.dock_enabled = v;
            if !v {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                    crate::shell::taskbar_hide::emergency_restore_now();
                });
            }
        })),
        row(C::System, "sa-safe-wake", L::Power, "Safe Wake", "Close EasySpace for sleep and reopen it after Windows unlocks and Explorer responds.", Switch(|s| s.shell_safe_wake, |st, v| st.shell_safe_wake = v)),
        row(C::System, "sa-hide-tb", L::EyeOff, t!("Windows görev çubuğunu gizle"), "", Switch(|s| s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v)),
        row(C::System, "sa-tray-host", L::ChevronUp, t!("Bildirim alanını EasySpace göstersin"), "", Switch(|s| s.shell_tray_host, |st, v| st.shell_tray_host = v)),
        row(C::System, "sa-restore-tb", L::RotateCcw, t!("Görev çubuğunu geri getir"), t!("Görev çubuğunu hemen gösterir"), Control(|c, _| button("sa-restore-taskbar-btn", c.p, t!("Geri getir"), |_, _| crate::shell::taskbar_hide::emergency_restore_now()))),
        row(C::System, "sa-wake-diagnostics", L::Activity, "Diagnose next wake", "Record Windows thread waits locally for one wake. Administrator approval is required.", Control(|c, _| {
            button("sa-diagnose-wake-btn", c.p, "Arm recorder", |_, _| crate::shell::wake_diagnostics::arm())
        })),
        row(C::System, "sa-wake-reports", L::FileText, "Wake reports", "Open local timelines and performance traces", Control(|c, _| {
            button("sa-wake-reports-btn", c.p, "Open folder", |_, _| crate::shell::wake_diagnostics::open_reports())
        })),
        row(C::System, "sa-files", L::FileText, t!("Ayarları taşı"), t!("Ayarları dosyaya yaz veya dosyadan al. Takvim bağlantısı dosyaya yazılmaz."), Control(files_row)),
        row(C::System, "sa-update", L::Download, t!("Güncellemeler"), t!("Yalnız düğmeye basınca GitHub'a bakar"), Control(update_row)),
        row(C::System, "sa-reset", L::RotateCcw, t!("EasySpace ayarlarını sıfırla"), t!("Varsayılanlar, geri alınabilir"), Block(reset_row)),
    ];
    // every part of the bar can be searched for; on its page they are the strip of chips
    for (id, _, icon, label, desc, _, get, set) in bar_core_items() {
        v.push(Row { page: C::BarAndDock, id, icon, title: label, desc, body: Body::BarPart(get, set), search_only: true });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::{Body, matching, rows};
    use crate::settings_app::Category;

    #[test]
    fn every_setting_is_on_a_page_and_found_by_its_name() {
        let all = rows();
        let mut ids = std::collections::HashSet::new();
        for r in &all {
            assert!(!r.title.is_empty(), "{}", r.id);
            assert!(ids.insert(r.id), "two rows are called {}", r.id);
            if !matches!(r.body, Body::Heading) {
                let found = matching(&all, &r.title.to_lowercase());
                assert!(found.iter().any(|f| f.id == r.id), "{} is missing from search", r.id);
            }
        }
        for page in Category::ALL {
            assert!(all.iter().any(|r| r.page == page && !r.search_only), "{page:?} is empty");
        }
    }
}
