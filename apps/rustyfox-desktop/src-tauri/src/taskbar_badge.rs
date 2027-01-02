use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::state::AppState;

/// Rendered RGBA badge size (32×32). Digit glyphs are aligned to a 16×16 logical grid scaled 2×
/// so 100% DPI (16px) downsamples cleanly 2:1 with crisp 1px strokes, while 150% (24px) and
/// 200% (32px) retain smooth anti-aliased pill/circle edges.
pub(crate) const BADGE_SIZE: u32 = 32;

/// Signal red fill (#D92D20): flat, zero gradients, >5:1 contrast with white numerals and clear
/// figure-ground separation on both light and dark Windows taskbars.
const FILL_RGB: [f32; 3] = [217.0, 45.0, 32.0];
/// Subtle crisp outer halo (#FFFFFF) separating the badge from RustyFox's dark Obsidian app tile
/// and dark Windows taskbars without shrinking interior digit space.
const HALO_RGB: [f32; 3] = [255.0, 255.0, 255.0];
const HALO_ALPHA: f32 = 0.88;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TaskbarBadgeMode {
    #[default]
    Count,
    Dot,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeRenderKey {
    Clear,
    Dot,
    /// `1..=99` renders the exact number; `100` renders `99+`.
    Count(u8),
}

impl BadgeRenderKey {
    pub(crate) fn from_mode_and_unread(mode: TaskbarBadgeMode, unread_total: u32) -> Self {
        if unread_total == 0 {
            return Self::Clear;
        }
        match mode {
            TaskbarBadgeMode::Off => Self::Clear,
            TaskbarBadgeMode::Dot => Self::Dot,
            TaskbarBadgeMode::Count => Self::Count(unread_total.min(100) as u8),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct TaskbarBadgeCache {
    cached_key: Option<BadgeRenderKey>,
    cached_rgba: Option<Vec<u8>>,
    applied_key: Option<BadgeRenderKey>,
    #[cfg(test)]
    pub(crate) render_count: usize,
}

impl TaskbarBadgeCache {
    pub(crate) fn get_or_render(&mut self, key: BadgeRenderKey) -> Option<Vec<u8>> {
        if key == BadgeRenderKey::Clear {
            return None;
        }
        if self.cached_key == Some(key)
            && let Some(ref rgba) = self.cached_rgba
        {
            return Some(rgba.clone());
        }
        let rgba = render_badge_rgba(key)?;
        self.cached_key = Some(key);
        self.cached_rgba = Some(rgba.clone());
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        Some(rgba)
    }

    pub(crate) fn invalidate_applied(&mut self) {
        self.applied_key = None;
    }

    pub(crate) fn should_apply(&self, key: BadgeRenderKey, force: bool) -> bool {
        force || self.applied_key != Some(key)
    }

    pub(crate) fn mark_applied(&mut self, key: BadgeRenderKey) {
        self.applied_key = Some(key);
    }
}

/// 5×9 bitmap font for digits `0..=9`, rendered at 2× (10×18) on the 32×32 canvas.
/// Every stroke is 1 logical pixel (2 physical pixels at 32×32), keeping 100% DPI (16px) sharp.
const DIGITS_5X9: [[u8; 9]; 10] = [
    // 0
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
    ],
    // 1
    [
        0b00100, 0b01100, 0b10100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
    ],
    // 2
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b10000, 0b11111,
    ],
    // 3
    [
        0b01110, 0b10001, 0b00001, 0b00001, 0b00110, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    // 4
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010,
    ],
    // 5
    [
        0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    // 6
    [
        0b01110, 0b10001, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
    ],
    // 7
    [
        0b11111, 0b00001, 0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    // 8
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110,
    ],
    // 9
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
];

/// Compact 4×7 bitmap for `'9'` in `99+`, rendered at 2× (8×14).
const DIGIT_9_4X7: [u8; 7] = [
    0b0110, 0b1001, 0b1001, 0b0111, 0b0001, 0b1001, 0b0110,
];

/// Compact 3×3 bitmap for `'+'` in `99+`, rendered at 2× (6×6).
const PLUS_3X3: [u8; 3] = [0b010, 0b111, 0b010];

/// Signed distance to an axis-aligned rounded rectangle centered at `(cx, cy)` with half-extents
/// `(hx, hy)` and corner radius `r`. Negative inside, positive outside.
fn sdf_rounded_rect(x: f32, y: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hx - r);
    let qy = (y - cy).abs() - (hy - r);
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    let outside = (out_x * out_x + out_y * out_y).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn fill_supersampled_pill(
    buf: &mut [u8],
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
    halo_width: f32,
) {
    // 4×4 stratified supersampling per pixel for smooth edges at 150%/200% DPI.
    const SUB: usize = 4;
    const INV_N: f32 = 1.0 / ((SUB * SUB) as f32);

    for py in 0..BADGE_SIZE {
        for px in 0..BADGE_SIZE {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..SUB {
                let fy = (py as f32) + ((sy as f32) + 0.5) / (SUB as f32);
                for sx in 0..SUB {
                    let fx = (px as f32) + ((sx as f32) + 0.5) / (SUB as f32);
                    let d = sdf_rounded_rect(fx, fy, cx, cy, hx, hy, r);
                    if d <= 0.0 {
                        acc_r += FILL_RGB[0];
                        acc_g += FILL_RGB[1];
                        acc_b += FILL_RGB[2];
                        acc_a += 1.0;
                    } else if d <= halo_width {
                        acc_r += HALO_RGB[0] * HALO_ALPHA;
                        acc_g += HALO_RGB[1] * HALO_ALPHA;
                        acc_b += HALO_RGB[2] * HALO_ALPHA;
                        acc_a += HALO_ALPHA;
                    }
                }
            }

            let alpha = acc_a * INV_N;
            if alpha > 0.001 {
                let out_r = (acc_r * INV_N / alpha).round().clamp(0.0, 255.0) as u8;
                let out_g = (acc_g * INV_N / alpha).round().clamp(0.0, 255.0) as u8;
                let out_b = (acc_b * INV_N / alpha).round().clamp(0.0, 255.0) as u8;
                let out_a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                let idx = ((py * BADGE_SIZE + px) * 4) as usize;
                buf[idx] = out_r;
                buf[idx + 1] = out_g;
                buf[idx + 2] = out_b;
                buf[idx + 3] = out_a;
            }
        }
    }
}

/// Render a 32×32 RGBA8888 taskbar overlay badge for `key`.
/// Returns `None` for `BadgeRenderKey::Clear`.
pub(crate) fn render_badge_rgba(key: BadgeRenderKey) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; (BADGE_SIZE * BADGE_SIZE * 4) as usize];
    match key {
        BadgeRenderKey::Clear => return None,
        BadgeRenderKey::Dot => {
            // Centered solid red circle (radius 10px + 2px crisp white halo on 32×32).
            fill_supersampled_pill(&mut buf, 16.0, 16.0, 10.0, 10.0, 10.0, 2.0);
        }
        BadgeRenderKey::Count(n) if (1..=9).contains(&n) => {
            // Full circle (radius 14.5px + 1.5px white halo) with centered 5×9 digit at 2×.
            fill_supersampled_pill(&mut buf, 16.0, 16.0, 14.5, 14.5, 14.5, 1.5);
            // Logical 16×16 grid: width 5 -> x=5..10 (centered slightly left-aligned at 6? 5.5 -> use exact 2px offset)
            // Use direct 32×32 placement for exact centering: x0 = (32 - 10)/2 = 11, y0 = (32 - 18)/2 = 7.
            let rows = &DIGITS_5X9[n as usize];
            for (ry, &mask) in rows.iter().enumerate() {
                for rx in 0..5usize {
                    if (mask & (1u8 << (4 - rx))) != 0 {
                        let x0 = 11 + (rx as i32) * 2;
                        let y0 = 7 + (ry as i32) * 2;
                        for dy in 0..2 {
                            for dx in 0..2 {
                                let idx = (((y0 + dy) as u32 * BADGE_SIZE + (x0 + dx) as u32) * 4) as usize;
                                buf[idx] = 255;
                                buf[idx + 1] = 255;
                                buf[idx + 2] = 255;
                                buf[idx + 3] = 255;
                            }
                        }
                    }
                }
            }
        }
        BadgeRenderKey::Count(n) if (10..=99).contains(&n) => {
            // Rounded pill (width 30px, height 27px, +1px halo) with two 5×9 digits separated by 1 logical px.
            fill_supersampled_pill(&mut buf, 16.0, 16.0, 15.0, 13.5, 10.5, 1.0);
            let tens = (n / 10) as usize;
            let ones = (n % 10) as usize;
            // Total glyph width = 5 + 1 + 5 = 11 logical px (22px). Center: x0 = (32 - 22)/2 = 5?
            // Use even pixel alignment x0 = 6 (left digit 6..16, gap 16..18, right digit 18..28? Wait: 6+10=16, 18+10=28 -> 4px right margin vs 6px left).
            // Better: 2px-aligned x0 = 5..15 and 17..27 (centered: 5px left, 5px right; y0 = 7..25: 7px top, 7px bottom).
            // Note: on 16×16 logical grid, draw_bitmap_2x at origin_lx=2 (4..14) and 8 (16..26) has 4px left & 6px right;
            // using 32×32 even-ish centered x0=5 (5..15) and x1=17 (17..27) gives exact symmetric centering
            // while remaining 2px-thick strokes!
            for (d_idx, digit) in [tens, ones].into_iter().enumerate() {
                let rows = &DIGITS_5X9[digit];
                let base_x = if d_idx == 0 { 5i32 } else { 17i32 };
                for (ry, &mask) in rows.iter().enumerate() {
                    for rx in 0..5usize {
                        if (mask & (1u8 << (4 - rx))) != 0 {
                            let x0 = base_x + (rx as i32) * 2;
                            let y0 = 7 + (ry as i32) * 2;
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    let idx = (((y0 + dy) as u32 * BADGE_SIZE + (x0 + dx) as u32) * 4) as usize;
                                    buf[idx] = 255;
                                    buf[idx + 1] = 255;
                                    buf[idx + 2] = 255;
                                    buf[idx + 3] = 255;
                                }
                            }
                        }
                    }
                }
            }
        }
        BadgeRenderKey::Count(_) => {
            // 99+: full-width pill (30px × 25px, corner radius 7.5px, +1px halo) with
            // 4×7 '9' + 1px + 4×7 '9' + 1px + 3×3 '+' = 26px × 14px, symmetrically centered
            // at x=3..29 (3px L/R margin) and y=9..23 (5.5px T/B margin).
            fill_supersampled_pill(&mut buf, 16.0, 16.0, 15.0, 12.5, 7.5, 1.0);
            let draw_2x_px = |buf: &mut [u8], rows: &[u8], width: usize, base_x: i32, base_y: i32| {
                for (ry, &mask) in rows.iter().enumerate() {
                    for rx in 0..width {
                        if (mask & (1u8 << (width - 1 - rx))) != 0 {
                            let x0 = base_x + (rx as i32) * 2;
                            let y0 = base_y + (ry as i32) * 2;
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    let idx = (((y0 + dy) as u32 * BADGE_SIZE + (x0 + dx) as u32) * 4) as usize;
                                    buf[idx] = 255;
                                    buf[idx + 1] = 255;
                                    buf[idx + 2] = 255;
                                    buf[idx + 3] = 255;
                                }
                            }
                        }
                    }
                }
            };
            draw_2x_px(&mut buf, &DIGIT_9_4X7, 4, 3, 9);
            draw_2x_px(&mut buf, &DIGIT_9_4X7, 4, 13, 9);
            draw_2x_px(&mut buf, &PLUS_3X3, 3, 23, 13);
        }
    }
    Some(buf)
}

pub(crate) fn apply_taskbar_badge(
    app: &tauri::AppHandle,
    unread_total: u32,
    force_reapply: bool,
) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    state
        .last_unread_total
        .store(unread_total, std::sync::atomic::Ordering::Relaxed);
    let mode = state
        .taskbar_badge_mode
        .lock()
        .map(|g| *g)
        .unwrap_or_default();
    let key = BadgeRenderKey::from_mode_and_unread(mode, unread_total);

    let rgba_opt = {
        let Ok(mut cache) = state.badge_cache.lock() else {
            return;
        };
        if !cache.should_apply(key, force_reapply) {
            return;
        }
        let rgba = cache.get_or_render(key);
        cache.mark_applied(key);
        rgba
    };

    #[cfg(target_os = "windows")]
    if let Some(win) = app.get_webview_window("main") {
        let icon = rgba_opt.map(|rgba| tauri::image::Image::new_owned(rgba, BADGE_SIZE, BADGE_SIZE));
        let _ = win.set_overlay_icon(icon);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = rgba_opt;
}

pub(crate) fn reapply_taskbar_badge(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let unread = state
        .last_unread_total
        .load(std::sync::atomic::Ordering::Relaxed);
    apply_taskbar_badge(app, unread, true);
}

/// Schedules delayed taskbar overlay reapplies (160ms + ~1s) because Windows Explorer attaches
/// or recreates the taskbar button asynchronously on app startup and tray restore.
pub(crate) fn schedule_taskbar_badge_delayed_reapply(app: &tauri::AppHandle) {
    let app_delayed = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(160)).await;
        reapply_taskbar_badge(&app_delayed);
        tokio::time::sleep(std::time::Duration::from_millis(840)).await;
        reapply_taskbar_badge(&app_delayed);
    });
}

/// Reapplies the taskbar overlay badge immediately, plus 160ms and ~1s delayed fallbacks.
pub(crate) fn schedule_taskbar_badge_reapply(app: &tauri::AppHandle) {
    reapply_taskbar_badge(app);
    schedule_taskbar_badge_delayed_reapply(app);
}

pub(crate) fn invalidate_taskbar_badge_applied(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<AppState>()
        && let Ok(mut cache) = state.badge_cache.lock()
    {
        cache.invalidate_applied();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_render_key_maps_modes_and_caps_above_99() {
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 0),
            BadgeRenderKey::Clear
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 1),
            BadgeRenderKey::Count(1)
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 99),
            BadgeRenderKey::Count(99)
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 100),
            BadgeRenderKey::Count(100)
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 9999),
            BadgeRenderKey::Count(100)
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Dot, 0),
            BadgeRenderKey::Clear
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Dot, 12),
            BadgeRenderKey::Dot
        );
        assert_eq!(
            BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Off, 42),
            BadgeRenderKey::Clear
        );
    }

    #[test]
    fn badge_cache_skips_redundant_redraws_and_renders_valid_rgba() {
        let mut cache = TaskbarBadgeCache::default();
        assert_eq!(cache.get_or_render(BadgeRenderKey::Clear), None);
        assert_eq!(cache.render_count, 0);

        let r1 = cache.get_or_render(BadgeRenderKey::Count(8)).expect("badge 8");
        assert_eq!(r1.len(), (BADGE_SIZE * BADGE_SIZE * 4) as usize);
        assert_eq!(cache.render_count, 1);

        // Same key reuses cached RGBA without redrawing
        let r2 = cache.get_or_render(BadgeRenderKey::Count(8)).expect("cached 8");
        assert_eq!(r1, r2);
        assert_eq!(cache.render_count, 1);

        // Both 100 and 250 map to Count(100) ("99+") -> single render
        let k100 = BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 100);
        let k250 = BadgeRenderKey::from_mode_and_unread(TaskbarBadgeMode::Count, 250);
        assert_eq!(k100, k250);
        let _ = cache.get_or_render(k100).expect("99+");
        assert_eq!(cache.render_count, 2);
        let _ = cache.get_or_render(k250).expect("99+ cached");
        assert_eq!(cache.render_count, 2);

        // Forced reapply (used on first frontend ready / mode sync / tray restore) re-applies
        // without re-rendering cached RGBA pixels.
        cache.mark_applied(k100);
        assert!(!cache.should_apply(k100, false));
        assert!(cache.should_apply(k100, true));
        let _ = cache.get_or_render(k100).expect("99+ force cached");
        assert_eq!(cache.render_count, 2);

        // Verify white digit pixels and red background pixels exist in rendered badges
        for key in [
            BadgeRenderKey::Count(1),
            BadgeRenderKey::Count(8),
            BadgeRenderKey::Count(12),
            BadgeRenderKey::Count(99),
            BadgeRenderKey::Count(100),
            BadgeRenderKey::Dot,
        ] {
            let rgba = render_badge_rgba(key).expect("non-empty badge");
            assert_eq!(rgba.len(), (BADGE_SIZE * BADGE_SIZE * 4) as usize);
            let red_pixels = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80 && p[3] == 255)
                .count();
            assert!(red_pixels > 150, "expected solid red badge fill for {key:?}, got {red_pixels}");
            if !matches!(key, BadgeRenderKey::Dot) {
                let white_pixels = rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[0] == 255 && p[1] == 255 && p[2] == 255 && p[3] == 255)
                    .count();
                assert!(white_pixels >= 24, "expected crisp white digits for {key:?}, got {white_pixels}");
            }
        }
    }

    #[test]
    #[ignore = "exports raw 32x32 RGBA badge samples to RUSTYFOX_BADGE_DUMP_DIR for visual QA sheet"]
    fn dump_badge_rgba_samples() {
        let out_dir = std::env::var("RUSTYFOX_BADGE_DUMP_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("rustyfox-privacy-badge-shots"));
        std::fs::create_dir_all(&out_dir).unwrap();
        let samples = [
            ("1", BadgeRenderKey::Count(1)),
            ("8", BadgeRenderKey::Count(8)),
            ("12", BadgeRenderKey::Count(12)),
            ("99", BadgeRenderKey::Count(99)),
            ("99plus", BadgeRenderKey::Count(100)),
            ("dot", BadgeRenderKey::Dot),
        ];
        for (name, key) in samples {
            let rgba = render_badge_rgba(key).expect("rgba");
            std::fs::write(out_dir.join(format!("badge_{name}.rgba")), &rgba).unwrap();
        }
    }
}
