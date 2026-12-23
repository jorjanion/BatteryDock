use batterydock_core::DeviceType;
use egui::{Color32, ColorImage, Pos2, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum IconKind {
    Headset,
    Mouse,
    Keyboard,
    Gamepad,
    VRHeadset,
    Wheel,
    Camera,
    Phone,
    Unknown,
    SettingsGear,
    Refresh,
}

impl From<DeviceType> for IconKind {
    fn from(dt: DeviceType) -> Self {
        match dt {
            DeviceType::Headset => Self::Headset,
            DeviceType::Mouse => Self::Mouse,
            DeviceType::Keyboard => Self::Keyboard,
            DeviceType::Gamepad => Self::Gamepad,
            DeviceType::VRHeadset => Self::VRHeadset,
            DeviceType::Wheel => Self::Wheel,
            DeviceType::Camera => Self::Camera,
            DeviceType::Phone => Self::Phone,
            DeviceType::Unknown => Self::Unknown,
        }
    }
}

#[inline]
fn sd_circle(p: Vec2, c: Vec2, r: f32) -> f32 {
    (p - c).length() - r
}

#[inline]
fn sd_rounded_box(p: Vec2, c: Vec2, half_size: Vec2, radius: f32) -> f32 {
    let r = radius.min(half_size.x).min(half_size.y).max(0.0);
    let qx = (p.x - c.x).abs() - half_size.x + r;
    let qy = (p.y - c.y).abs() - half_size.y + r;
    let outside = Vec2::new(qx.max(0.0), qy.max(0.0)).length();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

#[inline]
fn sd_rounded_box_stroke(p: Vec2, c: Vec2, half_size: Vec2, outer_r: f32, thickness: f32) -> f32 {
    let outer = sd_rounded_box(p, c, half_size, outer_r);
    let inner_half = Vec2::new(
        (half_size.x - thickness).max(0.0),
        (half_size.y - thickness).max(0.0),
    );
    let inner_r = (outer_r - thickness).max(0.0);
    let inner = sd_rounded_box(p, c, inner_half, inner_r);
    outer.max(-inner)
}

#[inline]
fn sd_segment(p: Vec2, a: Vec2, b: Vec2, half_thickness: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = ba.length_sq();
    let h = if denom > 1e-6 {
        (pa.dot(ba) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (pa - ba * h).length() - half_thickness
}

#[inline]
fn sd_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> f32 {
    let e0 = b - a;
    let e1 = c - b;
    let e2 = a - c;
    let v0 = p - a;
    let v1 = p - b;
    let v2 = p - c;

    let pq0 = v0 - e0 * (v0.dot(e0) / e0.length_sq().max(1e-6)).clamp(0.0, 1.0);
    let pq1 = v1 - e1 * (v1.dot(e1) / e1.length_sq().max(1e-6)).clamp(0.0, 1.0);
    let pq2 = v2 - e2 * (v2.dot(e2) / e2.length_sq().max(1e-6)).clamp(0.0, 1.0);

    let s = (e0.x * e2.y - e0.y * e2.x).signum();
    let d0 = Vec2::new(pq0.length_sq(), s * (v0.x * e0.y - v0.y * e0.x));
    let d1 = Vec2::new(pq1.length_sq(), s * (v1.x * e1.y - v1.y * e1.x));
    let d2 = Vec2::new(pq2.length_sq(), s * (v2.x * e2.y - v2.y * e2.x));
    let min_dist_sq = d0.x.min(d1.x).min(d2.x);
    let min_sign = d0.y.min(d1.y).min(d2.y);
    -min_dist_sq.sqrt() * min_sign.signum()
}

/// Evaluates the signed distance field (negative inside, positive outside)
/// in normalized `[-1.0, 1.0]` coordinates (`+y` down).
fn eval_icon_sdf(kind: IconKind, p: Vec2) -> f32 {
    match kind {
        IconKind::SettingsGear => {
            // Classic 8-tooth settings cog with exact 8-way rotational & mirror symmetry
            let r = p.length();
            let d_ring = (r - 0.62).max(0.28 - r);

            let sector = std::f32::consts::FRAC_PI_4;
            let angle = p.y.atan2(p.x);
            let a = (angle + sector * 0.5).rem_euclid(sector) - sector * 0.5;
            let tx = r * a.cos();
            let ty = (r * a.sin()).abs();

            // Tapered trapezoidal tooth from tx=0.52..0.88, width tapering from 0.165 to 0.115
            let t = ((tx - 0.52) / 0.36).clamp(0.0, 1.0);
            let hw = 0.165 - 0.050 * t;
            let d_tooth = sd_rounded_box(
                Vec2::new(tx, ty),
                Vec2::new(0.70, 0.0),
                Vec2::new(0.18, hw),
                0.045,
            );

            d_ring.min(d_tooth)
        }
        IconKind::Keyboard => {
            // Crisp 2-row keyboard with wide inter-key spacing so all 4 top keys
            // stay cleanly separated at both 16x16 (status bar) and 18x18 (app)
            let mut d = sd_rounded_box_stroke(p, Vec2::ZERO, Vec2::new(0.94, 0.64), 0.16, 0.13);

            // Top row: 4 evenly spaced keys
            let key_half = Vec2::new(0.085, 0.085);
            for kx in [-0.5625_f32, -0.1875, 0.1875, 0.5625] {
                d = d.min(sd_rounded_box(p, Vec2::new(kx, -0.1875), key_half, 0.02));
            }

            // Bottom row: left modifier, centered wide spacebar, right modifier
            for kx in [-0.5625_f32, 0.5625] {
                d = d.min(sd_rounded_box(p, Vec2::new(kx, 0.1875), key_half, 0.02));
            }
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(0.0, 0.1875),
                Vec2::new(0.2725, 0.085),
                0.02,
            ));
            d
        }
        IconKind::Refresh => {
            // Two crisp clockwise circular arcs with solid triangular arrowheads
            let r = p.length();
            let radius = 0.58_f32;
            let half_stroke = 0.095_f32;
            let angle = p.y.atan2(p.x);

            let arc_sdf = |start_deg: f32, end_deg: f32| -> f32 {
                let s_rad = start_deg.to_radians();
                let e_rad = end_deg.to_radians();
                let mid = (s_rad + e_rad) * 0.5;
                let half_span = (e_rad - s_rad) * 0.5;
                let rel = (angle - mid + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let d_arc = if rel.abs() <= half_span {
                    (r - radius).abs() - half_stroke
                } else {
                    let p_start = Vec2::new(radius * s_rad.cos(), radius * s_rad.sin());
                    let p_end = Vec2::new(radius * e_rad.cos(), radius * e_rad.sin());
                    (p - p_start).length().min((p - p_end).length()) - half_stroke
                };

                // Arrowhead at clockwise tip (end_deg)
                let tip_base = Vec2::new(radius * e_rad.cos(), radius * e_rad.sin());
                let tangent = Vec2::new(-e_rad.sin(), e_rad.cos());
                let outward = Vec2::new(e_rad.cos(), e_rad.sin());
                let tip = tip_base + tangent * 0.13;
                let base_center = tip_base - tangent * 0.24;
                let v_out = base_center + outward * 0.23;
                let v_in = base_center - outward * 0.23;
                d_arc.min(sd_triangle(p, tip, v_out, v_in))
            };

            arc_sdf(-148.0, -32.0).min(arc_sdf(32.0, 148.0))
        }
        IconKind::Phone => {
            let mut d = sd_rounded_box_stroke(p, Vec2::ZERO, Vec2::new(0.52, 0.86), 0.18, 0.135);
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(0.0, -0.57),
                Vec2::new(0.16, 0.055),
                0.045,
            ));
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(0.0, 0.57),
                Vec2::new(0.21, 0.055),
                0.045,
            ));
            d
        }
        IconKind::Mouse => {
            let mut d = sd_rounded_box_stroke(p, Vec2::ZERO, Vec2::new(0.54, 0.84), 0.50, 0.145);
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(0.0, -0.34),
                Vec2::new(0.085, 0.20),
                0.075,
            ));
            d
        }
        IconKind::Headset => {
            // Smooth top headband arc + cushioned ear cups
            let band_center = Vec2::new(0.0, 0.06);
            let q = p - band_center;
            let band_r = 0.66_f32;
            let half_stroke = 0.095_f32;
            let d_band = if q.y <= 0.05 {
                (q.length() - band_r).abs() - half_stroke
            } else {
                let left_end = Vec2::new(-band_r, 0.05);
                let right_end = Vec2::new(band_r, 0.05);
                (q - left_end).length().min((q - right_end).length()) - half_stroke
            };
            let cup_half = Vec2::new(0.19, 0.36);
            let left_cup = sd_rounded_box(p, Vec2::new(-0.62, 0.30), cup_half, 0.14);
            let right_cup = sd_rounded_box(p, Vec2::new(0.62, 0.30), cup_half, 0.14);
            d_band.min(left_cup).min(right_cup)
        }
        IconKind::Gamepad => {
            let mut d = sd_rounded_box_stroke(p, Vec2::ZERO, Vec2::new(0.88, 0.60), 0.44, 0.145);
            // Left D-pad cross
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(-0.40, 0.0),
                Vec2::new(0.19, 0.065),
                0.03,
            ));
            d = d.min(sd_rounded_box(
                p,
                Vec2::new(-0.40, 0.0),
                Vec2::new(0.065, 0.19),
                0.03,
            ));
            // Right action buttons
            d = d.min(sd_circle(p, Vec2::new(0.46, -0.10), 0.095));
            d = d.min(sd_circle(p, Vec2::new(0.28, 0.10), 0.095));
            d
        }
        IconKind::VRHeadset => {
            let visor = sd_rounded_box(p, Vec2::new(0.0, -0.02), Vec2::new(0.88, 0.50), 0.32);
            let nose_cut = sd_rounded_box(p, Vec2::new(0.0, 0.46), Vec2::new(0.22, 0.24), 0.12);
            let outer = visor.max(-nose_cut);
            let left_lens = sd_circle(p, Vec2::new(-0.36, -0.04), 0.17);
            let right_lens = sd_circle(p, Vec2::new(0.36, -0.04), 0.17);
            outer.max(-left_lens).max(-right_lens)
        }
        IconKind::Wheel => {
            let r = p.length();
            let ring = (r - 0.80).max(0.63 - r);
            let hub = sd_circle(p, Vec2::ZERO, 0.22);
            let s_left = sd_segment(p, Vec2::new(-0.70, 0.0), Vec2::new(0.70, 0.0), 0.085);
            let s_bot = sd_segment(p, Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.70), 0.085);
            ring.min(hub).min(s_left).min(s_bot)
        }
        IconKind::Camera => {
            let body = sd_rounded_box_stroke(
                p,
                Vec2::new(0.0, 0.10),
                Vec2::new(0.86, 0.58),
                0.18,
                0.14,
            );
            let bump = sd_rounded_box(
                p,
                Vec2::new(0.0, -0.52),
                Vec2::new(0.30, 0.14),
                0.08,
            );
            let lens_r = (p - Vec2::new(0.0, 0.10)).length();
            let lens = (lens_r - 0.30).max(0.16 - lens_r);
            body.min(bump).min(lens)
        }
        IconKind::Unknown => {
            let frame = sd_rounded_box_stroke(p, Vec2::ZERO, Vec2::new(0.68, 0.68), 0.24, 0.14);
            let dot = sd_circle(p, Vec2::ZERO, 0.18);
            frame.min(dot)
        }
    }
}

/// Rasterizes an icon SDF into straight white-with-alpha RGBA bytes (`[px * px * 4]`)
/// using 6x6 subpixel supersampling for crisp, mirror-symmetric anti-aliasing.
fn rasterize_icon_rgba(kind: IconKind, px: usize) -> Vec<u8> {
    const SS: usize = 6;
    const INV_SS_SQ: f32 = 1.0 / (SS * SS) as f32;

    let mut rgba = vec![0u8; px * px * 4];
    let inv_px = 1.0 / px as f32;

    for row in 0..px {
        for col in 0..px {
            let mut hits = 0u32;
            for sy in 0..SS {
                let ny = ((row as f32 + (sy as f32 + 0.5) / SS as f32) * inv_px) * 2.0 - 1.0;
                for sx in 0..SS {
                    let nx = ((col as f32 + (sx as f32 + 0.5) / SS as f32) * inv_px) * 2.0 - 1.0;
                    if eval_icon_sdf(kind, Vec2::new(nx, ny)) <= 0.0 {
                        hits += 1;
                    }
                }
            }
            let alpha = ((hits as f32 * INV_SS_SQ) * 255.0).round() as u8;
            let idx = (row * px + col) * 4;
            rgba[idx] = 255;
            rgba[idx + 1] = 255;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = alpha;
        }
    }
    rgba
}

fn paint_sdf_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let ppp = painter.pixels_per_point().max(1.0);
    let px = (rect.width().min(rect.height()) * ppp)
        .round()
        .clamp(16.0, 128.0) as usize;

    let cache_id = egui::Id::new(("batterydock_sdf_icon_v1", kind, px));
    let ctx = painter.ctx();
    let tex: TextureHandle = if let Some(existing) = ctx.data(|d| d.get_temp::<TextureHandle>(cache_id))
    {
        existing
    } else {
        let rgba = rasterize_icon_rgba(kind, px);
        let image = ColorImage::from_rgba_unmultiplied([px, px], &rgba);
        let handle = ctx.load_texture(
            format!("bd_icon_{kind:?}_{px}"),
            image,
            TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| d.insert_temp(cache_id, handle.clone()));
        handle
    };

    // Snap destination rect to exact physical pixel boundaries so 1 texel = 1 physical pixel
    let snapped_min = Pos2::new(
        (rect.center().x * ppp - px as f32 * 0.5).round() / ppp,
        (rect.center().y * ppp - px as f32 * 0.5).round() / ppp,
    );
    let snapped_rect = Rect::from_min_size(snapped_min, Vec2::splat(px as f32 / ppp));

    painter.image(
        tex.id(),
        snapped_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
}

pub struct DevicePainter;

impl DevicePainter {
    /// Draws a crisp, pixel-snapped supersampled device icon
    pub fn paint_device_icon(
        painter: &egui::Painter,
        rect: Rect,
        device_type: DeviceType,
        color: Color32,
    ) {
        paint_sdf_icon(painter, rect, IconKind::from(device_type), color);
    }

    /// Draws a modern, rounded battery bar with percentage fill and charging icon
    #[allow(dead_code)]
    pub fn paint_battery_meter(
        painter: &egui::Painter,
        rect: Rect,
        percentage: u8,
        is_charging: bool,
        low_threshold: u8,
        crit_threshold: u8,
        pulse_alpha: f32,
    ) {
        Self::paint_battery_meter_themed(
            painter,
            rect,
            percentage,
            is_charging,
            low_threshold,
            crit_threshold,
            pulse_alpha,
            false,
        );
    }

    /// Returns the unified semantic battery level color used across both the dock pill and the main window.
    pub fn battery_level_color(
        percentage: u8,
        is_charging: bool,
        low_threshold: u8,
        crit_threshold: u8,
        is_light: bool,
    ) -> Color32 {
        let pct = percentage.min(100);
        if is_charging {
            if is_light {
                Color32::from_rgb(2, 132, 199)
            } else {
                Color32::from_rgb(56, 189, 248)
            }
        } else if pct <= crit_threshold {
            Color32::from_rgb(239, 68, 68) // Red
        } else if pct <= low_threshold {
            Color32::from_rgb(245, 158, 11) // Amber / Yellow
        } else if pct > 50 {
            Color32::from_rgb(34, 197, 94) // Mint Emerald
        } else {
            Color32::from_rgb(132, 204, 22) // Lime
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_battery_meter_themed(
        painter: &egui::Painter,
        rect: Rect,
        percentage: u8,
        is_charging: bool,
        low_threshold: u8,
        crit_threshold: u8,
        pulse_alpha: f32,
        is_light: bool,
    ) {
        let pct = percentage.min(100);

        // Determine battery fill color
        let base_color = Self::battery_level_color(
            pct,
            is_charging,
            low_threshold,
            crit_threshold,
            is_light,
        );
        let fill_color = if !is_charging && pct <= crit_threshold {
            let alpha = (200.0 + 55.0 * pulse_alpha) as u8;
            Color32::from_rgba_premultiplied(base_color.r(), base_color.g(), base_color.b(), alpha)
        } else {
            base_color
        };

        // Battery outer shell
        let shell_rect =
            Rect::from_min_size(rect.min, Vec2::new(rect.width() - 2.5, rect.height()));
        let border_stroke = if is_light {
            Stroke::new(1.0_f32, Color32::from_black_alpha(110))
        } else {
            Stroke::new(1.0_f32, Color32::from_white_alpha(70))
        };
        let bg_fill = if is_light {
            Color32::from_black_alpha(18)
        } else {
            Color32::from_black_alpha(100)
        };
        painter.rect_filled(shell_rect, 2.5, bg_fill);
        painter.rect_stroke(shell_rect, 2.5, border_stroke, StrokeKind::Inside);

        // Battery terminal tip (+ side)
        let tip_rect = Rect::from_min_size(
            Pos2::new(shell_rect.max.x + 0.5, shell_rect.center().y - 2.5),
            Vec2::new(1.5, 5.0),
        );
        let tip_fill = if is_light {
            Color32::from_black_alpha(110)
        } else {
            Color32::from_white_alpha(90)
        };
        painter.rect_filled(tip_rect, 0.8, tip_fill);

        // Inner battery level fill
        let padding = 1.5;
        let max_fill_w = (shell_rect.width() - padding * 2.0).max(0.0);
        let fill_w = max_fill_w * (pct as f32 / 100.0);

        if fill_w > 0.5 {
            let fill_rect = Rect::from_min_size(
                Pos2::new(shell_rect.min.x + padding, shell_rect.min.y + padding),
                Vec2::new(fill_w, shell_rect.height() - padding * 2.0),
            );
            painter.rect_filled(fill_rect, 1.5, fill_color);
        }

        // Crisp vector lightning bolt icon inside meter if charging
        if is_charging {
            let center = shell_rect.center();
            let bolt_color = Color32::WHITE;
            let outline = Color32::from_black_alpha(150);
            Self::draw_bolt_triangles(painter, center, 2.6, 4.4, outline);
            Self::draw_bolt_triangles(painter, center, 2.0, 3.8, bolt_color);
        }
    }

    fn draw_bolt_triangles(
        painter: &egui::Painter,
        center: Pos2,
        half_w: f32,
        half_h: f32,
        color: Color32,
    ) {
        let top_tri = vec![
            Pos2::new(center.x + half_w * 0.30, center.y - half_h),
            Pos2::new(center.x - half_w, center.y + half_h * 0.14),
            Pos2::new(center.x + half_w * 0.14, center.y + half_h * 0.14),
        ];
        let bot_tri = vec![
            Pos2::new(center.x + half_w, center.y - half_h * 0.14),
            Pos2::new(center.x - half_w * 0.14, center.y - half_h * 0.14),
            Pos2::new(center.x - half_w * 0.30, center.y + half_h),
        ];
        painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
    }

    /// Draws an unmistakable external charging lightning badge next to a charging peripheral
    pub fn paint_charging_icon(painter: &egui::Painter, rect: Rect, pulse_alpha: f32) {
        let center = rect.center();
        let half_w = (rect.width() * 0.42).max(2.5);
        let half_h = (rect.height() * 0.46).max(4.0);
        let gold = Color32::from_rgb(250, (196.0 + 20.0 * pulse_alpha) as u8, 21);
        Self::draw_bolt_triangles(
            painter,
            center,
            half_w + 0.7,
            half_h + 0.7,
            Color32::from_black_alpha(180),
        );
        Self::draw_bolt_triangles(painter, center, half_w, half_h, gold);
    }

    /// Draws a classic 8-tooth pixel-snapped supersampled settings gear icon
    pub fn paint_settings_gear(painter: &egui::Painter, rect: Rect, color: Color32) {
        paint_sdf_icon(painter, rect, IconKind::SettingsGear, color);
    }

    /// Draws a clean pixel-snapped supersampled two-arrow circular refresh icon
    pub fn paint_refresh_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
        paint_sdf_icon(painter, rect, IconKind::Refresh, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(rgba: &[u8], px: usize, col: usize, row: usize) -> u8 {
        rgba[(row * px + col) * 4 + 3]
    }

    #[test]
    fn test_sdf_icons_exact_mirror_and_gear_rotational_symmetry() {
        let symmetric_icons = [
            IconKind::Keyboard,
            IconKind::SettingsGear,
            IconKind::Phone,
            IconKind::Mouse,
            IconKind::Headset,
            IconKind::VRHeadset,
            IconKind::Wheel,
            IconKind::Camera,
            IconKind::Unknown,
        ];

        for &px in &[16usize, 18, 24, 32] {
            for &kind in &symmetric_icons {
                let rgba = rasterize_icon_rgba(kind, px);
                for row in 0..px {
                    for col in 0..px {
                        let left = alpha_at(&rgba, px, col, row);
                        let right = alpha_at(&rgba, px, px - 1 - col, row);
                        assert_eq!(
                            left, right,
                            "{kind:?} at {px}px not mirror-symmetric at ({col},{row}): {left} != {right}"
                        );
                    }
                }
            }

            // SettingsGear must also be vertically and diagonally symmetric (exact 8-way symmetry)
            let gear = rasterize_icon_rgba(IconKind::SettingsGear, px);
            for row in 0..px {
                for col in 0..px {
                    let a = alpha_at(&gear, px, col, row);
                    let v = alpha_at(&gear, px, col, px - 1 - row);
                    let t = alpha_at(&gear, px, row, col);
                    assert_eq!(
                        a, v,
                        "SettingsGear at {px}px not vertically symmetric at ({col},{row})"
                    );
                    assert_eq!(
                        a, t,
                        "SettingsGear at {px}px not diagonally symmetric at ({col},{row})"
                    );
                }
            }
        }
    }

    #[test]
    fn test_keyboard_icon_has_distinct_keys_and_centered_spacebar_at_16_and_18() {
        for &px in &[16usize, 18] {
            let rgba = rasterize_icon_rgba(IconKind::Keyboard, px);

            // Top key row center is ny = -0.1875
            let top_row = (((-0.1875 + 1.0) * 0.5) * px as f32).floor() as usize;
            let top_alphas: Vec<u8> = (0..px).map(|c| alpha_at(&rgba, px, c, top_row)).collect();

            // Center gap between the two inner top keys must stay cleanly open (no bridging)
            let mid_left = top_alphas[px / 2 - 1];
            let mid_right = top_alphas[px / 2];
            assert_eq!(mid_left, mid_right);
            assert!(
                mid_left <= 64,
                "Keyboard top-row center gap must stay open at {px}px, got {mid_left}: {top_alphas:?}"
            );

            // Bottom key row center is ny = +0.1875
            let bot_row = (((0.1875 + 1.0) * 0.5) * px as f32).floor() as usize;
            let row_alphas: Vec<u8> = (0..px).map(|c| alpha_at(&rgba, px, c, bot_row)).collect();

            // Center of spacebar must be bright
            let center_a = row_alphas[px / 2];
            assert!(
                center_a >= 180,
                "Keyboard spacebar center should be bright at {px}px, got {center_a}: {row_alphas:?}"
            );

            // Gap column between left key (x=-0.5625) and spacebar (x=-0.2725) is around nx=-0.375
            let gap_col = (((-0.375 + 1.0) * 0.5) * px as f32).floor() as usize;
            let left_gap = row_alphas[gap_col];
            let right_gap = row_alphas[px - 1 - gap_col];
            assert_eq!(left_gap, right_gap);
            assert!(
                left_gap <= 96,
                "Keyboard left/right spacebar gaps must stay open at {px}px, got {left_gap}: {row_alphas:?}"
            );

            // Midline row between top and bottom key rows (ny = 0.0) must be clear inside the frame
            let mid_row = px / 2;
            let mid_center = alpha_at(&rgba, px, px / 2, mid_row);
            assert!(
                mid_center <= 64,
                "Keyboard row divider gap must stay open at {px}px, got {mid_center}"
            );
        }
    }
}
