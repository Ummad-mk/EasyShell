//! Smooth hover/press animation & anti-sticky cursor watchdog for non-activating dock/EasyBar islands.
//!
//! Why: `WS_EX_NOACTIVATE` + layered edge windows frequently miss `WM_MOUSELEAVE` when pointers cross monitor edges
//! or when popups open underneath the pointer, leaving GPUI's built-in `.hover()` permanently lit. `BarHover`
//! tracks hovered pill IDs with a smoothed 95 ms ease-in / 180 ms ease-out curve and runs a 32 ms `WindowFromPoint`
//! watchdog strictly while an element is hovered or fading out (0% idle CPU).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

const EASE_IN_SECS: f32 = 0.095;
const EASE_OUT_SECS: f32 = 0.180;
const FRAME_MS: u64 = 16;

/// Deterministic 64-bit FNV-1a ID key for bar buttons.
pub const fn key(tag: &str) -> u64 {
    let bytes = tag.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

pub const fn key_idx(tag: &str, idx: usize) -> u64 {
    key(tag) ^ ((idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

#[inline]
fn cubic_smooth(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
pub fn blend_hsla(base: Hsla, target: Hsla, alpha_factor: f32) -> Hsla {
    let f = cubic_smooth(alpha_factor);
    let premul = |c: Hsla| {
        (c.h, c.s, c.l, c.a)
    };
    let (h0, s0, l0, a0) = premul(base);
    let (_, s1, l1, a1) = premul(target);
    let a = a0 + (a1 - a0) * f;
    if a <= 0.001 {
        return Hsla { a: 0.0, ..target };
    }
    // Mix RGB/HSL components gently toward hover highlight while preserving base when resting.
    if a0 <= 0.001 {
        Hsla { a: a1 * f, ..target }
    } else {
        Hsla {
            h: h0 + (target.h - h0) * f,
            s: s0 + (s1 - s0) * f,
            l: l0 + (l1 - l0) * f,
            a,
        }
    }
}

/// Owned per-island view hover & fade animator.
pub struct BarHover {
    active_ids: HashSet<u64>,
    weights: HashMap<u64, f32>,
    last_tick: Instant,
    task: Option<Task<()>>,
}

impl Default for BarHover {
    fn default() -> Self {
        Self {
            active_ids: HashSet::new(),
            weights: HashMap::new(),
            last_tick: Instant::now(),
            task: None,
        }
    }
}

impl BarHover {
    pub fn set_hover(&mut self, id: u64, on: bool, now: Instant) -> bool {
        let changed = if on { self.active_ids.insert(id) } else { self.active_ids.remove(&id) };
        if on {
            self.weights.entry(id).or_insert(0.0);
        }
        if self.task.is_none() {
            self.last_tick = now;
        }
        changed || !self.weights.is_empty()
    }

    pub fn clear_active(&mut self) -> bool {
        let had = !self.active_ids.is_empty();
        self.active_ids.clear();
        had
    }

    pub fn weight(&self, id: u64) -> f32 {
        self.weights.get(&id).copied().unwrap_or(0.0)
    }

    pub fn is_hovered(&self, id: u64) -> bool {
        self.active_ids.contains(&id)
    }

    /// Advances hover ease weights and prunes finished animations.
    /// Returns `(needs_redraw, keep_loop_alive, animating_now)`.
    pub fn step(&mut self, now: Instant, cursor_in_window: bool) -> (bool, bool, bool) {
        let mut dropped_sticky = false;
        if !cursor_in_window && !self.active_ids.is_empty() {
            self.active_ids.clear();
            dropped_sticky = true;
        }
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.050);
        self.last_tick = now;

        for &id in &self.active_ids {
            self.weights.entry(id).or_insert(0.0);
        }

        let mut changed = dropped_sticky;
        let mut animating = false;
        let mut to_remove = Vec::new();
        for (&id, w) in self.weights.iter_mut() {
            let target = if self.active_ids.contains(&id) { 1.0 } else { 0.0 };
            if (*w - target).abs() > 0.002 {
                let delta = if target > *w { dt / EASE_IN_SECS } else { -(dt / EASE_OUT_SECS) };
                *w = (*w + delta).clamp(0.0, 1.0);
                changed = true;
                if (*w - target).abs() > 0.002 {
                    animating = true;
                }
            } else {
                *w = target;
            }
            if target == 0.0 && *w <= 0.002 {
                to_remove.push(id);
            }
        }
        for id in to_remove {
            self.weights.remove(&id);
        }
        let keep = !self.active_ids.is_empty() || !self.weights.is_empty();
        if !keep {
            self.task = None;
        }
        (changed, keep, animating)
    }

    /// Starts the bounded background frame + cursor-exit watchdog if not already active.
    pub fn ensure_loop<V: 'static>(&mut self, hwnd: isize, cx: &mut Context<V>, get_hover: fn(&mut V) -> &mut BarHover, on_force_leave: fn(&mut V, &mut App)) {
        if self.task.is_some() {
            return;
        }
        self.last_tick = Instant::now();
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut fast = true;
            loop {
                let suspended = rf_win::power_lifecycle::is_suspended();
                let delay = if suspended {
                    Duration::from_millis(1_000)
                } else if fast {
                    Duration::from_millis(FRAME_MS)
                } else {
                    rf_win::power_lifecycle::tier_duration(
                        Duration::from_millis(64),
                        Duration::from_millis(120),
                        Duration::from_millis(180),
                    )
                };
                cx.background_executor().timer(delay).await;
                if rf_win::power_lifecycle::is_suspended() {
                    continue;
                }
                let inside = hwnd == 0 || rf_win::dock::island::is_cursor_over_hwnd(hwnd);
                let Ok((redraw, keep, animating)) = this.update(cx, |view, cx| {
                    let was_any = !get_hover(view).active_ids.is_empty();
                    let res = get_hover(view).step(Instant::now(), inside);
                    if !inside && was_any {
                        on_force_leave(view, cx);
                    }
                    if res.0 {
                        cx.notify();
                    }
                    res
                }) else {
                    break;
                };
                if !keep {
                    break;
                }
                fast = animating || redraw;
            }
        }));
    }
}

/// Snapshot + hover dispatcher cloned cleanly into helper functions during render.
#[derive(Clone)]
pub struct HoverBind {
    weights: Rc<HashMap<u64, f32>>,
    dispatch: Rc<dyn Fn(u64, bool, &mut App)>,
}

impl HoverBind {
    pub fn from_hover(hover: &BarHover, dispatch: impl Fn(u64, bool, &mut App) + 'static) -> Self {
        Self {
            weights: Rc::new(hover.weights.clone()),
            dispatch: Rc::new(dispatch),
        }
    }

    pub fn weight(&self, id: u64) -> f32 {
        self.weights.get(&id).copied().unwrap_or(0.0)
    }

    pub fn fill(&self, id: u64, base: Option<Hsla>, hover: Hsla) -> Hsla {
        let base_c = base.unwrap_or(Hsla { a: 0.0, ..hover });
        blend_hsla(base_c, hover, self.weight(id))
    }

    pub fn wire(&self, el: Stateful<Div>, id: u64, base: Option<Hsla>, hover: Hsla) -> Stateful<Div> {
        let cb = self.dispatch.clone();
        el.bg(self.fill(id, base, hover)).on_hover(move |on: &bool, _, cx| cb(id, *on, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::Hsla;

    use super::{BarHover, blend_hsla, key};

    #[test]
    fn sticky_hover_clears_immediately_when_cursor_leaves_window() {
        let mut h = BarHover::default();
        let t0 = Instant::now();
        assert!(h.set_hover(key("easybar-power-btn"), true, t0));
        // Ease in over ~100ms
        let (redraw, keep, _) = h.step(t0 + Duration::from_millis(50), true);
        assert!(redraw && keep);
        assert!(h.weight(key("easybar-power-btn")) > 0.3);
        let (_, keep, _) = h.step(t0 + Duration::from_millis(120), true);
        assert!(keep);
        assert!((h.weight(key("easybar-power-btn")) - 1.0).abs() < 0.01);

        // Simulate cursor exiting window across edge without receiving WM_MOUSELEAVE
        let (redraw, keep, _) = h.step(t0 + Duration::from_millis(150), false);
        assert!(redraw && keep, "dropped active flag and began smooth fade-out");
        assert!(!h.is_hovered(key("easybar-power-btn")));

        // Finish 180ms ease-out and verify complete cleanup (0% CPU idle stop)
        let mut t = t0 + Duration::from_millis(150);
        let mut alive = true;
        for _ in 0..20 {
            t += Duration::from_millis(20);
            let (_, k, _) = h.step(t, false);
            alive = k;
            if !alive {
                break;
            }
        }
        assert!(!alive, "tracker must terminate cleanly after fade-out finishes");
        assert_eq!(h.weight(key("easybar-power-btn")), 0.0);
    }

    #[test]
    fn blend_hsla_interpolates_smoothly_without_losing_base_tint() {
        let hover = Hsla { h: 0.0, s: 0.0, l: 1.0, a: 0.14 };
        assert_eq!(blend_hsla(Hsla { a: 0.0, ..hover }, hover, 0.0).a, 0.0);
        let mid = blend_hsla(Hsla { a: 0.0, ..hover }, hover, 0.5);
        assert!(mid.a > 0.04 && mid.a < 0.12);
        let full = blend_hsla(Hsla { a: 0.0, ..hover }, hover, 1.0);
        assert!((full.a - 0.14).abs() < 0.001);
    }
}
