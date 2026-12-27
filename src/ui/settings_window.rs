use batterydock_core::DeviceBattery;
use crate::config::{AppConfig, DockPositionMode};
use crate::notifications::audio;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Devices,
    Settings,
}

const SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Debug, Default)]
struct SaveScheduler {
    immediate: bool,
    pending_since: Option<std::time::Instant>,
}

impl SaveScheduler {
    fn request_immediate(&mut self) {
        self.immediate = true;
    }

    fn request_debounced(&mut self, now: std::time::Instant) {
        self.pending_since = Some(now);
    }

    fn has_unsaved_changes(&self) -> bool {
        self.immediate || self.pending_since.is_some()
    }

    fn should_save_now(&self, now: std::time::Instant) -> bool {
        if self.immediate {
            return true;
        }
        self.pending_since
            .is_some_and(|t| now.saturating_duration_since(t) >= SAVE_DEBOUNCE)
    }

    fn mark_saved(&mut self) {
        self.immediate = false;
        self.pending_since = None;
    }

    fn flush_if_due(&mut self, config: &AppConfig, now: std::time::Instant) {
        if self.should_save_now(now) {
            config.save();
            self.mark_saved();
        }
    }

    fn flush_all(&mut self, config: &AppConfig) {
        if self.has_unsaved_changes() {
            config.save();
            self.mark_saved();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SettingsPalette {
    is_light: bool,
    bg: egui::Color32,
    card_bg: egui::Color32,
    card_border: egui::Color32,
    divider: egui::Color32,
    text_primary: egui::Color32,
    text_muted: egui::Color32,
    icon_fg: egui::Color32,
    icon_muted: egui::Color32,
    btn_bg: egui::Color32,
    btn_hover_bg: egui::Color32,
    reorder_bg: egui::Color32,
    reorder_hover_bg: egui::Color32,
    reorder_disabled_fg: egui::Color32,
    chart_bg: egui::Color32,
    chart_border: egui::Color32,
    chart_midline: egui::Color32,
    hotkey_btn_bg: egui::Color32,
    charging_text: egui::Color32,
    asleep_text: egui::Color32,
    active_text: egui::Color32,
    ok_text: egui::Color32,
    err_text: egui::Color32,
}

impl SettingsPalette {
    fn from_light(is_light: bool) -> Self {
        if is_light {
            Self {
                is_light: true,
                bg: egui::Color32::from_rgb(243, 244, 248),
                card_bg: egui::Color32::from_rgb(255, 255, 255),
                card_border: egui::Color32::from_black_alpha(26),
                divider: egui::Color32::from_black_alpha(20),
                text_primary: egui::Color32::from_rgb(17, 24, 39),
                text_muted: egui::Color32::from_rgb(100, 116, 139),
                icon_fg: egui::Color32::from_rgb(31, 41, 55),
                icon_muted: egui::Color32::from_black_alpha(120),
                btn_bg: egui::Color32::from_black_alpha(14),
                btn_hover_bg: egui::Color32::from_black_alpha(26),
                reorder_bg: egui::Color32::from_black_alpha(10),
                reorder_hover_bg: egui::Color32::from_black_alpha(24),
                reorder_disabled_fg: egui::Color32::from_black_alpha(45),
                chart_bg: egui::Color32::from_rgb(248, 250, 252),
                chart_border: egui::Color32::from_black_alpha(20),
                chart_midline: egui::Color32::from_black_alpha(18),
                hotkey_btn_bg: egui::Color32::from_rgb(226, 232, 240),
                charging_text: egui::Color32::from_rgb(2, 132, 199),
                asleep_text: egui::Color32::from_rgb(126, 34, 206),
                active_text: egui::Color32::from_rgb(22, 163, 74),
                ok_text: egui::Color32::from_rgb(22, 163, 74),
                err_text: egui::Color32::from_rgb(220, 38, 38),
            }
        } else {
            Self {
                is_light: false,
                bg: egui::Color32::from_rgb(18, 20, 24),
                card_bg: egui::Color32::from_rgb(26, 28, 34),
                card_border: egui::Color32::from_white_alpha(22),
                divider: egui::Color32::from_white_alpha(18),
                text_primary: egui::Color32::from_white_alpha(230),
                text_muted: egui::Color32::from_white_alpha(140),
                icon_fg: egui::Color32::from_white_alpha(215),
                icon_muted: egui::Color32::from_white_alpha(120),
                btn_bg: egui::Color32::from_white_alpha(14),
                btn_hover_bg: egui::Color32::from_white_alpha(26),
                reorder_bg: egui::Color32::from_white_alpha(10),
                reorder_hover_bg: egui::Color32::from_white_alpha(28),
                reorder_disabled_fg: egui::Color32::from_white_alpha(45),
                chart_bg: egui::Color32::from_rgb(18, 20, 25),
                chart_border: egui::Color32::from_white_alpha(15),
                chart_midline: egui::Color32::from_white_alpha(12),
                hotkey_btn_bg: egui::Color32::from_rgb(38, 42, 52),
                charging_text: egui::Color32::from_rgb(56, 189, 248),
                asleep_text: egui::Color32::from_rgb(192, 132, 252),
                active_text: egui::Color32::from_rgb(74, 222, 128),
                ok_text: egui::Color32::from_rgb(34, 197, 94),
                err_text: egui::Color32::from_rgb(239, 68, 68),
            }
        }
    }
}

pub struct SettingsWindow;

impl SettingsWindow {
    fn paint_header_icon_button(
        ui: &mut egui::Ui,
        active: bool,
        palette: SettingsPalette,
        paint_fn: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
    ) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(28.0, 28.0), egui::Sense::click());
        let bg = if active {
            egui::Color32::from_rgb(37, 99, 235)
        } else if resp.hovered() {
            palette.btn_hover_bg
        } else {
            palette.btn_bg
        };
        let fg = if active {
            egui::Color32::WHITE
        } else if resp.hovered() {
            palette.text_primary
        } else {
            palette.icon_fg
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(7), bg);
        let icon_rect = egui::Rect::from_center_size(rect.center(), egui::Vec2::new(16.0, 16.0));
        paint_fn(ui.painter(), icon_rect, fg);
        resp
    }

    fn paint_reorder_button(
        ui: &mut egui::Ui,
        up: bool,
        enabled: bool,
        palette: SettingsPalette,
    ) -> egui::Response {
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(20.0, 20.0), sense);
        let bg = if enabled && resp.hovered() {
            palette.reorder_hover_bg
        } else {
            palette.reorder_bg
        };
        let fg = if !enabled {
            palette.reorder_disabled_fg
        } else if resp.hovered() {
            palette.text_primary
        } else {
            palette.icon_fg
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(5), bg);
        let c = rect.center();
        let pts = if up {
            vec![
                egui::Pos2::new(c.x - 4.0, c.y + 2.0),
                egui::Pos2::new(c.x, c.y - 2.5),
                egui::Pos2::new(c.x + 4.0, c.y + 2.0),
            ]
        } else {
            vec![
                egui::Pos2::new(c.x - 4.0, c.y - 2.0),
                egui::Pos2::new(c.x, c.y + 2.5),
                egui::Pos2::new(c.x + 4.0, c.y - 2.0),
            ]
        };
        ui.painter()
            .add(egui::Shape::line(pts, egui::Stroke::new(1.5_f32, fg)));
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_battery_sparkline(
        ui: &mut egui::Ui,
        points: &[batterydock_core::BatteryPoint],
        current_pct: u8,
        is_charging: bool,
        low_thresh: u8,
        crit_thresh: u8,
        lang: crate::i18n::Language,
        palette: SettingsPalette,
    ) {
        let accent = crate::ui::icons::DevicePainter::battery_level_color(
            current_pct,
            is_charging,
            low_thresh,
            crit_thresh,
            palette.is_light,
        );
        let fill_alpha = if palette.is_light { 38 } else { 30 };
        let fill_col =
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), fill_alpha);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(lang.battery_history_label())
                    .size(10.5)
                    .weak(),
            );
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if points.len() >= 2 {
                        let min_p = points.iter().map(|p| p.percentage).min().unwrap_or(current_pct);
                        let max_p = points.iter().map(|p| p.percentage).max().unwrap_or(current_pct);
                        ui.label(
                            egui::RichText::new(format!("Min {}% • Max {}%", min_p, max_p))
                                .size(10.0)
                                .weak(),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(lang.battery_history_collecting())
                                .size(10.0)
                                .weak(),
                        );
                    }
                },
            );
        });

        ui.add_space(2.0);
        let chart_w = ui.available_width().max(120.0);
        let chart_h = 36.0;
        let (rect, _) =
            ui.allocate_exact_size(egui::Vec2::new(chart_w, chart_h), egui::Sense::hover());

        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius::same(6), palette.chart_bg);
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(1.0_f32, palette.chart_border),
            egui::StrokeKind::Inside,
        );

        let pad_x = 6.0;
        let pad_y = 5.0;
        let inner = rect.shrink2(egui::Vec2::new(pad_x, pad_y));
        if inner.width() <= 2.0 || inner.height() <= 2.0 {
            return;
        }

        // Subtle 50% faint midline
        let mid_y = inner.center().y;
        painter.line_segment(
            [
                egui::Pos2::new(inner.min.x, mid_y),
                egui::Pos2::new(inner.max.x, mid_y),
            ],
            egui::Stroke::new(1.0_f32, palette.chart_midline),
        );

        let pct_to_y = |pct: u8| -> f32 {
            let frac = (pct.min(100) as f32) / 100.0;
            inner.max.y - frac * inner.height()
        };

        let mut coords: Vec<egui::Pos2> = Vec::new();
        if points.len() >= 2 {
            let t0 = points.first().unwrap().timestamp_secs;
            let t1 = points.last().unwrap().timestamp_secs;
            let span = t1.saturating_sub(t0);
            let last_idx = (points.len() - 1) as f32;
            for (i, pt) in points.iter().enumerate() {
                let x_frac = if span > 0 {
                    (pt.timestamp_secs.saturating_sub(t0) as f32) / (span as f32)
                } else {
                    (i as f32) / last_idx
                };
                let x = inner.min.x + x_frac * inner.width();
                let y = pct_to_y(pt.percentage);
                coords.push(egui::Pos2::new(x, y));
            }
        } else {
            let y = pct_to_y(current_pct);
            coords.push(egui::Pos2::new(inner.min.x, y));
            coords.push(egui::Pos2::new(inner.max.x, y));
        }

        // Soft area fill under curve using convex trapezoid slices
        for win in coords.windows(2) {
            let p0 = win[0];
            let p1 = win[1];
            if (p1.x - p0.x).abs() > 0.1 {
                let poly = vec![
                    egui::Pos2::new(p0.x, inner.max.y),
                    p0,
                    p1,
                    egui::Pos2::new(p1.x, inner.max.y),
                ];
                painter.add(egui::Shape::convex_polygon(
                    poly,
                    fill_col,
                    egui::Stroke::NONE,
                ));
            }
        }

        // Crisp trend line
        painter.add(egui::Shape::line(
            coords.clone(),
            egui::Stroke::new(1.8_f32, accent),
        ));

        // Glowing endpoint dot
        if let Some(&last) = coords.last() {
            painter.circle_filled(last, 4.0, fill_col);
            painter.circle_filled(last, 2.3, accent);
        }
    }

    pub fn render_header(
        ui: &mut egui::Ui,
        active_tab: &mut SettingsTab,
        config: &AppConfig,
        devices: &[DeviceBattery],
    ) -> bool {
        let mut should_refresh = false;
        let lang = config.language;
        let palette = SettingsPalette::from_light(config.is_effective_light_theme());

        // Sleek Windows 11 Fluent Header
        ui.horizontal(|ui| {
            ui.heading("BatteryDock");
            ui.add_space(4.0);
            let ver_label = egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                .size(11.0)
                .color(palette.text_muted);
            ui.label(ver_label);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let settings_active = *active_tab == SettingsTab::Settings;
                let settings_tip = if settings_active {
                    lang.tab_devices()
                } else {
                    lang.context_menu_settings()
                };
                if Self::paint_header_icon_button(
                    ui,
                    settings_active,
                    palette,
                    |painter, rect, color| {
                        crate::ui::icons::DevicePainter::paint_settings_gear(painter, rect, color);
                    },
                )
                .on_hover_text(settings_tip)
                .clicked()
                {
                    *active_tab = if settings_active {
                        SettingsTab::Devices
                    } else {
                        SettingsTab::Settings
                    };
                }

                ui.add_space(4.0);

                if Self::paint_header_icon_button(ui, false, palette, |painter, rect, color| {
                    crate::ui::icons::DevicePainter::paint_refresh_icon(painter, rect, color);
                })
                .on_hover_text(lang.refresh_now_button())
                .clicked()
                {
                    should_refresh = true;
                }
            });
        });

        // Subtitle status badge with painted vector dot
        ui.horizontal(|ui| {
            let (raw_status_color, status_text) = Self::compute_header_status(devices, config);
            let status_color = if palette.is_light {
                match raw_status_color {
                    c if c == egui::Color32::from_rgb(148, 163, 184) => {
                        egui::Color32::from_rgb(100, 116, 139)
                    }
                    c if c == egui::Color32::from_rgb(34, 197, 94) => {
                        egui::Color32::from_rgb(22, 163, 74)
                    }
                    c if c == egui::Color32::from_rgb(132, 204, 22) => {
                        egui::Color32::from_rgb(101, 163, 13)
                    }
                    c if c == egui::Color32::from_rgb(245, 158, 11) => {
                        egui::Color32::from_rgb(217, 119, 6)
                    }
                    c if c == egui::Color32::from_rgb(239, 68, 68) => {
                        egui::Color32::from_rgb(220, 38, 38)
                    }
                    c => c,
                }
            } else {
                raw_status_color
            };

            let (dot_rect, _) =
                ui.allocate_exact_size(egui::Vec2::new(8.0, 8.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot_rect.center(), 3.5, status_color);
            ui.label(
                egui::RichText::new(status_text)
                    .size(11.5)
                    .color(status_color),
            );
        });

        should_refresh
    }

    fn compute_header_status(
        devices: &[DeviceBattery],
        config: &AppConfig,
    ) -> (egui::Color32, String) {
        let lang = config.language;
        if devices.is_empty() {
            return (
                egui::Color32::from_rgb(148, 163, 184),
                lang.no_devices_connected().to_string(),
            );
        }

        let mut has_critical = false;
        let mut has_low = false;
        let mut has_lime = false;
        for dev in devices {
            if dev.is_charging {
                continue;
            }
            let (dev_low, dev_crit) = config.get_device_thresholds(&dev.id);
            if dev.percentage <= dev_crit {
                has_critical = true;
                break;
            } else if dev.percentage <= dev_low {
                has_low = true;
            } else if dev.percentage <= 50 {
                has_lime = true;
            }
        }

        if has_critical {
            (
                egui::Color32::from_rgb(239, 68, 68),
                lang.status_needs_charge(devices.len()),
            )
        } else if has_low {
            (
                egui::Color32::from_rgb(245, 158, 11),
                lang.status_needs_charge(devices.len()),
            )
        } else if has_lime {
            (
                egui::Color32::from_rgb(132, 204, 22),
                lang.status_nominal(devices.len()),
            )
        } else {
            (
                egui::Color32::from_rgb(34, 197, 94),
                lang.status_nominal(devices.len()),
            )
        }
    }

    fn render_contents(
        ui: &mut egui::Ui,
        active_tab: &mut SettingsTab,
        config: &mut AppConfig,
        devices: &[DeviceBattery],
        history: &batterydock_core::BatteryHistoryStore,
        save_sched: &mut SaveScheduler,
    ) {
        let lang = config.language;
        let palette = SettingsPalette::from_light(config.is_effective_light_theme());
        let now = std::time::Instant::now();

        let card_frame = egui::Frame::NONE
            .fill(palette.card_bg)
            .corner_radius(10.0)
            .stroke(egui::Stroke::new(1.0_f32, palette.card_border))
            .inner_margin(egui::Margin::same(12));

        // Tab Content
        match active_tab {
            SettingsTab::Devices => {
                if devices.is_empty() {
                    card_frame.show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.add_space(16.0);
                            let (icon_rect, _) = ui.allocate_exact_size(
                                egui::Vec2::new(28.0, 28.0),
                                egui::Sense::hover(),
                            );
                            crate::ui::icons::DevicePainter::paint_device_icon(
                                ui.painter(),
                                icon_rect,
                                batterydock_core::DeviceType::Unknown,
                                palette.icon_muted,
                            );
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(lang.no_devices_detected_label())
                                    .size(13.0)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(lang.no_devices_connect_hint())
                                    .size(11.5)
                                    .weak(),
                            );
                            ui.add_space(14.0);
                        });
                    });
                } else {
                    let mut sorted_devices: Vec<&DeviceBattery> = devices.iter().collect();
                    sorted_devices.sort_by_key(|d| config.device_sort_key(&d.id));
                    let current_ids: Vec<String> =
                        sorted_devices.iter().map(|d| d.id.clone()).collect();
                    let total_devs = sorted_devices.len();
                    let mut pending_move: Option<(String, isize)> = None;

                    for (idx, dev) in sorted_devices.iter().enumerate() {
                        ui.push_id(&dev.id, |ui| {
                            card_frame.show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::new(18.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    crate::ui::icons::DevicePainter::paint_device_icon(
                                        ui.painter(),
                                        icon_rect,
                                        dev.device_type,
                                        palette.icon_fg,
                                    );
                                    ui.add_space(6.0);

                                    let display_name =
                                        config.get_device_display_name(&dev.id, &dev.name);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(display_name)
                                                .size(13.5)
                                                .strong(),
                                        );
                                        ui.label(
                                            egui::RichText::new(dev.source.display_name())
                                                .size(11.0)
                                                .weak(),
                                        );
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if total_devs > 1 {
                                                let can_down = idx + 1 < total_devs;
                                                let down_resp = Self::paint_reorder_button(
                                                    ui,
                                                    false,
                                                    can_down,
                                                    palette,
                                                )
                                                .on_hover_text(lang.move_device_down_tooltip());
                                                if can_down && down_resp.clicked() {
                                                    pending_move = Some((dev.id.clone(), 1));
                                                }

                                                let can_up = idx > 0;
                                                let up_resp = Self::paint_reorder_button(
                                                    ui,
                                                    true,
                                                    can_up,
                                                    palette,
                                                )
                                                .on_hover_text(lang.move_device_up_tooltip());
                                                if can_up && up_resp.clicked() {
                                                    pending_move = Some((dev.id.clone(), -1));
                                                }
                                                ui.add_space(4.0);
                                            }

                                            let (dev_low, dev_crit) =
                                                config.get_device_thresholds(&dev.id);
                                            let color =
                                                crate::ui::icons::DevicePainter::battery_level_color(
                                                    dev.percentage,
                                                    dev.is_charging,
                                                    dev_low,
                                                    dev_crit,
                                                    palette.is_light,
                                                );

                                            let label = if dev.is_charging {
                                                format!(
                                                    "{}%{}",
                                                    dev.percentage,
                                                    lang.charging_suffix()
                                                )
                                            } else {
                                                format!("{}%", dev.percentage)
                                            };
                                            ui.label(
                                                egui::RichText::new(label)
                                                    .color(color)
                                                    .strong()
                                                    .size(14.0),
                                            );

                                            if dev.is_charging {
                                                let (bolt_rect, _) = ui.allocate_exact_size(
                                                    egui::Vec2::new(11.0, 14.0),
                                                    egui::Sense::hover(),
                                                );
                                                crate::ui::icons::DevicePainter::paint_charging_icon(
                                                    ui.painter(),
                                                    bolt_rect,
                                                    1.0,
                                                );
                                            }
                                        },
                                    );
                                });

                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                // Status and Autonomy Telemetry
                                ui.horizontal(|ui| {
                                    let (st_txt, st_col) = if dev.is_charging {
                                        (lang.status_charging(), palette.charging_text)
                                    } else if dev.is_asleep {
                                        (lang.status_asleep(), palette.asleep_text)
                                    } else {
                                        (lang.status_active(), palette.active_text)
                                    };

                                    ui.label(
                                        egui::RichText::new(st_txt)
                                            .color(st_col)
                                            .strong()
                                            .size(11.5),
                                    );

                                    if let Some(mins) = dev.estimated_minutes_left {
                                        let time_str = lang.format_time_left(mins, dev.is_charging);
                                        ui.label(
                                            egui::RichText::new(format!("• {time_str}"))
                                                .size(11.5)
                                                .weak(),
                                        );
                                    }
                                });

                                ui.add_space(6.0);
                                let (dev_low, dev_crit) = config.get_device_thresholds(&dev.id);
                                Self::paint_battery_sparkline(
                                    ui,
                                    history.points_for(&dev.id),
                                    dev.percentage,
                                    dev.is_charging,
                                    dev_low,
                                    dev_crit,
                                    lang,
                                    palette,
                                );

                                ui.add_space(6.0);

                                // Collapsible Per-Device Customization
                                let dev_cfg =
                                    config.device_configs.entry(dev.id.clone()).or_default();
                                egui::CollapsingHeader::new(lang.heading_per_device_settings())
                                    .id_salt(("per_device_settings", &dev.id))
                                    .show(ui, |ui| {
                                        ui.add_space(2.0);
                                        // Nickname edit (debounced save, immediate on blur)
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(lang.nickname_label())
                                                    .size(11.5),
                                            );
                                            let mut name_buf =
                                                dev_cfg.custom_name.clone().unwrap_or_default();
                                            let name_resp =
                                                ui.text_edit_singleline(&mut name_buf);
                                            if name_resp.changed() {
                                                dev_cfg.custom_name = if name_buf.trim().is_empty()
                                                {
                                                    None
                                                } else {
                                                    Some(name_buf)
                                                };
                                                save_sched.request_debounced(now);
                                            }
                                            if name_resp.lost_focus()
                                                && save_sched.has_unsaved_changes()
                                            {
                                                save_sched.request_immediate();
                                            }
                                        });

                                        // Custom low alert threshold slider
                                        ui.horizontal(|ui| {
                                            let mut use_custom = dev_cfg.low_threshold.is_some();
                                            if ui
                                                .checkbox(
                                                    &mut use_custom,
                                                    lang.label_custom_low_alert(),
                                                )
                                                .changed()
                                            {
                                                if use_custom {
                                                    dev_cfg.low_threshold =
                                                        Some(config.low_battery_threshold);
                                                } else {
                                                    dev_cfg.low_threshold = None;
                                                }
                                                if let Some(ref mut c) = dev_cfg.critical_threshold
                                                {
                                                    let eff_low = dev_cfg
                                                        .low_threshold
                                                        .unwrap_or(config.low_battery_threshold);
                                                    *c = (*c).min(eff_low);
                                                }
                                                save_sched.request_immediate();
                                            }
                                            if let Some(ref mut low_thresh) = dev_cfg.low_threshold
                                            {
                                                let slider_resp = ui.add(
                                                    egui::Slider::new(low_thresh, 5..=50)
                                                        .suffix("%"),
                                                );
                                                if slider_resp.changed() {
                                                    if let Some(ref mut c) =
                                                        dev_cfg.critical_threshold
                                                    {
                                                        *c = (*c).min(*low_thresh);
                                                    }
                                                    save_sched.request_debounced(now);
                                                }
                                                if slider_resp.drag_stopped()
                                                    || slider_resp.lost_focus()
                                                    || slider_resp.clicked()
                                                {
                                                    save_sched.request_immediate();
                                                }
                                            }
                                        });

                                        // Custom critical alert threshold slider (clamped <= low)
                                        let effective_low = dev_cfg
                                            .low_threshold
                                            .unwrap_or(config.low_battery_threshold);
                                        ui.horizontal(|ui| {
                                            let mut use_custom_crit =
                                                dev_cfg.critical_threshold.is_some();
                                            if ui
                                                .checkbox(
                                                    &mut use_custom_crit,
                                                    lang.label_custom_critical_alert(),
                                                )
                                                .changed()
                                            {
                                                if use_custom_crit {
                                                    dev_cfg.critical_threshold = Some(
                                                        config
                                                            .critical_battery_threshold
                                                            .min(effective_low),
                                                    );
                                                } else {
                                                    dev_cfg.critical_threshold = None;
                                                }
                                                save_sched.request_immediate();
                                            }
                                            if let Some(ref mut crit_thresh) =
                                                dev_cfg.critical_threshold
                                            {
                                                let max_crit = effective_low.max(1);
                                                let slider_resp = ui.add(
                                                    egui::Slider::new(crit_thresh, 1..=max_crit)
                                                        .suffix("%"),
                                                );
                                                if slider_resp.changed() {
                                                    *crit_thresh =
                                                        (*crit_thresh).min(effective_low);
                                                    save_sched.request_debounced(now);
                                                }
                                                if slider_resp.drag_stopped()
                                                    || slider_resp.lost_focus()
                                                    || slider_resp.clicked()
                                                {
                                                    save_sched.request_immediate();
                                                }
                                            }
                                        });

                                        // Mute & Hide toggles
                                        ui.horizontal(|ui| {
                                            if ui
                                                .checkbox(
                                                    &mut dev_cfg.mute_alerts,
                                                    lang.label_mute_alerts(),
                                                )
                                                .changed()
                                            {
                                                save_sched.request_immediate();
                                            }
                                            if ui
                                                .checkbox(
                                                    &mut dev_cfg.hidden,
                                                    lang.label_hide_from_dock(),
                                                )
                                                .changed()
                                            {
                                                save_sched.request_immediate();
                                            }
                                        });
                                    });
                            });
                            ui.add_space(4.0);
                        });
                    }
                    if let Some((dev_id, delta)) = pending_move {
                        if config.move_device_order(&current_ids, &dev_id, delta) {
                            save_sched.request_immediate();
                        }
                    }
                }

                let hidden_count = config.device_configs.values().filter(|c| c.hidden).count();
                if hidden_count > 0 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}: {}",
                                lang.hidden_devices_label(),
                                hidden_count
                            ))
                            .size(11.5)
                            .weak(),
                        );
                        if ui.button(lang.show_all_hidden_devices_button()).clicked() {
                            for dev_cfg in config.device_configs.values_mut() {
                                dev_cfg.hidden = false;
                            }
                            save_sched.request_immediate();
                        }
                    });
                }
            }
            SettingsTab::Settings => {
                ui.horizontal(|ui| {
                    let back_btn = egui::Button::new(
                        egui::RichText::new(format!("← {}", lang.tab_devices()))
                            .size(11.5)
                            .color(palette.text_primary),
                    )
                    .fill(palette.btn_bg)
                    .corner_radius(6.0);
                    if ui.add(back_btn).clicked() {
                        *active_tab = SettingsTab::Devices;
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(lang.context_menu_settings())
                            .size(14.0)
                            .strong(),
                    );
                });
                ui.add_space(8.0);

                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_notifications())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(lang.heading_alert_thresholds())
                            .size(11.5)
                            .weak(),
                    );
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        ui.label(lang.low_battery_warning());
                        let mut low = config.low_battery_threshold;
                        let slider_resp =
                            ui.add(egui::Slider::new(&mut low, 5..=40).suffix("%"));
                        if slider_resp.changed() {
                            config.low_battery_threshold = low;
                            if config.critical_battery_threshold > config.low_battery_threshold {
                                config.critical_battery_threshold = config.low_battery_threshold;
                            }
                            save_sched.request_debounced(now);
                        }
                        if slider_resp.drag_stopped()
                            || slider_resp.lost_focus()
                            || slider_resp.clicked()
                        {
                            save_sched.request_immediate();
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label(lang.critical_battery_warning());
                        let mut crit = config.critical_battery_threshold;
                        let slider_resp =
                            ui.add(egui::Slider::new(&mut crit, 1..=15).suffix("%"));
                        if slider_resp.changed() {
                            config.critical_battery_threshold =
                                crit.min(config.low_battery_threshold);
                            save_sched.request_debounced(now);
                        }
                        if slider_resp.drag_stopped()
                            || slider_resp.lost_focus()
                            || slider_resp.clicked()
                        {
                            save_sched.request_immediate();
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let mut audio_on = config.audio_alert_enabled;
                    if ui
                        .checkbox(&mut audio_on, lang.play_chime_checkbox())
                        .changed()
                    {
                        config.audio_alert_enabled = audio_on;
                        save_sched.request_immediate();
                    }

                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        if ui.button(lang.test_chime_button()).clicked() {
                            audio::play_gentle_chime();
                        }
                    });

                    ui.add_space(4.0);

                    let mut visual_on = config.visual_alert_enabled;
                    if ui
                        .checkbox(&mut visual_on, lang.desktop_notifications_checkbox())
                        .changed()
                    {
                        config.visual_alert_enabled = visual_on;
                        save_sched.request_immediate();
                    }

                    ui.add_space(4.0);

                    let mut full_chg = config.full_charge_alert_enabled;
                    if ui
                        .checkbox(&mut full_chg, lang.full_charge_alert_checkbox())
                        .changed()
                    {
                        config.full_charge_alert_enabled = full_chg;
                        save_sched.request_immediate();
                    }
                });

                ui.add_space(8.0);

                // Theme Selection
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_theme())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(6.0);

                    let current_theme = config.theme_mode;
                    ui.radio_value(
                        &mut config.theme_mode,
                        crate::config::ThemeMode::LiquidGlass,
                        lang.theme_liquid_glass(),
                    );
                    ui.radio_value(
                        &mut config.theme_mode,
                        crate::config::ThemeMode::Dark,
                        lang.theme_dark(),
                    );
                    ui.radio_value(
                        &mut config.theme_mode,
                        crate::config::ThemeMode::Light,
                        lang.theme_light(),
                    );
                    ui.radio_value(
                        &mut config.theme_mode,
                        crate::config::ThemeMode::System,
                        lang.theme_system(),
                    );

                    if config.theme_mode != current_theme {
                        save_sched.request_immediate();
                    }
                });

                ui.add_space(8.0);

                // Dock Appearance & Layout
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_dock_appearance())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(6.0);

                    let mut show_pct = config.show_percentage_text;
                    if ui
                        .checkbox(&mut show_pct, lang.show_percentage_checkbox())
                        .changed()
                    {
                        config.show_percentage_text = show_pct;
                        save_sched.request_immediate();
                    }
                });

                ui.add_space(8.0);

                // Dock Placement
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_dock_placement())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(6.0);

                    #[cfg(target_os = "macos")]
                    {
                        if ui
                            .checkbox(
                                &mut config.show_floating_pill_macos,
                                lang.macos_floating_pill_checkbox(),
                            )
                            .changed()
                        {
                            save_sched.request_immediate();
                        }
                        ui.add_space(6.0);
                    }

                    #[cfg(target_os = "macos")]
                    let pill_controls_enabled = config.show_floating_pill_macos;
                    #[cfg(not(target_os = "macos"))]
                    let pill_controls_enabled = true;

                    ui.add_enabled_ui(pill_controls_enabled, |ui| {
                        let current_mode = config.position_mode;
                        ui.radio_value(
                            &mut config.position_mode,
                            DockPositionMode::TaskbarLeftOfTray,
                            lang.placement_tray_clock(),
                        );
                        ui.radio_value(
                            &mut config.position_mode,
                            DockPositionMode::TaskbarRight,
                            lang.placement_far_right(),
                        );
                        ui.radio_value(
                            &mut config.position_mode,
                            DockPositionMode::TaskbarLeft,
                            lang.placement_left_side(),
                        );
                        ui.radio_value(
                            &mut config.position_mode,
                            DockPositionMode::Custom,
                            lang.placement_custom(),
                        );

                        if config.position_mode != current_mode {
                            save_sched.request_immediate();
                        }

                        ui.add_space(6.0);
                        if ui
                            .checkbox(
                                &mut config.show_on_all_monitors,
                                lang.placement_all_monitors_checkbox(),
                            )
                            .changed()
                        {
                            save_sched.request_immediate();
                        }
                        if ui
                            .checkbox(
                                &mut config.auto_compact_when_crowded,
                                lang.auto_compact_overlap_checkbox(),
                            )
                            .changed()
                        {
                            save_sched.request_immediate();
                        }

                        ui.add_space(4.0);
                        if ui.button(lang.reset_position_button()).clicked() {
                            config.position_mode = DockPositionMode::TaskbarLeftOfTray;
                            config.custom_pos_x = 0.0;
                            config.custom_pos_y = 0.0;
                            save_sched.request_immediate();
                        }
                    });
                });

                ui.add_space(8.0);

                // Gaming & Fullscreen HUD Overlay
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_game_overlay())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(lang.game_overlay_hint())
                            .size(11.0)
                            .weak(),
                    );
                    ui.add_space(6.0);

                    let mut game_on = config.game_overlay_enabled;
                    if ui
                        .checkbox(&mut game_on, lang.game_overlay_enable_checkbox())
                        .changed()
                    {
                        config.game_overlay_enabled = game_on;
                        save_sched.request_immediate();
                    }

                    ui.add_space(4.0);

                    let mut hk_on = config.game_overlay_hotkey_enabled;
                    if ui
                        .checkbox(&mut hk_on, lang.game_overlay_hotkey_checkbox())
                        .changed()
                    {
                        config.game_overlay_hotkey_enabled = hk_on;
                        save_sched.request_immediate();
                    }

                    if config.game_overlay_hotkey_enabled {
                        ui.add_space(4.0);
                        let rec_id = ui.id().with("recording_overlay_hotkey");
                        let mut is_recording =
                            ui.data(|d| d.get_temp::<bool>(rec_id).unwrap_or(false));

                        if is_recording {
                            let mut captured: Option<crate::config::OverlayHotkey> = None;
                            let mut cancelled = false;
                            ui.input(|i| {
                                for ev in &i.events {
                                    if let egui::Event::Key {
                                        key,
                                        pressed: true,
                                        modifiers,
                                        ..
                                    } = ev
                                    {
                                        if *key == egui::Key::Escape {
                                            cancelled = true;
                                            break;
                                        }
                                        if let Some(vk) = egui_key_to_vk(*key) {
                                            let has_mod = modifiers.ctrl
                                                || modifiers.alt
                                                || modifiers.shift;
                                            if has_mod
                                                || crate::config::OverlayHotkey::is_standalone_allowed_vk(vk)
                                            {
                                                captured = Some(crate::config::OverlayHotkey {
                                                    ctrl: modifiers.ctrl,
                                                    alt: modifiers.alt,
                                                    shift: modifiers.shift,
                                                    vk_code: vk,
                                                });
                                                break;
                                            }
                                        }
                                    }
                                }
                            });

                            if let Some(new_hk) = captured {
                                config.game_overlay_hotkey = new_hk;
                                save_sched.request_immediate();
                                is_recording = false;
                                ui.data_mut(|d| d.insert_temp(rec_id, false));
                            } else if cancelled {
                                is_recording = false;
                                ui.data_mut(|d| d.insert_temp(rec_id, false));
                            }
                        }

                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            ui.label(
                                egui::RichText::new(lang.game_overlay_hotkey_label())
                                    .size(12.0)
                                    .strong(),
                            );

                            let btn_text = if is_recording {
                                lang.game_overlay_hotkey_recording().to_string()
                            } else {
                                config.game_overlay_hotkey.display_string()
                            };
                            let (btn_fill, btn_fg) = if is_recording {
                                (egui::Color32::from_rgb(37, 99, 235), egui::Color32::WHITE)
                            } else {
                                (palette.hotkey_btn_bg, palette.text_primary)
                            };
                            let hk_btn = egui::Button::new(
                                egui::RichText::new(btn_text)
                                    .color(btn_fg)
                                    .strong()
                                    .size(11.5),
                            )
                            .fill(btn_fill)
                            .corner_radius(6.0);

                            if ui.add(hk_btn).clicked() {
                                let next = !is_recording;
                                ui.data_mut(|d| d.insert_temp(rec_id, next));
                            }

                            let def_hk = crate::config::OverlayHotkey::default();
                            if config.game_overlay_hotkey != def_hk
                                && !is_recording
                                && ui.button(lang.game_overlay_hotkey_reset()).clicked()
                            {
                                config.game_overlay_hotkey = def_hk;
                                save_sched.request_immediate();
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            ui.label(
                                egui::RichText::new(lang.game_overlay_hotkey_hint())
                                    .size(10.5)
                                    .weak(),
                            );
                        });
                    }

                    if config.game_overlay_enabled || config.game_overlay_hotkey_enabled {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        ui.label(
                            egui::RichText::new(lang.game_overlay_position_label())
                                .strong()
                                .size(12.0),
                        );
                        ui.add_space(4.0);

                        let mut corner = config.game_overlay_corner;
                        egui::ComboBox::from_id_salt("game_overlay_corner_combo")
                            .selected_text(match corner {
                                crate::config::OverlayCorner::TopLeft => lang.overlay_corner_top_left(),
                                crate::config::OverlayCorner::TopRight => lang.overlay_corner_top_right(),
                                crate::config::OverlayCorner::BottomLeft => lang.overlay_corner_bottom_left(),
                                crate::config::OverlayCorner::BottomRight => lang.overlay_corner_bottom_right(),
                                crate::config::OverlayCorner::Custom => lang.overlay_corner_custom(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut corner,
                                    crate::config::OverlayCorner::TopRight,
                                    lang.overlay_corner_top_right(),
                                );
                                ui.selectable_value(
                                    &mut corner,
                                    crate::config::OverlayCorner::TopLeft,
                                    lang.overlay_corner_top_left(),
                                );
                                ui.selectable_value(
                                    &mut corner,
                                    crate::config::OverlayCorner::BottomRight,
                                    lang.overlay_corner_bottom_right(),
                                );
                                ui.selectable_value(
                                    &mut corner,
                                    crate::config::OverlayCorner::BottomLeft,
                                    lang.overlay_corner_bottom_left(),
                                );
                                ui.selectable_value(
                                    &mut corner,
                                    crate::config::OverlayCorner::Custom,
                                    lang.overlay_corner_custom(),
                                );
                            });

                        if corner != config.game_overlay_corner {
                            config.game_overlay_corner = corner;
                            save_sched.request_immediate();
                        }

                        ui.add_space(4.0);

                        if config.game_overlay_corner == crate::config::OverlayCorner::Custom {
                            ui.horizontal(|ui| {
                                ui.label(lang.overlay_custom_x_label());
                                let mut x_pct = config.game_overlay_custom_x_pct;
                                let slider_resp =
                                    ui.add(egui::Slider::new(&mut x_pct, 0.0..=100.0).suffix("%"));
                                if slider_resp.changed() {
                                    config.game_overlay_custom_x_pct = x_pct;
                                    save_sched.request_debounced(now);
                                }
                                if slider_resp.drag_stopped()
                                    || slider_resp.lost_focus()
                                    || slider_resp.clicked()
                                {
                                    save_sched.request_immediate();
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(lang.overlay_custom_y_label());
                                let mut y_pct = config.game_overlay_custom_y_pct;
                                let slider_resp =
                                    ui.add(egui::Slider::new(&mut y_pct, 0.0..=100.0).suffix("%"));
                                if slider_resp.changed() {
                                    config.game_overlay_custom_y_pct = y_pct;
                                    save_sched.request_debounced(now);
                                }
                                if slider_resp.drag_stopped()
                                    || slider_resp.lost_focus()
                                    || slider_resp.clicked()
                                {
                                    save_sched.request_immediate();
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(lang.overlay_margin_label());
                                let mut margin = config.game_overlay_margin;
                                let slider_resp =
                                    ui.add(egui::Slider::new(&mut margin, 0.0..=100.0).suffix("px"));
                                if slider_resp.changed() {
                                    config.game_overlay_margin = margin;
                                    save_sched.request_debounced(now);
                                }
                                if slider_resp.drag_stopped()
                                    || slider_resp.lost_focus()
                                    || slider_resp.clicked()
                                {
                                    save_sched.request_immediate();
                                }
                            });
                        }

                        ui.add_space(4.0);

                        let mut click_through = config.game_overlay_click_through;
                        if ui
                            .checkbox(
                                &mut click_through,
                                lang.game_overlay_click_through_checkbox(),
                            )
                            .changed()
                        {
                            config.game_overlay_click_through = click_through;
                            save_sched.request_immediate();
                        }

                        let mut always_on = config.game_overlay_always_on;
                        if ui
                            .checkbox(&mut always_on, lang.game_overlay_always_on_checkbox())
                            .changed()
                        {
                            config.game_overlay_always_on = always_on;
                            save_sched.request_immediate();
                        }
                    }
                });

                ui.add_space(8.0);

                // Language
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_language())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(6.0);

                    let mut cur_lang = config.language;
                    egui::ComboBox::from_id_salt("settings_language_combobox")
                        .width(260.0)
                        .selected_text(cur_lang.display_name())
                        .show_ui(ui, |ui| {
                            for &option_lang in crate::i18n::Language::ALL {
                                ui.selectable_value(
                                    &mut cur_lang,
                                    option_lang,
                                    option_lang.display_name(),
                                );
                            }
                        });
                    if cur_lang != config.language {
                        config.language = cur_lang;
                        save_sched.request_immediate();
                    }

                    ui.add_space(6.0);
                    let (detected_opt, _) = crate::i18n::Language::detect_system_language_status();
                    let target_sys_lang = detected_opt.unwrap_or(crate::i18n::Language::English);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(lang.detected_system_language_label(detected_opt))
                                .size(11.0)
                                .weak(),
                        );
                        if config.language != target_sys_lang
                            && ui.button(lang.use_system_language_button()).clicked()
                        {
                            config.language = target_sys_lang;
                            save_sched.request_immediate();
                        }
                    });
                });

                ui.add_space(8.0);

                // System & Updates
                card_frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(lang.heading_updates())
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(6.0);

                    let mut start_win = config.start_with_windows;
                    #[cfg(target_os = "macos")]
                    let autostart_label = lang.start_with_macos_checkbox();
                    #[cfg(not(target_os = "macos"))]
                    let autostart_label = lang.start_with_windows_checkbox();
                    if ui
                        .checkbox(&mut start_win, autostart_label)
                        .changed()
                    {
                        config.start_with_windows = start_win;
                        let _ = set_run_at_startup(start_win);
                        save_sched.request_immediate();
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(format!("{}:", lang.poll_interval_label()));
                        let mut poll_secs = config.poll_interval_secs.clamp(2, 60);
                        let slider_resp =
                            ui.add(egui::Slider::new(&mut poll_secs, 2..=60).suffix("s"));
                        if slider_resp.changed() {
                            config.poll_interval_secs = poll_secs;
                            save_sched.request_debounced(now);
                        }
                        if slider_resp.drag_stopped()
                            || slider_resp.lost_focus()
                            || slider_resp.clicked()
                        {
                            save_sched.request_immediate();
                        }
                    });

                    ui.add_space(4.0);

                    let mut auto_up = config.auto_update;
                    if ui
                        .checkbox(&mut auto_up, lang.auto_update_checkbox())
                        .changed()
                    {
                        config.auto_update = auto_up;
                        save_sched.request_immediate();
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button(lang.check_updates_now_button()).clicked() {
                            crate::updater::check_for_updates_async(false);
                        }

                        match crate::updater::get_update_status() {
                            crate::updater::UpdateStatus::Idle => {}
                            crate::updater::UpdateStatus::Checking => {
                                ui.label(egui::RichText::new(lang.checking_github_label()).weak());
                            }
                            crate::updater::UpdateStatus::UpToDate => {
                                ui.label(
                                    egui::RichText::new(lang.up_to_date_label())
                                        .color(palette.ok_text),
                                );
                            }
                            crate::updater::UpdateStatus::UpdateAvailable {
                                version,
                                download_url,
                            } => {
                                ui.label(
                                    egui::RichText::new(lang.new_version_available_label(&version))
                                        .color(palette.charging_text)
                                        .strong(),
                                );
                                if ui.button(lang.install_update_button()).clicked() {
                                    crate::updater::install_update_async(
                                        download_url.clone(),
                                        version.clone(),
                                    );
                                }
                            }
                            crate::updater::UpdateStatus::Downloading { version } => {
                                ui.label(
                                    egui::RichText::new(lang.downloading_label(&version))
                                        .color(palette.charging_text),
                                );
                            }
                            crate::updater::UpdateStatus::Installing { version } => {
                                ui.label(
                                    egui::RichText::new(lang.installing_label(&version))
                                        .color(palette.ok_text)
                                        .strong(),
                                );
                            }
                            crate::updater::UpdateStatus::Failed(err) => {
                                ui.label(
                                    egui::RichText::new(lang.update_failed_label(&err))
                                        .color(palette.err_text)
                                        .weak(),
                                );
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let diag_copied_id = ui.id().with("diag_copied_until");
                    let now_t = ui.input(|i| i.time);
                    let copied_until: f64 =
                        ui.data(|d| d.get_temp::<f64>(diag_copied_id).unwrap_or(0.0));

                    ui.horizontal(|ui| {
                        if ui.button(lang.copy_diagnostics_button()).clicked() {
                            let report =
                                crate::battery_service::build_app_diagnostics_report(devices);
                            ui.ctx().copy_text(report);
                            ui.data_mut(|d| d.insert_temp(diag_copied_id, now_t + 3.0));
                        }
                        if now_t < copied_until {
                            ui.label(
                                egui::RichText::new(lang.diagnostics_copied_label())
                                    .color(palette.ok_text)
                                    .strong()
                                    .size(11.5),
                            );
                        }
                    });
                });
            }
        }
    }
}

fn egui_key_to_vk(key: egui::Key) -> Option<u16> {
    use egui::Key;
    match key {
        Key::A => Some(0x41),
        Key::B => Some(0x42),
        Key::C => Some(0x43),
        Key::D => Some(0x44),
        Key::E => Some(0x45),
        Key::F => Some(0x46),
        Key::G => Some(0x47),
        Key::H => Some(0x48),
        Key::I => Some(0x49),
        Key::J => Some(0x4A),
        Key::K => Some(0x4B),
        Key::L => Some(0x4C),
        Key::M => Some(0x4D),
        Key::N => Some(0x4E),
        Key::O => Some(0x4F),
        Key::P => Some(0x50),
        Key::Q => Some(0x51),
        Key::R => Some(0x52),
        Key::S => Some(0x53),
        Key::T => Some(0x54),
        Key::U => Some(0x55),
        Key::V => Some(0x56),
        Key::W => Some(0x57),
        Key::X => Some(0x58),
        Key::Y => Some(0x59),
        Key::Z => Some(0x5A),
        Key::Num0 => Some(0x30),
        Key::Num1 => Some(0x31),
        Key::Num2 => Some(0x32),
        Key::Num3 => Some(0x33),
        Key::Num4 => Some(0x34),
        Key::Num5 => Some(0x35),
        Key::Num6 => Some(0x36),
        Key::Num7 => Some(0x37),
        Key::Num8 => Some(0x38),
        Key::Num9 => Some(0x39),
        Key::F1 => Some(0x70),
        Key::F2 => Some(0x71),
        Key::F3 => Some(0x72),
        Key::F4 => Some(0x73),
        Key::F5 => Some(0x74),
        Key::F6 => Some(0x75),
        Key::F7 => Some(0x76),
        Key::F8 => Some(0x77),
        Key::F9 => Some(0x78),
        Key::F10 => Some(0x79),
        Key::F11 => Some(0x7A),
        Key::F12 => Some(0x7B),
        Key::Insert => Some(0x2D),
        Key::Home => Some(0x24),
        Key::End => Some(0x23),
        Key::PageUp => Some(0x21),
        Key::PageDown => Some(0x22),
        Key::Backtick => Some(0xC0),
        _ => None,
    }
}

/// Sets or removes autostart at system startup
fn set_run_at_startup(enable: bool) -> Result<(), ()> {
    crate::platform::set_autostart(enable)
}

pub struct SettingsApp {
    config: AppConfig,
    engine: Option<batterydock_core::BatteryEngine>,
    devices: Vec<DeviceBattery>,
    history: batterydock_core::BatteryHistoryStore,
    is_open: bool,
    last_config_reload: std::time::Instant,
    last_history_reload: std::time::Instant,
    last_snapshot_poll: std::time::Instant,
    last_language: crate::i18n::Language,
    last_is_light: Option<bool>,
    save_sched: SaveScheduler,
    active_tab: SettingsTab,
}

fn live_snapshot_max_age_secs(config: &AppConfig) -> u64 {
    config.poll_interval_secs.saturating_mul(3).max(15)
}

impl SettingsApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut config = AppConfig::load();
        let actual_autostart = crate::platform::is_autostart_enabled();
        if config.start_with_windows != actual_autostart {
            config.start_with_windows = actual_autostart;
            config.save();
        }
        let last_language = config.language;
        crate::i18n::configure_egui_fonts(&cc.egui_ctx, last_language, true);
        let max_age = live_snapshot_max_age_secs(&config);
        let (engine, devices) =
            if let Some(shared_devices) = crate::battery_service::load_live_snapshot(max_age) {
                (None, shared_devices)
            } else {
                let fallback = crate::battery_service::start_app_engine(
                    std::time::Duration::from_secs(config.poll_interval_secs),
                    false,
                );
                let devs = fallback
                    .receiver()
                    .recv_timeout(std::time::Duration::from_millis(350))
                    .unwrap_or_default();
                (Some(fallback), devs)
            };
        let history = crate::battery_service::load_app_history();
        let now = std::time::Instant::now();
        Self {
            config,
            engine,
            devices,
            history,
            is_open: true,
            last_config_reload: now,
            last_history_reload: now,
            last_snapshot_poll: now,
            last_language,
            last_is_light: None,
            save_sched: SaveScheduler::default(),
            active_tab: SettingsTab::Devices,
        }
    }

    fn sync_devices(&mut self) {
        if let Some(ref engine) = self.engine {
            while let Ok(updated) = engine.receiver().try_recv() {
                self.devices = updated;
            }
        }

        if self.last_snapshot_poll.elapsed() >= std::time::Duration::from_millis(250) {
            self.last_snapshot_poll = std::time::Instant::now();
            let max_age = live_snapshot_max_age_secs(&self.config);
            if let Some(shared_devices) = crate::battery_service::load_live_snapshot(max_age) {
                self.devices = shared_devices;
                // Main process is healthy and publishing snapshots; release any fallback engine
                self.engine = None;
            } else if self.engine.is_none() {
                // Main process snapshot went stale; start a local fallback polling engine
                let fallback = crate::battery_service::start_app_engine(
                    std::time::Duration::from_secs(self.config.poll_interval_secs),
                    false,
                );
                self.engine = Some(fallback);
            }
        }
    }

    fn trigger_refresh(&self) {
        if let Some(ref engine) = self.engine {
            engine.trigger_refresh();
        } else {
            crate::battery_service::signal_main_refresh();
        }
    }

    fn reload_external_config_if_due(&mut self) {
        if !self.save_sched.has_unsaved_changes() {
            let path = AppConfig::config_path();
            sync_external_config_if_due(&mut self.config, &mut self.last_config_reload, &path);
        }
        if self.last_history_reload.elapsed() >= std::time::Duration::from_secs(5) {
            self.last_history_reload = std::time::Instant::now();
            self.history = crate::battery_service::load_app_history();
        }
    }
}

fn sync_external_config_if_due(
    config: &mut AppConfig,
    last_reload: &mut std::time::Instant,
    path: &std::path::Path,
) -> bool {
    if last_reload.elapsed() >= std::time::Duration::from_millis(250) {
        *last_reload = std::time::Instant::now();
        if let Some(loaded) = AppConfig::try_load_from_path(path) {
            if loaded != *config {
                *config = loaded;
                return true;
            }
        }
    }
    false
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.reload_external_config_if_due();
        self.sync_devices();

        if self.config.language != self.last_language {
            self.last_language = self.config.language;
            crate::i18n::configure_egui_fonts(ctx, self.last_language, true);
        }

        let is_light = self.config.is_effective_light_theme();
        let palette = SettingsPalette::from_light(is_light);
        if self.last_is_light != Some(is_light) {
            self.last_is_light = Some(is_light);
            let mut visuals = if is_light {
                egui::Visuals::light()
            } else {
                egui::Visuals::dark()
            };
            visuals.panel_fill = palette.bg;
            visuals.window_fill = palette.bg;
            ctx.set_visuals(visuals);
        }

        let lang = self.config.language;
        let mut refresh_requested = false;
        egui::TopBottomPanel::top("settings_header")
            .frame(
                egui::Frame::NONE
                    .fill(palette.bg)
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 16,
                        top: 12,
                        bottom: 8,
                    }),
            )
            .show(ctx, |ui| {
                if SettingsWindow::render_header(
                    ui,
                    &mut self.active_tab,
                    &self.config,
                    &self.devices,
                ) {
                    refresh_requested = true;
                }
            });
        if refresh_requested {
            self.trigger_refresh();
        }

        egui::TopBottomPanel::bottom("settings_footer")
            .frame(
                egui::Frame::NONE
                    .fill(palette.bg)
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .stroke(egui::Stroke::new(1.0_f32, palette.divider)),
            )
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(lang.close_settings_button()).clicked() {
                        self.is_open = false;
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.bg)
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 10,
                        top: 4,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::NONE
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 6,
                                top: 2,
                                bottom: 4,
                            })
                            .show(ui, |ui| {
                                SettingsWindow::render_contents(
                                    ui,
                                    &mut self.active_tab,
                                    &mut self.config,
                                    &self.devices,
                                    &self.history,
                                    &mut self.save_sched,
                                );
                            });
                    });
            });

        let now = std::time::Instant::now();
        self.save_sched.flush_if_due(&self.config, now);

        ctx.request_repaint_after(std::time::Duration::from_millis(250));

        if !self.is_open || ctx.input(|i| i.viewport().close_requested()) {
            self.save_sched.flush_all(&self.config);
            std::process::exit(0);
        }
    }
}

pub fn run_standalone_settings() -> eframe::Result<()> {
    let (acquired, _guard) =
        crate::platform::acquire_single_instance("Local\\BatteryDockSettingsMutex");
    if !acquired {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetForegroundWindow, ShowWindow, SW_RESTORE,
            };
            if let Some(hwnd) = crate::platform::find_own_settings_window() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("BatteryDock")
        .with_inner_size([500.0, 580.0])
        .with_min_inner_size([440.0, 480.0])
        .with_decorations(true)
        .with_resizable(true)
        .with_transparent(false);
    if let Some((rgba, width, height)) = crate::platform::load_embedded_icon_rgba() {
        viewport = viewport.with_icon(std::sync::Arc::new(egui::IconData {
            rgba,
            width,
            height,
        }));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "BatteryDock",
        native_options,
        Box::new(|cc| {
            #[cfg(target_os = "macos")]
            crate::platform::macos::configure_macos_app_mode(false);
            Ok(Box::new(SettingsApp::new(cc)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_reloads_external_reset_position_without_overwriting() {
        let dir = std::env::temp_dir().join(format!(
            "batterydock_settings_reload_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.toml");

        // Initial Settings state: Custom dragged position
        let mut settings_cfg = AppConfig {
            position_mode: DockPositionMode::Custom,
            custom_pos_x: 640.0,
            custom_pos_y: 420.0,
            ..AppConfig::default()
        };
        settings_cfg.save_to_path(&path);

        // External dock/tray action clicks "Reset to Taskbar Clock" and writes to disk
        let external_cfg = AppConfig {
            position_mode: DockPositionMode::TaskbarLeftOfTray,
            custom_pos_x: 0.0,
            custom_pos_y: 0.0,
            ..settings_cfg.clone()
        };
        external_cfg.save_to_path(&path);

        // Before 250ms elapsed, sync does not run
        let mut recent = std::time::Instant::now();
        assert!(!sync_external_config_if_due(
            &mut settings_cfg,
            &mut recent,
            &path
        ));
        assert_eq!(settings_cfg.position_mode, DockPositionMode::Custom);

        // Once due (>=250ms), Settings reloads the external reset cleanly
        let mut due = std::time::Instant::now() - std::time::Duration::from_millis(300);
        assert!(sync_external_config_if_due(
            &mut settings_cfg,
            &mut due,
            &path
        ));
        assert_eq!(
            settings_cfg.position_mode,
            DockPositionMode::TaskbarLeftOfTray
        );
        assert_eq!(settings_cfg.custom_pos_x, 0.0);
        assert_eq!(settings_cfg.custom_pos_y, 0.0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn make_dev(id: &str, pct: u8, charging: bool) -> DeviceBattery {
        DeviceBattery::new(
            id,
            id,
            batterydock_core::DeviceType::Keyboard,
            pct,
            charging,
            true,
            batterydock_core::BatterySource::SonixHfdHid,
        )
    }

    #[test]
    fn test_header_status_color_tracks_all_battery_ranges() {
        let cfg = AppConfig {
            low_battery_threshold: 20,
            critical_battery_threshold: 10,
            ..AppConfig::default()
        };

        let (c_empty, _) = SettingsWindow::compute_header_status(&[], &cfg);
        assert_eq!(c_empty, egui::Color32::from_rgb(148, 163, 184));

        let (c_high, _) = SettingsWindow::compute_header_status(&[make_dev("a", 80, false)], &cfg);
        assert_eq!(c_high, egui::Color32::from_rgb(34, 197, 94));

        let (c_lime, _) = SettingsWindow::compute_header_status(
            &[make_dev("a", 80, false), make_dev("b", 45, false)],
            &cfg,
        );
        assert_eq!(c_lime, egui::Color32::from_rgb(132, 204, 22));

        let (c_low, _) = SettingsWindow::compute_header_status(
            &[make_dev("a", 45, false), make_dev("b", 18, false)],
            &cfg,
        );
        assert_eq!(c_low, egui::Color32::from_rgb(245, 158, 11));

        let (c_crit, _) = SettingsWindow::compute_header_status(
            &[make_dev("a", 18, false), make_dev("b", 8, false)],
            &cfg,
        );
        assert_eq!(c_crit, egui::Color32::from_rgb(239, 68, 68));

        // Charging device at low percentage should not drag status color down
        let (c_chg, _) = SettingsWindow::compute_header_status(
            &[make_dev("a", 80, false), make_dev("b", 5, true)],
            &cfg,
        );
        assert_eq!(c_chg, egui::Color32::from_rgb(34, 197, 94));
    }

    #[test]
    fn test_save_scheduler_debounces_and_flushes() {
        let mut sched = SaveScheduler::default();
        let t0 = std::time::Instant::now();
        assert!(!sched.has_unsaved_changes());
        assert!(!sched.should_save_now(t0));

        sched.request_debounced(t0);
        assert!(sched.has_unsaved_changes());
        assert!(!sched.should_save_now(t0 + std::time::Duration::from_millis(100)));
        assert!(sched.should_save_now(t0 + SAVE_DEBOUNCE));

        // Immediate request overrides debounce delay
        sched.mark_saved();
        sched.request_debounced(t0);
        sched.request_immediate();
        assert!(sched.should_save_now(t0));
        sched.mark_saved();
        assert!(!sched.has_unsaved_changes());
    }

    #[test]
    fn test_settings_palette_dark_and_light_contrast() {
        let dark = SettingsPalette::from_light(false);
        let light = SettingsPalette::from_light(true);
        assert!(!dark.is_light);
        assert!(light.is_light);
        assert_ne!(dark.bg, light.bg);
        assert_ne!(dark.card_bg, light.card_bg);
        assert_ne!(dark.text_primary, light.text_primary);
        assert_ne!(dark.chart_bg, light.chart_bg);
    }
}
