//! Animated New Year desktop snowfall overlay with capped surface settling and shake-to-clear:
//! - Falls smoothly across the primary desktop work area with 3 parallax layers (far/mid/near bokeh) and wind gusts
//! - Accumulates soft velvety snow drifts (capped cleanly so it never hides text/buttons) on exposed:
//!   * Windows Desktop Icons (`SysListView32`)
//!   * Pinned Mac Desktop Widgets
//!   * Non-maximized window top frames
//! - Reacts to shaking pinned widgets, moved/shaken desktop icons, shaken windows, or rapid cursor wiggle by bursting
//!   the settled snow off into swirling scatter flakes and resetting mound height
//! - 100% click-through (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), hides in fullscreen/suspend,
//!   and uses zero CPU/GPU when `seasonal_decor` is toggled off.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::*;
use rf_win::dock::layout::Rect;
use rf_win::dock::snow_surfaces::{SnowSurface, SurfaceKind, SurfaceSnapshot};

use super::host;

const TARGET_FPS_MS: u64 = 33; // ~30 fps velvety snow, ultra-low GPU/CPU draw
const SURFACE_POLL_EVERY: Duration = Duration::from_millis(180);
const MAX_FLAKES: usize = 128;
const MOUND_BINS: usize = 24;

#[derive(Clone, Copy, Debug)]
struct Flake {
    x: f32,
    y: f32,
    vy: f32,
    radius: f32,
    layer: u8,
    phase: f32,
    alpha: f32,
}

#[derive(Clone, Copy, Debug)]
struct ScatterFlake {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    life: f32,
}

#[derive(Clone, Debug)]
struct Mound {
    kind: SurfaceKind,
    x: i32,
    y: i32,
    width: i32,
    cap_px: f32,
    bins: [f32; MOUND_BINS],
    last_seen_ms: u64,
}

impl Mound {
    fn new(s: &SnowSurface, now_ms: u64) -> Self {
        Self {
            kind: s.kind,
            x: s.x,
            y: s.y,
            width: s.width.max(18),
            cap_px: s.max_cap_px(),
            bins: [0.0; MOUND_BINS],
            last_seen_ms: now_ms,
        }
    }

    fn deposit_at(&mut self, world_x: f32, amount: f32) {
        let u = ((world_x - self.x as f32) / self.width.max(1) as f32).clamp(0.0, 0.999);
        let center = (u * MOUND_BINS as f32) as isize;
        for offset in -1isize..=1 {
            let idx = center + offset;
            if idx >= 0 && (idx as usize) < MOUND_BINS {
                let w = if offset == 0 { 0.52 } else { 0.24 };
                let bin = &mut self.bins[idx as usize];
                *bin = (*bin + amount * w).min(self.cap_px);
            }
        }
    }

    fn smooth_and_grow(&mut self, ambient: f32) {
        let mut next = self.bins;
        for i in 0..MOUND_BINS {
            let prev = if i > 0 { self.bins[i - 1] } else { self.bins[i] * 0.65 };
            let next_v = if i + 1 < MOUND_BINS { self.bins[i + 1] } else { self.bins[i] * 0.65 };
            let avg = self.bins[i] * 0.72 + (prev + next_v) * 0.14;
            next[i] = (avg + ambient).min(self.cap_px);
        }
        self.bins = next;
    }

    fn max_height(&self) -> f32 {
        self.bins.iter().copied().fold(0.0f32, f32::max)
    }

    fn contains_near(&self, px_x: i32, px_y: i32, radius: i32) -> bool {
        px_x >= self.x - radius && px_x <= self.x + self.width + radius && (px_y - self.y).abs() <= radius
    }
}

struct Rng(u32);

impl Rng {
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x % 10_000) as f32 / 10_000.0
    }
}

pub struct SnowSim {
    bounds: Rect,
    flakes: Vec<Flake>,
    scatter: Vec<ScatterFlake>,
    mounds: HashMap<u64, Mound>,
    occluders: Vec<Rect>,
    surfaces: Vec<SnowSurface>,
    rng: Rng,
    elapsed: f32,
}

impl SnowSim {
    pub fn new(bounds: Rect) -> Self {
        let mut sim = Self {
            bounds,
            flakes: Vec::with_capacity(MAX_FLAKES),
            scatter: Vec::new(),
            mounds: HashMap::new(),
            occluders: Vec::new(),
            surfaces: Vec::new(),
            rng: Rng(0x2027_1225),
            elapsed: 0.0,
        };
        sim.populate_flakes();
        sim
    }

    pub fn resize(&mut self, bounds: Rect) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.flakes.clear();
            self.populate_flakes();
        }
    }

    fn spawn_flake(&mut self, random_y: bool) -> Flake {
        let roll = self.rng.next_f32();
        let layer = if roll < 0.54 {
            0
        } else if roll < 0.87 {
            1
        } else {
            2
        };
        let (vy, radius, alpha) = match layer {
            0 => (26.0 + self.rng.next_f32() * 14.0, 1.3 + self.rng.next_f32() * 0.9, 0.42 + self.rng.next_f32() * 0.22),
            1 => (42.0 + self.rng.next_f32() * 18.0, 2.2 + self.rng.next_f32() * 1.3, 0.66 + self.rng.next_f32() * 0.26),
            _ => (62.0 + self.rng.next_f32() * 24.0, 3.6 + self.rng.next_f32() * 1.9, 0.24 + self.rng.next_f32() * 0.16),
        };
        let w = self.bounds.width().max(100) as f32;
        let h = self.bounds.height().max(100) as f32;
        Flake {
            x: self.bounds.left as f32 + self.rng.next_f32() * w,
            y: self.bounds.top as f32 + if random_y { self.rng.next_f32() * h } else { -self.rng.next_f32() * 32.0 },
            vy,
            radius,
            layer,
            phase: self.rng.next_f32() * std::f32::consts::TAU,
            alpha,
        }
    }

    fn populate_flakes(&mut self) {
        let area = self.bounds.width().max(1) as f32 * self.bounds.height().max(1) as f32;
        let target = ((area / 19_000.0) as usize).clamp(42, MAX_FLAKES);
        while self.flakes.len() < target {
            let f = self.spawn_flake(true);
            self.flakes.push(f);
        }
    }

    pub fn apply_snapshot(&mut self, snap: SurfaceSnapshot, now_ms: u64) {
        self.occluders = snap.occluders;
        for (sx, sy, strength) in snap.shakes {
            self.trigger_shake(sx, sy, strength);
        }
        // Keep stable surface accumulator per unoccluded ledge.
        let mut seen = Vec::with_capacity(snap.surfaces.len());
        for s in &snap.surfaces {
            let key = (s.id ^ ((s.x as u64) << 16)) & 0xFFFF_FFFF_FFFF_FFFF;
            seen.push(key);
            let m = self.mounds.entry(key).or_insert_with(|| Mound::new(s, now_ms));
            if (m.x - s.x).abs() > 16 || (m.y - s.y).abs() > 16 {
                // Moved surface starts gentle blend without stale offset artifacts
                m.x = s.x;
                m.y = s.y;
                m.width = s.width;
            } else {
                m.x = s.x;
                m.y = s.y;
                m.width = s.width;
            }
            m.kind = s.kind;
            m.cap_px = s.max_cap_px();
            m.last_seen_ms = now_ms;
        }
        self.mounds.retain(|_, m| now_ms.saturating_sub(m.last_seen_ms) < 600);
        self.surfaces = snap.surfaces;
    }

    fn trigger_shake(&mut self, sx: i32, sy: i32, strength: f32) {
        let radius = (175.0 * strength).round() as i32;
        let mut cleared_centers: Vec<(f32, f32, f32)> = Vec::new();
        for m in self.mounds.values_mut() {
            if m.contains_near(sx, sy, radius) && m.max_height() > 0.3 {
                let cx = m.x as f32 + m.width as f32 * 0.5;
                let h = m.max_height();
                m.bins = [0.0; MOUND_BINS];
                cleared_centers.push((cx, m.y as f32, h));
            }
        }
        // Spawn celebratory burst flakes at every cleared ledge (plus cursor pulse fallback)
        if cleared_centers.is_empty() {
            cleared_centers.push((sx as f32, sy as f32, 3.0));
        }
        for (cx, cy, depth) in cleared_centers.into_iter().take(4) {
            let count = (10 + (depth * 2.2) as usize).min(24);
            for _ in 0..count {
                if self.scatter.len() >= 180 {
                    break;
                }
                let ang = self.rng.next_f32() * std::f32::consts::TAU;
                let spd = 55.0 + self.rng.next_f32() * 145.0 * strength;
                self.scatter.push(ScatterFlake {
                    x: cx + (self.rng.next_f32() - 0.5) * 34.0,
                    y: cy + (self.rng.next_f32() - 0.5) * 10.0,
                    vx: ang.cos() * spd,
                    vy: ang.sin() * spd * 0.65 - 38.0,
                    radius: 1.5 + self.rng.next_f32() * 2.2,
                    life: 1.0,
                });
            }
        }
    }

    pub fn step(&mut self, dt_sec: f32) {
        let dt = dt_sec.clamp(0.004, 0.08);
        self.elapsed += dt;
        let wind = 11.0 * (self.elapsed * 0.29).sin() + 5.0 * (self.elapsed * 0.71).cos();
        let l = self.bounds.left as f32;
        let r = self.bounds.right as f32;
        let t = self.bounds.top as f32;
        let b = self.bounds.bottom as f32;

        // Precompute lightweight mound lookup rectangles to settle colliding flakes cleanly.
        let mound_keys: Vec<(u64, i32, i32, i32)> = self.mounds.iter().map(|(&k, m)| (k, m.x, m.x + m.width, m.y)).collect();

        for i in 0..self.flakes.len() {
            let mut f = self.flakes[i];
            let layer_wind = wind * (0.55 + 0.28 * f.layer as f32);
            let sway = (self.elapsed * 1.45 + f.phase).sin() * (8.0 + f.layer as f32 * 5.0);
            f.x += (layer_wind + sway) * dt;
            let prev_y = f.y;
            f.y += f.vy * dt;

            if f.x < l - 12.0 {
                f.x = r + 6.0;
            } else if f.x > r + 12.0 {
                f.x = l - 6.0;
            }

            // Check ledge collision for snow accumulation
            let mut landed = false;
            if f.layer < 2 {
                for &(k, mx0, mx1, my) in &mound_keys {
                    let yf = my as f32;
                    if prev_y <= yf && f.y >= yf - 1.5 && f.x >= mx0 as f32 && f.x <= mx1 as f32 {
                        if let Some(m) = self.mounds.get_mut(&k) {
                            m.deposit_at(f.x, 0.55 + 0.35 * f.layer as f32);
                        }
                        landed = true;
                        break;
                    }
                }
            }

            if landed || f.y > b + 12.0 {
                let fresh = self.spawn_flake(false);
                f.x = fresh.x;
                f.y = t - 4.0 - self.rng.next_f32() * 16.0;
            }
            self.flakes[i] = f;
        }

        // Gentle ambient fill & smooth pillow rounding (strictly bounded at cap_px)
        let ambient = 0.085 * dt;
        for m in self.mounds.values_mut() {
            m.smooth_and_grow(ambient);
        }

        // Update scatter burst particles from shaken widgets/icons/windows
        for p in &mut self.scatter {
            p.vx *= (1.0 - 2.4 * dt).max(0.0);
            p.vy += 240.0 * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.life -= 1.35 * dt;
        }
        self.scatter.retain(|p| p.life > 0.02 && p.y <= b + 20.0);
    }
}

/// Returns true when `(px_x, px_y)` lies strictly inside the body of an opaque foreground window (below its top ledge),
/// so falling snow drops gently onto windows' top titlebars & open desktop without cluttering active app content!
pub fn point_inside_window_body(px_x: f32, px_y: f32, occluders: &[Rect]) -> bool {
    let x = px_x.round() as i32;
    let y = px_y.round() as i32;
    occluders.iter().any(|r| x >= r.left + 2 && x <= r.right - 2 && y >= r.top + 8 && y <= r.bottom - 2)
}

// ------------------------------------------------------------------------------------------------ Overlay Window Lifecycle

struct SnowState {
    window: AnyWindowHandle,
    _task: Task<()>,
}

impl Global for SnowState {}

struct SnowView {
    sim: SnowSim,
    scale: f32,
    dark: bool,
    hidden_for_fullscreen: bool,
    last_tick: Instant,
    cursor_shake: crate::seasonal::DragShakeDetector,
}

impl SnowView {
    fn new(bounds: Rect, scale: f32, dark: bool) -> Self {
        Self {
            sim: SnowSim::new(bounds),
            scale,
            dark,
            hidden_for_fullscreen: false,
            last_tick: Instant::now(),
            cursor_shake: crate::seasonal::DragShakeDetector::default(),
        }
    }
}

impl Render for SnowView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if self.hidden_for_fullscreen {
            return div().into_any_element();
        }
        let scale = self.scale.max(0.5);
        let origin_x = self.sim.bounds.left as f32;
        let origin_y = self.sim.bounds.top as f32;
        let dark = self.dark;
        let occ = self.sim.occluders.clone();
        let flakes = self.sim.flakes.clone();
        let scatter = self.sim.scatter.clone();
        let mounds: Vec<(i32, i32, i32, [f32; MOUND_BINS])> =
            self.sim.mounds.values().filter(|m| m.max_height() > 0.25).map(|m| (m.x, m.y, m.width, m.bins)).collect();

        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let to_lp = |gx: f32, gy: f32| point(px((gx - origin_x) / scale), px((gy - origin_y) / scale));

                // 1. Settled drifts on exposed desktop icons, widgets, and floating window tops
                let shade_col = if dark { hsla(210. / 360., 0.34, 0.74, 0.34) } else { hsla(212. / 360., 0.32, 0.56, 0.38) };
                let snow_col = hsla(202. / 360., 0.25, 0.985, if dark { 0.92 } else { 0.96 });
                let glint_col = hsla(0., 0., 1.0, 0.88);
                for &(mx, my, mw, bins) in &mounds {
                    let mw_f = mw.max(18) as f32;
                    let mut top_pts = Vec::with_capacity(MOUND_BINS + 1);
                    let mut bot_pts = Vec::with_capacity(MOUND_BINS + 1);
                    let mut shade_pts = Vec::with_capacity(MOUND_BINS + 1);
                    for i in 0..=MOUND_BINS {
                        let u = i as f32 / MOUND_BINS as f32;
                        let taper = ((u / 0.14).min((1.0 - u) / 0.14)).clamp(0.0, 1.0);
                        let smooth_taper = taper * taper * (3.0 - 2.0 * taper);
                        let h_raw = if i == MOUND_BINS { bins[MOUND_BINS - 1] } else { bins[i] };
                        let rise = h_raw * smooth_taper;
                        let gx = mx as f32 + u * mw_f;
                        let gy = my as f32;
                        // Drifts puff gently *upward* slightly above the top rim & down 1.5px onto the bezel
                        top_pts.push(to_lp(gx, gy - rise));
                        bot_pts.push(to_lp(gx, gy + (1.2 + rise * 0.22)));
                        shade_pts.push(to_lp(gx, gy + (2.4 + rise * 0.32)));
                    }
                    let mut poly_shade: Vec<Point<Pixels>> = top_pts.clone();
                    poly_shade.extend(shade_pts.into_iter().rev());
                    let mut b = PathBuilder::fill();
                    b.add_polygon(&poly_shade, true);
                    if let Ok(path) = b.build() {
                        window.paint_path(path, shade_col);
                    }
                    let mut poly_body: Vec<Point<Pixels>> = top_pts.clone();
                    poly_body.extend(bot_pts.into_iter().rev());
                    let mut b2 = PathBuilder::fill();
                    b2.add_polygon(&poly_body, true);
                    if let Ok(path) = b2.build() {
                        window.paint_path(path, snow_col);
                    }
                    if top_pts.len() >= 2 {
                        let mut bs = PathBuilder::stroke(px(0.8));
                        bs.add_polygon(&top_pts, false);
                        if let Ok(path) = bs.build() {
                            window.paint_path(path, glint_col);
                        }
                    }
                }

                // 2. Falling parallax snowflakes (auto-skipped over active app window interiors for zero distraction)
                for f in &flakes {
                    if point_inside_window_body(f.x, f.y, &occ) {
                        continue;
                    }
                    let pt = to_lp(f.x, f.y);
                    let r = px(f.radius / scale);
                    let col = if f.layer == 2 {
                        hsla(204. / 360., 0.35, 0.96, f.alpha)
                    } else {
                        hsla(202. / 360., 0.18, 0.99, f.alpha)
                    };
                    let segs = if f.layer == 2 { 10 } else { 6 };
                    let mut pts = Vec::with_capacity(segs);
                    for k in 0..segs {
                        let a = (k as f32 / segs as f32) * std::f32::consts::TAU;
                        pts.push(point(pt.x + r * a.cos(), pt.y + r * a.sin()));
                    }
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&pts, true);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, col);
                    }
                }

                // 3. Burst particles when user shakes an item!
                for s in &scatter {
                    let pt = to_lp(s.x, s.y);
                    let r = px((s.radius * (0.4 + 0.6 * s.life)) / scale);
                    let mut pts = Vec::with_capacity(6);
                    for k in 0..6 {
                        let a = (k as f32 / 6.0) * std::f32::consts::TAU;
                        pts.push(point(pt.x + r * a.cos(), pt.y + r * a.sin()));
                    }
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&pts, true);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, hsla(200. / 360., 0.15, 1.0, 0.92 * s.life.clamp(0.0, 1.0)));
                    }
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}

pub(super) fn sync(cx: &mut App) {
    let want = crate::seasonal::on(cx);
    if !want {
        stop(cx);
        return;
    }
    if cx.has_global::<SnowState>() {
        return;
    }
    let Some(home) = host::home_monitor(cx) else {
        return;
    };
    let bounds = home.work;
    let scale = home.scale;
    let dark = host::is_dark(cx);
    let (x, y, w, h) = (bounds.left as f32 / scale, bounds.top as f32 / scale, bounds.width().max(1) as f32 / scale, bounds.height().max(1) as f32 / scale);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        window_min_size: Some(size(px(1.0), px(1.0))),
        display_id: cx.primary_display().map(|d| d.id()),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };
    let Ok(win) = cx.open_window(opts, move |_, cx| cx.new(move |_| SnowView::new(bounds, scale, dark))) else {
        return;
    };
    let hwnd = win
        .update(cx, |_, window, _| {
            raw_window_handle::HasWindowHandle::window_handle(window).ok().and_then(|h| match h.as_raw() {
                raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        })
        .ok()
        .flatten()
        .unwrap_or(0);
    let lowest = host::lowest_island_hwnd(cx);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::make_clickthrough(hwnd);
            let _ = rf_win::dock::island::place_behind(hwnd, bounds, lowest);
        });
    }
    let any_win: AnyWindowHandle = win.into();
    let entity = win.entity(cx).ok();
    let own_pid = std::process::id();
    let start_instant = Instant::now();
    let task = cx.spawn(async move |cx| {
        let mut last_poll = Instant::now() - SURFACE_POLL_EVERY;
        let mut cached_snap: Option<SurfaceSnapshot> = None;
        loop {
            cx.background_executor().timer(Duration::from_millis(TARGET_FPS_MS)).await;
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(1200) {
                continue;
            }
            let now = Instant::now();
            let now_ms = now.duration_since(start_instant).as_millis() as u64;
            let do_poll = now.duration_since(last_poll) >= SURFACE_POLL_EVERY;
            if do_poll {
                last_poll = now;
                let (widgets_rects, dock_rects) = cx.update(|cx| {
                    (super::widgets::desktop_widget_rects(cx), host::dock_window_rects(cx))
                });
                let snap = cx
                    .background_executor()
                    .spawn(async move { rf_win::dock::snow_surfaces::snapshot(own_pid, &widgets_rects, &dock_rects, now_ms) })
                    .await;
                cached_snap = Some(snap);
            }
            let res = cx.update(|cx| {
                if !crate::seasonal::on(cx) {
                    return false;
                }
                let Some(home) = host::home_monitor(cx) else {
                    return true;
                };
                let full = host::is_fullscreen(cx);
                let lowest = host::lowest_island_hwnd(cx);
                let dark = host::is_dark(cx);
                let mut pulses = crate::seasonal::take_shakes();
                let mut pt = windows::Win32::Foundation::POINT::default();
                let cursor_pt = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.is_ok().then_some((pt.x, pt.y));
                if let Some(ref ent) = entity {
                    let _ = ent.update(cx, |view, cx| {
                        view.hidden_for_fullscreen = full;
                        view.dark = dark;
                        view.scale = home.scale;
                        view.sim.resize(home.work);
                        if let Some((cx_p, cy_p)) = cursor_pt
                            && view.cursor_shake.push(cx_p, now_ms, 3)
                        {
                            pulses.push(crate::seasonal::ShakePulse { x: cx_p, y: cy_p, strength: 1.0 });
                        }
                        if let Some(snap) = cached_snap.take() {
                            view.sim.apply_snapshot(snap, now_ms);
                        }
                        for p in pulses {
                            view.sim.trigger_shake(p.x, p.y, p.strength);
                        }
                        if !full {
                            let dt = now.duration_since(view.last_tick).as_secs_f32();
                            view.sim.step(dt);
                        }
                        view.last_tick = now;
                        cx.notify();
                    });
                }
                if hwnd != 0 && do_poll {
                    host::on_message_loop(cx, move || {
                        rf_win::dock::island::set_visible(hwnd, !full);
                        if !full {
                            let _ = rf_win::dock::island::place_behind(hwnd, home.work, lowest);
                        }
                    });
                }
                true
            });
            if !res {
                break;
            }
        }
    });
    cx.set_global(SnowState { window: any_win, _task: task });
}

pub(super) fn stop(cx: &mut App) {
    if cx.has_global::<SnowState>() {
        let state = cx.remove_global::<SnowState>();
        let win = state.window;
        let _ = win.update(cx, |_, window, _| window.remove_window());
    }
}

pub(super) fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<SnowState>().map(|s| vec![s.window.window_id()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{SnowSim, point_inside_window_body};
    use rf_win::dock::layout::Rect;
    use rf_win::dock::snow_surfaces::{SnowSurface, SurfaceKind, SurfaceSnapshot};

    #[test]
    fn snow_accumulates_up_to_cap_and_shake_clears_it() {
        let mut sim = SnowSim::new(Rect::new(0, 0, 1280, 720));
        let surface = SnowSurface {
            id: 42,
            kind: SurfaceKind::DesktopIcon,
            x: 200,
            y: 300,
            width: 80,
            height: 64,
        };
        sim.apply_snapshot(
            SurfaceSnapshot { surfaces: vec![surface], occluders: Vec::new(), shakes: Vec::new(), any_maximized: false },
            0,
        );
        // Simulate long snowfall: height must accumulate cleanly yet never exceed max_cap_px (5.5px).
        for i in 0..400 {
            if i % 20 == 0 {
                sim.apply_snapshot(
                    SurfaceSnapshot { surfaces: vec![surface], occluders: Vec::new(), shakes: Vec::new(), any_maximized: false },
                    (i * 33) as u64,
                );
            }
            sim.step(0.05);
        }
        let max_h = sim.mounds.values().map(|m| m.max_height()).fold(0.0f32, f32::max);
        assert!(max_h > 0.5, "snow must have settled on surface");
        assert!(max_h <= surface.max_cap_px() + 0.001, "settled snow ({max_h}) must respect cap {}", surface.max_cap_px());

        // Shaking near the icon must clear the settled mound and spawn scatter particles!
        sim.trigger_shake(240, 300, 1.0);
        let after_shake = sim.mounds.values().map(|m| m.max_height()).fold(0.0f32, f32::max);
        assert!(after_shake < 0.01, "shake must clear settled snow, got {after_shake}");
        assert!(!sim.scatter.is_empty(), "shake must spawn scatter flakes");
    }

    #[test]
    fn flakes_hide_inside_window_body_only() {
        let occ = vec![Rect::new(100, 100, 500, 400)];
        assert!(!point_inside_window_body(200.0, 100.0, &occ), "top rim keeps flakes visible for settling");
        assert!(point_inside_window_body(200.0, 220.0, &occ), "window client area hides flakes");
        assert!(!point_inside_window_body(50.0, 220.0, &occ), "exposed desktop keeps flakes visible");
    }
}
