use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::fs;
use std::process::Command;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, StrokeDash,
    Transform,
};

use crate::collector::{format_bps, InterfaceData, ProcessNetInfo, ScaleMode, ScaleType, HISTORY_LEN};

pub const TOP_BAR_HEIGHT: f32 = 30.0;
pub const CARD_PAD: f32 = 8.0;
pub const CARD_HEIGHT: f32 = 205.0;
pub const PROCESS_DRAWER_HEIGHT: f32 = 98.0;

pub const MINI_DESKLET_WIDTH: u32 = 270;
pub const MINI_DESKLET_HEIGHT: u32 = 125;

pub fn ideal_window_height(num_graphs: usize, show_processes: bool) -> u32 {
    let n = num_graphs.max(1) as f32;
    let base = TOP_BAR_HEIGHT + CARD_PAD + n * (CARD_HEIGHT + CARD_PAD);
    let extra = if show_processes { PROCESS_DRAWER_HEIGHT } else { 0.0 };
    (base + extra).round() as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    DarkMrtg,
    ClassicLightMrtg,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::DarkMrtg => ThemeMode::ClassicLightMrtg,
            ThemeMode::ClassicLightMrtg => ThemeMode::DarkMrtg,
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::DarkMrtg => "Oscuro",
            ThemeMode::ClassicLightMrtg => "Clásico Claro",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphStyle {
    ClassicMrtg,
    OpposingWmnet,
}

impl GraphStyle {
    pub fn toggle(self) -> Self {
        match self {
            GraphStyle::ClassicMrtg => GraphStyle::OpposingWmnet,
            GraphStyle::OpposingWmnet => GraphStyle::ClassicMrtg,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GraphStyle::ClassicMrtg => "Clásico Pulse",
            GraphStyle::OpposingWmnet => "Opuesto (wmnet)",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FreezeState {
    pub is_frozen: bool,
    pub hover_pos: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Copy)]
pub struct HitRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

pub struct ScalePopupState {
    pub is_open: bool,
    pub anchor_y: f32,
    pub custom_input: String,
}

impl ScalePopupState {
    pub fn new() -> Self {
        Self {
            is_open: false,
            anchor_y: 40.0,
            custom_input: String::new(),
        }
    }
}

struct Palette {
    window_bg: Color,
    card_bg: Color,
    card_border: Color,
    card_alert_border: Color,
    card_alert_bg: Color,
    plot_bg: Color,
    yaxis_zone_bg: Color,
    yaxis_zone_border: Color,
    grid_line: Color,
    ceil_line: Color,
    text_primary: (u8, u8, u8),
    text_muted: (u8, u8, u8),
    text_accent: (u8, u8, u8),
    text_alert: (u8, u8, u8),
    rx_fill: Color,
    rx_stroke: Color,
    rx_text: (u8, u8, u8),
    tx_fill: Color,
    tx_stroke: Color,
    tx_text: (u8, u8, u8),
    hd_fill: Color,
    hd_stroke: Color,
    hd_text: (u8, u8, u8),
    led_rx_on: Color,
    led_rx_off: Color,
    led_tx_on: Color,
    led_tx_off: Color,
    popup_bg: Color,
    popup_border: Color,
    popup_active_bg: Color,
}

impl Palette {
    fn for_theme(theme: ThemeMode) -> Self {
        match theme {
            ThemeMode::DarkMrtg => Self {
                window_bg: Color::from_rgba8(11, 17, 32, 255),
                card_bg: Color::from_rgba8(20, 29, 49, 255),
                card_border: Color::from_rgba8(51, 65, 85, 255),
                card_alert_border: Color::from_rgba8(245, 158, 11, 255),
                card_alert_bg: Color::from_rgba8(38, 26, 24, 255),
                plot_bg: Color::from_rgba8(13, 20, 36, 255),
                yaxis_zone_bg: Color::from_rgba8(30, 41, 59, 190),
                yaxis_zone_border: Color::from_rgba8(56, 189, 248, 120),
                grid_line: Color::from_rgba8(51, 65, 85, 200),
                ceil_line: Color::from_rgba8(239, 68, 68, 235),
                text_primary: (241, 245, 249),
                text_muted: (148, 163, 184),
                text_accent: (56, 189, 248),
                text_alert: (251, 191, 36),
                rx_fill: Color::from_rgba8(0, 204, 0, 125),
                rx_stroke: Color::from_rgba8(34, 235, 94, 255),
                rx_text: (52, 211, 153),
                tx_fill: Color::from_rgba8(59, 130, 246, 110),
                tx_stroke: Color::from_rgba8(59, 130, 246, 255),
                tx_text: (96, 165, 250),
                hd_fill: Color::from_rgba8(245, 158, 11, 55),
                hd_stroke: Color::from_rgba8(250, 204, 21, 230),
                hd_text: (250, 204, 21),
                led_rx_on: Color::from_rgba8(34, 197, 94, 255),
                led_rx_off: Color::from_rgba8(20, 60, 35, 190),
                led_tx_on: Color::from_rgba8(56, 189, 248, 255),
                led_tx_off: Color::from_rgba8(20, 45, 85, 190),
                popup_bg: Color::from_rgba8(15, 23, 42, 250),
                popup_border: Color::from_rgba8(56, 189, 248, 255),
                popup_active_bg: Color::from_rgba8(3, 105, 161, 220),
            },
            ThemeMode::ClassicLightMrtg => Self {
                window_bg: Color::from_rgba8(235, 235, 235, 255),
                card_bg: Color::from_rgba8(248, 248, 248, 255),
                card_border: Color::from_rgba8(180, 180, 180, 255),
                card_alert_border: Color::from_rgba8(220, 38, 38, 255),
                card_alert_bg: Color::from_rgba8(255, 241, 242, 255),
                plot_bg: Color::from_rgba8(255, 255, 255, 255),
                yaxis_zone_bg: Color::from_rgba8(232, 240, 250, 255),
                yaxis_zone_border: Color::from_rgba8(100, 150, 210, 200),
                grid_line: Color::from_rgba8(190, 190, 190, 255),
                ceil_line: Color::from_rgba8(220, 0, 0, 255),
                text_primary: (20, 20, 20),
                text_muted: (85, 85, 85),
                text_accent: (0, 80, 160),
                text_alert: (185, 28, 28),
                rx_fill: Color::from_rgba8(0, 204, 0, 185),
                rx_stroke: Color::from_rgba8(0, 145, 0, 255),
                rx_text: (0, 135, 0),
                tx_fill: Color::from_rgba8(0, 100, 240, 130),
                tx_stroke: Color::from_rgba8(0, 0, 255, 255),
                tx_text: (0, 0, 215),
                hd_fill: Color::from_rgba8(234, 138, 0, 65),
                hd_stroke: Color::from_rgba8(210, 110, 0, 235),
                hd_text: (180, 83, 9),
                led_rx_on: Color::from_rgba8(0, 190, 0, 255),
                led_rx_off: Color::from_rgba8(160, 200, 160, 220),
                led_tx_on: Color::from_rgba8(0, 100, 230, 255),
                led_tx_off: Color::from_rgba8(160, 180, 220, 220),
                popup_bg: Color::from_rgba8(252, 252, 252, 255),
                popup_border: Color::from_rgba8(0, 90, 180, 255),
                popup_active_bg: Color::from_rgba8(205, 228, 255, 255),
            },
        }
    }
}

pub type MrtgRenderer = PulseNetRenderer;

pub struct PulseNetRenderer {
    font: Option<FontVec>,
    pub pixmap: Pixmap,
    pub x11_bgra_buf: Vec<u8>,
    pub yaxis_hitboxes: Vec<HitRect>,
    pub card_hitboxes: Vec<(HitRect, String)>,
    pub popup_item_hitboxes: Vec<(HitRect, ScaleMode)>,
    pub popup_box_hitbox: Option<HitRect>,
}

impl PulseNetRenderer {
    pub fn new(width: u32, height: u32) -> Self {
        let font_bytes = Self::load_embedded_or_system_font();
        let font = FontVec::try_from_vec(font_bytes).ok();
        let pixmap = Pixmap::new(width.max(1), height.max(1)).expect("Error al crear pixmap");
        let x11_bgra_buf = vec![0u8; (width as usize) * (height as usize) * 4];

        Self {
            font,
            pixmap,
            x11_bgra_buf,
            yaxis_hitboxes: Vec::new(),
            card_hitboxes: Vec::new(),
            popup_item_hitboxes: Vec::new(),
            popup_box_hitbox: None,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.pixmap.width() != w || self.pixmap.height() != h {
            self.pixmap = Pixmap::new(w, h).expect("Error al redimensionar pixmap");
            self.x11_bgra_buf = vec![0u8; (w as usize) * (h as usize) * 4];
        }
    }

    fn load_embedded_or_system_font() -> Vec<u8> {
        let candidate_paths = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Bold.ttf",
            "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
            "/usr/share/fonts/dejavu/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
        ];

        for path in candidate_paths {
            if let Ok(bytes) = fs::read(path) {
                return bytes;
            }
        }

        // Fallback dinámico vía fontconfig (Fedora, NixOS, openSUSE, Alpine, etc.)
        if let Ok(output) = Command::new("fc-match")
            .args(["-f", "%{file}", "monospace"])
            .output()
        {
            if output.status.success() {
                let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path.is_empty() {
                    if let Ok(bytes) = fs::read(&path) {
                        return bytes;
                    }
                }
            }
        }

        eprintln!("Aviso: no se encontró ninguna fuente TrueType monoespaciada; se renderizará sin texto.");
        Vec::new()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        interfaces: &[&InterfaceData],
        scale_mode: ScaleMode,
        scale_type: ScaleType,
        theme: ThemeMode,
        style: GraphStyle,
        show_half_duplex_total: bool,
        filter_label: &str,
        popup: &ScalePopupState,
        freeze_state: FreezeState,
        top_processes: &[ProcessNetInfo],
        show_top_processes: bool,
        is_mini_desklet: bool,
        is_minimal: bool,
    ) {
        self.yaxis_hitboxes.clear();
        self.card_hitboxes.clear();
        self.popup_item_hitboxes.clear();
        self.popup_box_hitbox = None;

        let pal = Palette::for_theme(theme);
        self.pixmap.fill(pal.window_bg);

        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;

        if is_mini_desklet {
            if let Some(&first) = interfaces.first() {
                self.render_mini_desklet(first, scale_mode, scale_type, &pal, style, is_minimal);
            } else {
                self.fill_rect(0.0, 0.0, w, h, pal.card_bg);
                self.stroke_rect(0.0, 0.0, w, h, pal.card_border, 1.5);
                self.draw_text("Sin interfaces activas", 12.0, h * 0.5 - 14.0, 12.0, pal.text_primary);
                self.draw_text("[I] Ver todas   [M] Normal", 12.0, h * 0.5 + 6.0, 10.5, pal.text_muted);
            }
            self.sync_bgra_buffer();
            return;
        }

        // Barra superior de estado
        self.fill_rect(0.0, 0.0, w, TOP_BAR_HEIGHT, pal.card_bg);
        self.stroke_line(0.0, TOP_BAR_HEIGHT, w, TOP_BAR_HEIGHT, pal.card_border, 1.0, false);

        if is_minimal {
            let freeze_tag = if freeze_state.is_frozen {
                " [|| CONGELADO]"
            } else {
                ""
            };
            let header_left = format!(
                "Pulse-Net (Minimal)  |  {}  |  Escala: {}{}",
                filter_label,
                scale_mode.label(),
                freeze_tag
            );
            let left_col = if freeze_state.is_frozen {
                pal.text_alert
            } else {
                pal.text_primary
            };
            self.draw_text(&header_left, 10.0, 8.0, 13.0, left_col);

            let header_right = format!(
                "[Doble Clic] Solo 1/Todas  [Clic Eje Y] Escala  [H] Half-Duplex: {}  [T] Tema",
                if show_half_duplex_total { "ON" } else { "OFF" }
            );
            let right_w = self.measure_text(&header_right, 11.5);
            if w - right_w - 10.0 > 360.0 {
                self.draw_text(&header_right, w - right_w - 10.0, 9.0, 11.5, pal.text_muted);
            }
        } else {
            let freeze_tag = if freeze_state.is_frozen {
                " [|| CONGELADO / TIME-FREEZE]"
            } else {
                ""
            };
            let header_left = format!(
                "Pulse-Net  |  {}  |  Escala: {} ({})  |  Estilo: {}{}",
                filter_label,
                scale_mode.label(),
                scale_type.label(),
                style.label(),
                freeze_tag
            );
            let left_col = if freeze_state.is_frozen {
                pal.text_alert
            } else {
                pal.text_primary
            };
            self.draw_text(&header_left, 10.0, 8.0, 12.5, left_col);

            let header_right = format!(
                "[Espacio] Pausa  [O] Opuesto  [L] Log  [M] Mini  [P] Procesos ({})  [T] Tema",
                if show_top_processes { "ON" } else { "OFF" }
            );
            let right_w = self.measure_text(&header_right, 11.0);
            if w - right_w - 10.0 > 440.0 {
                self.draw_text(&header_right, w - right_w - 10.0, 9.0, 11.0, pal.text_muted);
            }
        }

        if interfaces.is_empty() {
            self.draw_text(
                "No hay interfaces de red activas para mostrar.",
                20.0,
                TOP_BAR_HEIGHT + 30.0,
                15.0,
                pal.text_primary,
            );
            self.sync_bgra_buffer();
            return;
        }

        for (idx, iface) in interfaces.iter().enumerate() {
            let y0 = TOP_BAR_HEIGHT + CARD_PAD + (idx as f32) * (CARD_HEIGHT + CARD_PAD);
            if y0 + 50.0 > h {
                break;
            }
            let card_w = w - CARD_PAD * 2.0;
            self.card_hitboxes.push((
                HitRect {
                    x: CARD_PAD,
                    y: y0,
                    w: card_w,
                    h: CARD_HEIGHT,
                },
                iface.name.clone(),
            ));
            self.render_interface_panel(
                iface,
                CARD_PAD,
                y0,
                card_w,
                CARD_HEIGHT,
                scale_mode,
                scale_type,
                style,
                show_half_duplex_total,
                freeze_state,
                is_minimal,
                &pal,
            );
        }

        if !is_minimal && show_top_processes {
            let drawer_y = h - PROCESS_DRAWER_HEIGHT - 2.0;
            let filter_iface = if interfaces.len() == 1 {
                Some(interfaces[0].name.as_str())
            } else {
                None
            };
            self.render_processes_drawer(
                top_processes,
                filter_iface,
                CARD_PAD,
                drawer_y,
                w - CARD_PAD * 2.0,
                PROCESS_DRAWER_HEIGHT,
                &pal,
            );
        }

        if popup.is_open {
            self.render_scale_popup(popup, scale_mode, scale_type, &pal, w, h);
        }

        self.sync_bgra_buffer();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_interface_panel(
        &mut self,
        iface: &InterfaceData,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        scale_mode: ScaleMode,
        scale_type: ScaleType,
        style: GraphStyle,
        show_half_duplex_total: bool,
        freeze_state: FreezeState,
        is_minimal: bool,
        pal: &Palette,
    ) {
        let card_bg = if !is_minimal && iface.is_saturated {
            pal.card_alert_bg
        } else {
            pal.card_bg
        };
        let card_border = if !is_minimal && iface.is_saturated {
            pal.card_alert_border
        } else {
            pal.card_border
        };
        let border_w = if !is_minimal && iface.is_saturated { 1.8 } else { 1.0 };

        self.fill_rect(x, y, w, h, card_bg);
        self.stroke_rect(x, y, w, h, card_border, border_w);

        let ceil_bps = iface.effective_ceiling_bps(scale_mode);
        let max_bytes_per_sec = ceil_bps / 8.0;

        // LEDs de tráfico en tiempo real (Win95/OS2 Pulse style)
        if !is_minimal {
            let rx_active = iface.rx_packets_delta > 0 || iface.history.back().map(|s| s.rx_bps).unwrap_or(0.0) > 1000.0;
            let tx_active = iface.tx_packets_delta > 0 || iface.history.back().map(|s| s.tx_bps).unwrap_or(0.0) > 1000.0;
            self.fill_led(x + 16.0, y + 13.0, 4.0, if rx_active { pal.led_rx_on } else { pal.led_rx_off }, rx_active);
            self.draw_text("RX", x + 24.0, y + 7.0, 10.0, if rx_active { pal.rx_text } else { pal.text_muted });

            self.fill_led(x + 46.0, y + 13.0, 4.0, if tx_active { pal.led_tx_on } else { pal.led_tx_off }, tx_active);
            self.draw_text("TX", x + 54.0, y + 7.0, 10.0, if tx_active { pal.tx_text } else { pal.text_muted });
        }

        let wifi_extra = if iface.is_wifi {
            let sig = iface
                .signal_dbm
                .map(|d| format!("{d} dBm"))
                .unwrap_or_else(|| "-".to_string());
            let phy = if iface.tx_phy_mbps > 0.0 {
                format!("{:.0}M", iface.tx_phy_mbps)
            } else {
                "-".to_string()
            };
            format!(" | SSID: {} ({}, PHY {})", iface.ssid, sig, phy)
        } else {
            String::new()
        };

        let sat_badge = if !is_minimal && iface.is_saturated {
            if iface.is_wifi {
                " [⚠ SATURACIÓN CSMA/CA >65%]"
            } else {
                " [⚠ SATURACIÓN ENLACE >90%]"
            }
        } else {
            ""
        };

        let title_left = format!(
            "[{}] {} — {}{}{}",
            if iface.is_up { "UP" } else { "DOWN" },
            iface.name,
            iface.duplex.label(),
            wifi_extra,
            sat_badge
        );
        let title_col = if !is_minimal && iface.is_saturated {
            pal.text_alert
        } else {
            pal.text_primary
        };
        let title_x = if is_minimal { x + 10.0 } else { x + 76.0 };
        self.draw_text(&title_left, title_x, y + 6.0, 12.5, title_col);

        let title_right = format!(
            "[▾ 100% Escala = {} (MaxBytes: {:.1} MB/s)]",
            format_bps(ceil_bps),
            max_bytes_per_sec / 1_000_000.0
        );
        let tr_w = self.measure_text(&title_right, 12.0);
        if w - tr_w - 12.0 > 290.0 {
            let badge_x = x + w - tr_w - 14.0;
            self.draw_text(&title_right, badge_x + 4.0, y + 6.0, 12.0, pal.text_accent);
            self.yaxis_hitboxes.push(HitRect {
                x: badge_x,
                y: y + 2.0,
                w: tr_w + 10.0,
                h: 22.0,
            });
        }

        let show_hd_curve = style == GraphStyle::ClassicMrtg
            && iface.duplex.is_shared_medium()
            && show_half_duplex_total;
        let footer_h = if show_hd_curve { 52.0 } else { 38.0 };
        let plot_left = x + 114.0;
        let plot_right = x + w - 14.0;
        let plot_top = y + 26.0;
        let plot_bottom = (y + h - footer_h).max(plot_top + 40.0);
        let plot_w = (plot_right - plot_left).max(40.0);
        let plot_h = (plot_bottom - plot_top).max(30.0);

        let yaxis_rect = HitRect {
            x: x + 4.0,
            y: plot_top - 4.0,
            w: plot_left - x - 8.0,
            h: plot_h + 18.0,
        };
        self.fill_rect(
            yaxis_rect.x,
            yaxis_rect.y,
            yaxis_rect.w,
            yaxis_rect.h,
            pal.yaxis_zone_bg,
        );
        self.stroke_rect(
            yaxis_rect.x,
            yaxis_rect.y,
            yaxis_rect.w,
            yaxis_rect.h,
            pal.yaxis_zone_border,
            1.0,
        );
        self.yaxis_hitboxes.push(yaxis_rect);

        self.draw_text(
            "▾ Clic: Escala",
            yaxis_rect.x + 6.0,
            plot_bottom + 2.0,
            10.5,
            pal.text_accent,
        );

        self.fill_rect(plot_left, plot_top, plot_w, plot_h, pal.plot_bg);

        // Líneas de escala horizontales (Lineal vs Logarítmica, adaptadas a Clásico vs Opuesto wmnet)
        let half_h = plot_h * 0.5;
        let mid_y = plot_top + half_h;
        match (style, scale_type) {
            (GraphStyle::ClassicMrtg, ScaleType::Linear) => {
                for pct in [0u32, 25, 50, 75, 100] {
                    let py = plot_top + plot_h * (1.0 - (pct as f32) / 100.0);
                    let is_ceil = pct == 100;
                    let color = if is_ceil { pal.ceil_line } else { pal.grid_line };
                    let width = if is_ceil { 1.5 } else { 1.0 };
                    let dashed = pct != 0;
                    self.stroke_line(plot_left, py, plot_right, py, color, width, dashed);

                    let bps_at_pct = ceil_bps * ((pct as f64) / 100.0);
                    let lbl = format!("{:>3}% {:>7}", pct, short_bps(bps_at_pct));
                    let txt_col = if is_ceil { (239, 68, 68) } else { pal.text_primary };
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py - 6.0, 11.5, txt_col);
                }
            }
            (GraphStyle::OpposingWmnet, ScaleType::Linear) => {
                // Mitad superior: RX cae desde plot_top (0%) hasta mid_y (100%)
                // Mitad inferior: TX sube desde plot_bottom (0%) hasta mid_y (100%)
                let marks: [(f32, String, (u8, u8, u8), bool); 5] = [
                    (plot_top, "RX   0%".to_string(), pal.rx_text, false),
                    (plot_top + half_h * 0.5, format!("50% {:>7}", short_bps(ceil_bps * 0.5)), pal.text_primary, false),
                    (mid_y, format!("100% {:>6}", short_bps(ceil_bps)), (239, 68, 68), true),
                    (mid_y + half_h * 0.5, format!("50% {:>7}", short_bps(ceil_bps * 0.5)), pal.text_primary, false),
                    (plot_bottom, "TX   0%".to_string(), pal.tx_text, false),
                ];
                for (py, lbl, txt_col, is_mid) in marks {
                    let color = if is_mid { pal.ceil_line } else { pal.grid_line };
                    let width = if is_mid { 1.5 } else { 1.0 };
                    let dashed = !is_mid && (py - plot_top).abs() > 0.5 && (py - plot_bottom).abs() > 0.5;
                    self.stroke_line(plot_left, py, plot_right, py, color, width, dashed);
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py - 6.0, 11.0, txt_col);
                }
            }
            (GraphStyle::ClassicMrtg, ScaleType::Logarithmic) => {
                let log_marks = [1_000.0, 10_000.0, 100_000.0, 1_000_000.0, 10_000_000.0, 100_000_000.0, 1_000_000_000.0];
                for &mark in &log_marks {
                    if mark >= ceil_bps {
                        continue;
                    }
                    let ratio = calc_log_ratio(mark, ceil_bps);
                    let py = plot_top + plot_h * (1.0 - ratio);
                    if py < plot_top + 13.0 {
                        continue;
                    }
                    self.stroke_line(plot_left, py, plot_right, py, pal.grid_line, 1.0, true);
                    let lbl = format!("log {:>8}", short_bps(mark));
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py - 5.0, 10.5, pal.text_primary);
                }
                // Techo 100%
                self.stroke_line(plot_left, plot_top, plot_right, plot_top, pal.ceil_line, 1.5, false);
                let lbl = format!("100% {:>7}", short_bps(ceil_bps));
                self.draw_text(&lbl, yaxis_rect.x + 5.0, plot_top - 5.0, 11.0, (239, 68, 68));
            }
            (GraphStyle::OpposingWmnet, ScaleType::Logarithmic) => {
                let log_marks = [10_000.0, 1_000_000.0, 100_000_000.0];
                for &mark in &log_marks {
                    if mark >= ceil_bps {
                        continue;
                    }
                    let ratio = calc_log_ratio(mark, ceil_bps);
                    let py_rx = plot_top + ratio * half_h;
                    let py_tx = plot_bottom - ratio * half_h;
                    if (mid_y - py_rx) < 13.0 {
                        continue;
                    }
                    self.stroke_line(plot_left, py_rx, plot_right, py_rx, pal.grid_line, 1.0, true);
                    self.stroke_line(plot_left, py_tx, plot_right, py_tx, pal.grid_line, 1.0, true);
                    let lbl = format!("log {:>7}", short_bps(mark));
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py_rx - 5.0, 10.0, pal.rx_text);
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py_tx - 5.0, 10.0, pal.tx_text);
                }
                self.stroke_line(plot_left, mid_y, plot_right, mid_y, pal.ceil_line, 1.5, false);
                let lbl = format!("100% {:>6}", short_bps(ceil_bps));
                self.draw_text(&lbl, yaxis_rect.x + 5.0, mid_y - 5.0, 10.5, (239, 68, 68));
            }
        }

        // Grilla vertical de tiempo (alineada desde el presente en el borde derecho)
        for mins_ago in 0..=5usize {
            let step = (HISTORY_LEN - 1).saturating_sub(mins_ago * 60);
            let px = plot_left + (step as f32 / (HISTORY_LEN - 1) as f32) * plot_w;
            if step > 0 && step < HISTORY_LEN - 1 {
                self.stroke_line(px, plot_top, px, plot_bottom, pal.grid_line, 1.0, true);
            }
            let t_lbl = if mins_ago == 0 {
                "0m".to_string()
            } else {
                format!("-{}m", mins_ago)
            };
            let lbl_w = self.measure_text(&t_lbl, 10.5);
            let lbl_x = (px - lbl_w * 0.5).clamp(plot_left, plot_right - lbl_w);
            self.draw_text(&t_lbl, lbl_x, plot_bottom + 2.0, 10.5, pal.text_muted);
        }

        let n = iface.history.len();
        if n > 1 {
            let mut rx_pts = Vec::with_capacity(n);
            let mut tx_pts = Vec::with_capacity(n);
            let mut hd_pts = Vec::with_capacity(n);

            for (i, sample) in iface.history.iter().enumerate() {
                let px = plot_left + (i as f32 / (HISTORY_LEN - 1) as f32) * plot_w;
                let rx_ratio = match scale_type {
                    ScaleType::Linear => (sample.rx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.rx_bps, ceil_bps),
                };
                let tx_ratio = match scale_type {
                    ScaleType::Linear => (sample.tx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.tx_bps, ceil_bps),
                };
                let hd_ratio = match scale_type {
                    ScaleType::Linear => ((sample.rx_bps + sample.tx_bps) / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.rx_bps + sample.tx_bps, ceil_bps),
                };

                match style {
                    GraphStyle::ClassicMrtg => {
                        rx_pts.push((px, plot_top + plot_h * (1.0 - rx_ratio)));
                        tx_pts.push((px, plot_top + plot_h * (1.0 - tx_ratio)));
                        hd_pts.push((px, plot_top + plot_h * (1.0 - hd_ratio)));
                    }
                    GraphStyle::OpposingWmnet => {
                        // RX cae desde el techo hacia el centro (mitad superior, sin superponerse con TX)
                        rx_pts.push((px, plot_top + rx_ratio * half_h));
                        // TX sube desde el suelo hacia el centro (mitad inferior)
                        tx_pts.push((px, plot_bottom - tx_ratio * half_h));
                    }
                }
            }

            match style {
                GraphStyle::ClassicMrtg => {
                    if iface.duplex.is_shared_medium() && show_half_duplex_total {
                        self.fill_area_under_curve(&hd_pts, plot_bottom, pal.hd_fill);
                        self.stroke_polyline(&hd_pts, pal.hd_stroke, 1.4, true);
                    }
                    self.fill_area_under_curve(&rx_pts, plot_bottom, pal.rx_fill);
                    self.stroke_polyline(&rx_pts, pal.rx_stroke, 1.6, false);
                    self.stroke_polyline(&tx_pts, pal.tx_stroke, 1.8, false);
                }
                GraphStyle::OpposingWmnet => {
                    // RX: relleno hacia el techo (top)
                    self.fill_area_from_top(&rx_pts, plot_top, pal.rx_fill);
                    self.stroke_polyline(&rx_pts, pal.rx_stroke, 1.6, false);
                    // TX: relleno hacia el suelo (bottom)
                    self.fill_area_under_curve(&tx_pts, plot_bottom, pal.tx_fill);
                    self.stroke_polyline(&tx_pts, pal.tx_stroke, 1.8, false);
                }
            }

            // Marcadores de retención de pico (Peak Hold Lines)
            if !is_minimal && iface.rx_peak_hold_bps > 1000.0 {
                let rx_peak_ratio = match scale_type {
                    ScaleType::Linear => (iface.rx_peak_hold_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(iface.rx_peak_hold_bps, ceil_bps),
                };
                let py_rx_peak = match style {
                    GraphStyle::ClassicMrtg => plot_top + plot_h * (1.0 - rx_peak_ratio),
                    GraphStyle::OpposingWmnet => plot_top + rx_peak_ratio * half_h,
                };
                self.stroke_line(plot_right - 70.0, py_rx_peak, plot_right, py_rx_peak, pal.rx_stroke, 2.0, false);
                self.draw_text(&format!("▲ Peak {}", short_bps(iface.rx_peak_hold_bps)), plot_right - 68.0, py_rx_peak - 9.0, 9.5, pal.rx_text);
            }

            if !is_minimal && iface.tx_peak_hold_bps > 1000.0 {
                let tx_peak_ratio = match scale_type {
                    ScaleType::Linear => (iface.tx_peak_hold_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(iface.tx_peak_hold_bps, ceil_bps),
                };
                let py_tx_peak = match style {
                    GraphStyle::ClassicMrtg => plot_top + plot_h * (1.0 - tx_peak_ratio),
                    GraphStyle::OpposingWmnet => plot_bottom - tx_peak_ratio * half_h,
                };
                self.stroke_line(plot_right - 145.0, py_tx_peak, plot_right - 75.0, py_tx_peak, pal.tx_stroke, 2.0, false);
                self.draw_text(&format!("▲ Peak {}", short_bps(iface.tx_peak_hold_bps)), plot_right - 143.0, py_tx_peak - 9.0, 9.5, pal.tx_text);
            }
        }

        self.stroke_rect(plot_left, plot_top, plot_w, plot_h, pal.card_border, 1.0);

        // Cursor de mira e inspección en pausa (Time-Freeze Crosshair)
        if !is_minimal && freeze_state.is_frozen {
            if let Some((mx, my)) = freeze_state.hover_pos {
                if mx >= plot_left && mx <= plot_right && my >= plot_top && my <= plot_bottom {
                    let crosshair_col = Color::from_rgba8(pal.text_accent.0, pal.text_accent.1, pal.text_accent.2, 230);
                    self.stroke_line(mx, plot_top, mx, plot_bottom, crosshair_col, 1.2, true);
                    let ratio_x = ((mx - plot_left) / plot_w).clamp(0.0, 1.0);
                    let sample_idx = (ratio_x * (HISTORY_LEN - 1) as f32).round() as usize;
                    if let Some(sample) = iface.history.get(sample_idx) {
                        let sec_ago = HISTORY_LEN.saturating_sub(1 + sample_idx);
                        let tip_w = 175.0;
                        let tip_h = 56.0;
                        let tip_x = (mx + 8.0).min(plot_right - tip_w - 4.0).max(plot_left + 4.0);
                        let tip_y = (my - 28.0).clamp(plot_top + 4.0, plot_bottom - tip_h - 4.0);

                        self.fill_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_bg);
                        self.stroke_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_border, 1.2);
                        let time_hdr = if sec_ago == 0 {
                            format!("Ahora (Muestra #{})", sample_idx)
                        } else {
                            format!("Hace {}s (Muestra #{})", sec_ago, sample_idx)
                        };
                        self.draw_text(&time_hdr, tip_x + 6.0, tip_y + 4.0, 11.0, pal.text_accent);
                        self.draw_text(&format!("RX: {:>9} ({:>4.1}%)", format_bps(sample.rx_bps), (sample.rx_bps / ceil_bps) * 100.0), tip_x + 6.0, tip_y + 19.0, 11.0, pal.rx_text);
                        self.draw_text(&format!("TX: {:>9} ({:>4.1}%)", format_bps(sample.tx_bps), (sample.tx_bps / ceil_bps) * 100.0), tip_x + 6.0, tip_y + 34.0, 11.0, pal.tx_text);
                    }
                }
            }
        }

        let (rx_max, rx_avg, rx_cur) = iface.stats_rx();
        let (tx_max, tx_avg, tx_cur) = iface.stats_tx();

        let leg_y1 = plot_bottom + 14.0;
        let rx_line = format!(
            "■ RX (Bajada):    Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({:>5.1}%)",
            format_bps(rx_max),
            (rx_max / ceil_bps) * 100.0,
            format_bps(rx_avg),
            (rx_avg / ceil_bps) * 100.0,
            format_bps(rx_cur),
            (rx_cur / ceil_bps) * 100.0,
        );
        self.draw_text(&rx_line, plot_left, leg_y1, 12.0, pal.rx_text);

        let leg_y2 = leg_y1 + 13.0;
        let tx_line = format!(
            "━ TX (Subida):    Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({:>5.1}%)",
            format_bps(tx_max),
            (tx_max / ceil_bps) * 100.0,
            format_bps(tx_avg),
            (tx_avg / ceil_bps) * 100.0,
            format_bps(tx_cur),
            (tx_cur / ceil_bps) * 100.0,
        );
        self.draw_text(&tx_line, plot_left, leg_y2, 12.0, pal.tx_text);

        if show_hd_curve {
            let (hd_max, hd_avg, hd_cur) = iface.stats_total_half_duplex();
            let leg_y3 = leg_y2 + 13.0;
            let hd_line = format!(
                "┈ Canal (RX+TX):  Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({:>5.1}%)  [Half-Duplex]",
                format_bps(hd_max),
                (hd_max / ceil_bps) * 100.0,
                format_bps(hd_avg),
                (hd_avg / ceil_bps) * 100.0,
                format_bps(hd_cur),
                (hd_cur / ceil_bps) * 100.0,
            );
            self.draw_text(&hd_line, plot_left, leg_y3, 12.0, pal.hd_text);
        }
    }

    fn render_processes_drawer(
        &mut self,
        top_processes: &[ProcessNetInfo],
        filter_iface: Option<&str>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pal: &Palette,
    ) {
        self.fill_rect(x, y, w, h, pal.popup_bg);
        self.stroke_rect(x, y, w, h, pal.popup_border, 1.2);

        let title = match filter_iface {
            Some(name) => format!("⚡ Procesos y Sockets Activos ({}) — Presioná [P] para ocultar", name),
            None => "⚡ Procesos y Sockets Activos (ss -tupn) — Presioná [P] para ocultar".to_string(),
        };
        self.draw_text(&title, x + 10.0, y + 6.0, 11.5, pal.text_accent);
        self.stroke_line(x + 6.0, y + 22.0, x + w - 6.0, y + 22.0, pal.card_border, 1.0, false);

        let visible: Vec<&ProcessNetInfo> = top_processes
            .iter()
            .filter(|p| match filter_iface {
                Some(name) => p.iface.as_deref() == Some(name),
                None => true,
            })
            .take(4)
            .collect();

        if visible.is_empty() {
            let empty_msg = match filter_iface {
                Some(name) => format!("No hay sockets TCP/UDP activos detectados en {}.", name),
                None => "No hay sockets TCP/UDP con procesos activos detectados en este momento.".to_string(),
            };
            self.draw_text(&empty_msg, x + 12.0, y + 36.0, 11.0, pal.text_muted);
            return;
        }

        let mut py = y + 26.0;
        for proc in visible {
            let pid_str = proc.pid.map(|p| format!("PID {:>5}", p)).unwrap_or_else(|| "        ".to_string());
            let line = format!(
                "{:<4} {:<10} {:<14}  {:<19} -> {:<20} [{}]",
                proc.proto,
                pid_str,
                truncate_str(&proc.comm, 14),
                truncate_str(&proc.local, 19),
                truncate_str(&proc.peer, 20),
                proc.state
            );
            self.draw_text(&line, x + 10.0, py, 11.0, pal.text_primary);
            py += 16.0;
        }
    }

    fn render_mini_desklet(
        &mut self,
        iface: &InterfaceData,
        scale_mode: ScaleMode,
        scale_type: ScaleType,
        pal: &Palette,
        style: GraphStyle,
        is_minimal: bool,
    ) {
        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;

        self.fill_rect(0.0, 0.0, w, h, pal.card_bg);
        self.stroke_rect(0.0, 0.0, w, h, pal.card_border, 1.5);

        let head_x = if is_minimal {
            8.0
        } else {
            let rx_active = iface.rx_packets_delta > 0 || iface.history.back().map(|s| s.rx_bps).unwrap_or(0.0) > 1000.0;
            let tx_active = iface.tx_packets_delta > 0 || iface.history.back().map(|s| s.tx_bps).unwrap_or(0.0) > 1000.0;
            self.fill_led(12.0, 10.0, 3.5, if rx_active { pal.led_rx_on } else { pal.led_rx_off }, rx_active);
            self.fill_led(22.0, 10.0, 3.5, if tx_active { pal.led_tx_on } else { pal.led_tx_off }, tx_active);
            32.0
        };

        let head = if !iface.is_up {
            format!("{} (DOWN)", iface.name)
        } else if iface.tx_phy_mbps > 0.0 {
            format!("{} ({:.0}M)", iface.name, iface.tx_phy_mbps)
        } else {
            iface.name.clone()
        };
        self.draw_text(&head, head_x, 4.0, 11.5, pal.text_primary);

        let ceil_bps = iface.effective_ceiling_bps(scale_mode);
        let ceil_tag = format!("100%:{}", short_bps(ceil_bps));
        let ctag_w = self.measure_text(&ceil_tag, 10.0);
        self.draw_text(&ceil_tag, w - ctag_w - 8.0, 4.0, 10.0, pal.text_accent);

        let sp_left = 8.0;
        let sp_right = w - 8.0;
        let sp_top = 22.0;
        let sp_bottom = h - 26.0;
        let sp_w = sp_right - sp_left;
        let sp_h = sp_bottom - sp_top;
        let sp_half_h = sp_h * 0.5;

        self.fill_rect(sp_left, sp_top, sp_w, sp_h, pal.plot_bg);
        if style == GraphStyle::OpposingWmnet {
            self.stroke_line(sp_left, sp_top + sp_half_h, sp_right, sp_top + sp_half_h, pal.grid_line, 1.0, true);
        }
        self.stroke_rect(sp_left, sp_top, sp_w, sp_h, pal.card_border, 1.0);

        let n = iface.history.len();
        if n > 1 {
            let mut rx_pts = Vec::with_capacity(n);
            let mut tx_pts = Vec::with_capacity(n);
            for (i, sample) in iface.history.iter().enumerate() {
                let px = sp_left + (i as f32 / (HISTORY_LEN - 1) as f32) * sp_w;
                let rx_r = match scale_type {
                    ScaleType::Linear => (sample.rx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.rx_bps, ceil_bps),
                };
                let tx_r = match scale_type {
                    ScaleType::Linear => (sample.tx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.tx_bps, ceil_bps),
                };

                match style {
                    GraphStyle::ClassicMrtg => {
                        rx_pts.push((px, sp_top + sp_h * (1.0 - rx_r)));
                        tx_pts.push((px, sp_top + sp_h * (1.0 - tx_r)));
                    }
                    GraphStyle::OpposingWmnet => {
                        rx_pts.push((px, sp_top + rx_r * sp_half_h));
                        tx_pts.push((px, sp_bottom - tx_r * sp_half_h));
                    }
                }
            }

            match style {
                GraphStyle::ClassicMrtg => {
                    self.fill_area_under_curve(&rx_pts, sp_bottom, pal.rx_fill);
                    self.stroke_polyline(&rx_pts, pal.rx_stroke, 1.2, false);
                    self.stroke_polyline(&tx_pts, pal.tx_stroke, 1.4, false);
                }
                GraphStyle::OpposingWmnet => {
                    self.fill_area_from_top(&rx_pts, sp_top, pal.rx_fill);
                    self.stroke_polyline(&rx_pts, pal.rx_stroke, 1.2, false);
                    self.fill_area_under_curve(&tx_pts, sp_bottom, pal.tx_fill);
                    self.stroke_polyline(&tx_pts, pal.tx_stroke, 1.4, false);
                }
            }
        }

        let (_, _, rx_cur) = iface.stats_rx();
        let (_, _, tx_cur) = iface.stats_tx();
        let foot = format!("↓ {:>7}  ↑ {:>7}  [M]", format_bps(rx_cur), format_bps(tx_cur));
        self.draw_text(&foot, 8.0, h - 18.0, 10.5, pal.text_primary);
    }

    fn render_scale_popup(
        &mut self,
        popup: &ScalePopupState,
        current_scale: ScaleMode,
        scale_type: ScaleType,
        pal: &Palette,
        win_w: f32,
        win_h: f32,
    ) {
        let presets = ScaleMode::PRESETS;
        let compact = win_h < 286.0;
        let header_h = if compact { 32.0_f32 } else { 40.0_f32 };
        let footer_h = if compact { 22.0_f32 } else { 28.0_f32 };
        let item_h = ((win_h - header_h - footer_h - 8.0) / (presets.len() as f32)).clamp(15.0, 20.0);
        let item_font = if item_h < 18.0 { 10.5 } else { 11.5 };
        let pop_w = 320.0_f32.min(win_w - 20.0);
        let pop_h = header_h + (presets.len() as f32) * item_h + footer_h;
        let pop_x = 14.0_f32;
        let pop_y = popup.anchor_y.clamp(2.0, (win_h - pop_h - 2.0).max(2.0));

        self.fill_rect(pop_x, pop_y, pop_w, pop_h, pal.popup_bg);
        self.stroke_rect(pop_x, pop_y, pop_w, pop_h, pal.popup_border, 1.8);
        self.popup_box_hitbox = Some(HitRect {
            x: pop_x,
            y: pop_y,
            w: pop_w,
            h: pop_h,
        });

        self.draw_text(
            "Seleccionar Escala (Vínculo / ISP)",
            pop_x + 10.0,
            pop_y + if compact { 4.0 } else { 6.0 },
            if compact { 11.0 } else { 12.0 },
            pal.text_accent,
        );
        let type_lbl = format!("Tipo: {} [L: alternar]", scale_type.label());
        self.draw_text(
            &type_lbl,
            pop_x + 10.0,
            pop_y + if compact { 17.0 } else { 22.0 },
            if compact { 10.0 } else { 10.5 },
            pal.hd_text,
        );

        self.stroke_line(
            pop_x + 6.0,
            pop_y + header_h - 3.0,
            pop_x + pop_w - 6.0,
            pop_y + header_h - 3.0,
            pal.card_border,
            1.0,
            false,
        );

        let mut cy = pop_y + header_h;
        for &preset in presets {
            let is_selected = preset.approx_eq(current_scale);
            let item_rect = HitRect {
                x: pop_x + 6.0,
                y: cy,
                w: pop_w - 12.0,
                h: item_h - 1.0,
            };
            if is_selected {
                self.fill_rect(
                    item_rect.x,
                    item_rect.y,
                    item_rect.w,
                    item_rect.h,
                    pal.popup_active_bg,
                );
            }
            let bullet = if is_selected { "●" } else { "○" };
            let txt = format!("{} {}", bullet, preset.short_preset_label());
            let txt_y = item_rect.y + ((item_rect.h - item_font) * 0.5).max(1.0);
            self.draw_text(&txt, item_rect.x + 8.0, txt_y, item_font, pal.text_primary);
            self.popup_item_hitboxes.push((item_rect, preset));
            cy += item_h;
        }

        self.stroke_line(
            pop_x + 6.0,
            cy + 2.0,
            pop_x + pop_w - 6.0,
            cy + 2.0,
            pal.card_border,
            1.0,
            false,
        );
        let input_display = if popup.custom_input.is_empty() {
            "Tipeá número + Enter (ej: 250)".to_string()
        } else {
            format!("Manual: {}_ Mbps  [Enter]", popup.custom_input)
        };
        let input_col = if popup.custom_input.is_empty() {
            pal.text_muted
        } else {
            pal.hd_text
        };
        self.draw_text(&input_display, pop_x + 12.0, cy + 5.0, item_font, input_col);
    }

    fn fill_led(&mut self, cx: f32, cy: f32, r: f32, color: Color, glow: bool) {
        if glow {
            let glow_col = Color::from_rgba(color.red(), color.green(), color.blue(), 0.35).unwrap_or(color);
            self.fill_rect(cx - r - 2.0, cy - r - 2.0, (r + 2.0) * 2.0, (r + 2.0) * 2.0, glow_col);
        }
        self.fill_rect(cx - r, cy - r, r * 2.0, r * 2.0, color);
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if let Some(rect) = Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = false;
            self.pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, width: f32) {
        if let Some(rect) = Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) {
            let path = PathBuilder::from_rect(rect);
            let mut paint = Paint::default();
            paint.set_color(color);
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn stroke_line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        width: f32,
        dashed: bool,
    ) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            let mut stroke = Stroke {
                width,
                ..Stroke::default()
            };
            if dashed {
                stroke.dash = StrokeDash::new(vec![3.0, 3.0], 0.0);
            }
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn fill_area_under_curve(&mut self, pts: &[(f32, f32)], base_y: f32, color: Color) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, base_y);
        for &(px, py) in pts {
            pb.line_to(px, py);
        }
        if let Some(&(last_x, _)) = pts.last() {
            pb.line_to(last_x, base_y);
        }
        pb.close();

        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    fn fill_area_from_top(&mut self, pts: &[(f32, f32)], top_y: f32, color: Color) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, top_y);
        for &(px, py) in pts {
            pb.line_to(px, py);
        }
        if let Some(&(last_x, _)) = pts.last() {
            pb.line_to(last_x, top_y);
        }
        pb.close();

        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    fn stroke_polyline(&mut self, pts: &[(f32, f32)], color: Color, width: f32, dashed: bool) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for &(px, py) in &pts[1..] {
            pb.line_to(px, py);
        }
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let mut stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            if dashed {
                stroke.dash = StrokeDash::new(vec![5.0, 4.0], 0.0);
            }
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn measure_text(&self, text: &str, px_size: f32) -> f32 {
        let Some(font) = self.font.as_ref() else {
            return (text.chars().count() as f32) * (px_size * 0.55);
        };
        let scaled = font.as_scaled(PxScale::from(px_size));
        let mut width = 0.0_f32;
        for ch in text.chars() {
            if ch == '\u{FE0F}' {
                continue;
            }
            width += scaled.h_advance(resolve_glyph_id(font, ch));
        }
        width
    }

    fn draw_text(&mut self, text: &str, x: f32, y: f32, px_size: f32, rgb: (u8, u8, u8)) {
        let Some(font) = self.font.as_ref() else {
            return;
        };
        let scale = PxScale::from(px_size);
        let scaled = font.as_scaled(scale);

        let mut cursor_x = x;
        let baseline_y = y + scaled.ascent();
        let pix_w = self.pixmap.width() as i32;
        let pix_h = self.pixmap.height() as i32;
        let data = self.pixmap.data_mut();

        for ch in text.chars() {
            if ch == '\u{FE0F}' {
                continue;
            }
            let glyph_id = resolve_glyph_id(font, ch);
            let glyph = glyph_id.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
            cursor_x += scaled.h_advance(glyph_id);

            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    if cov <= 0.02 {
                        return;
                    }
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && px < pix_w && py >= 0 && py < pix_h {
                        let idx = ((py * pix_w + px) * 4) as usize;
                        let alpha = cov.clamp(0.0, 1.0);
                        let inv = 1.0 - alpha;
                        data[idx] = ((rgb.0 as f32) * alpha + (data[idx] as f32) * inv) as u8;
                        data[idx + 1] = ((rgb.1 as f32) * alpha + (data[idx + 1] as f32) * inv) as u8;
                        data[idx + 2] = ((rgb.2 as f32) * alpha + (data[idx + 2] as f32) * inv) as u8;
                        data[idx + 3] = 255;
                    }
                });
            }
        }
    }

    fn sync_bgra_buffer(&mut self) {
        let src = self.pixmap.data();
        for (dst_chunk, src_chunk) in self
            .x11_bgra_buf
            .chunks_exact_mut(4)
            .zip(src.chunks_exact(4))
        {
            dst_chunk[0] = src_chunk[2]; // B
            dst_chunk[1] = src_chunk[1]; // G
            dst_chunk[2] = src_chunk[0]; // R
            dst_chunk[3] = 255;          // A
        }
    }
}

fn calc_log_ratio(val_bps: f64, ceil_bps: f64) -> f32 {
    if val_bps <= 1000.0 {
        return 0.0;
    }
    let log_min = 3.0_f64; // log10(1000) = 3.0 (1 Kbps)
    let log_max = (ceil_bps.max(10_000.0)).log10();
    let log_val = val_bps.log10();
    let span = (log_max - log_min).max(0.1);
    ((log_val - log_min) / span).clamp(0.0, 1.0) as f32
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.chars().count() > max_len {
        let truncated: String = s.chars().take(max_len.saturating_sub(1)).collect();
        format!("{}…", truncated)
    } else {
        s.to_string()
    }
}

fn short_bps(bps: f64) -> String {
    if bps >= 1_000_000_000.0 {
        format!("{:.1}G", bps / 1_000_000_000.0)
    } else if bps >= 1_000_000.0 {
        format!("{:.1}M", bps / 1_000_000.0)
    } else if bps >= 1_000.0 {
        format!("{:.0}K", bps / 1_000.0)
    } else {
        format!("{:.0}b", bps)
    }
}

fn resolve_glyph_id(font: &FontVec, ch: char) -> ab_glyph::GlyphId {
    let gid = font.glyph_id(ch);
    if gid.0 != 0 {
        return gid;
    }
    let fallback = match ch {
        '⚡' | '●' => '*',
        '⚠' => '!',
        '▾' | '↓' => 'v',
        '▲' | '↑' => '^',
        '━' | '┈' | '—' => '-',
        '■' => '#',
        '○' => 'o',
        '…' => '.',
        _ => return gid,
    };
    font.glyph_id(fallback)
}
