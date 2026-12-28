use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::fs;
#[cfg(not(windows))]
use std::process::Command;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, StrokeDash,
    Transform,
};

use crate::collector::{
    format_bps, InterfaceData, ProcessNetInfo, ProcessQueryStatus, ScaleMode, ScaleType,
    HISTORY_LEN, HISTORY_WINDOW_SECS,
};

pub const TOP_BAR_HEIGHT: f32 = 30.0;
pub const CARD_PAD: f32 = 8.0;
pub const CARD_HEIGHT: f32 = 205.0;
pub const PROCESS_DRAWER_HEIGHT: f32 = 98.0;

pub const MINI_DESKLET_WIDTH: u32 = 270;
pub const MINI_DESKLET_HEIGHT: u32 = 125;

pub fn max_visible_cards_for_height(win_h: u32, drawer_active: bool) -> usize {
    let h = win_h as f32;
    let content_bottom = if drawer_active {
        (h - PROCESS_DRAWER_HEIGHT - 6.0).max(TOP_BAR_HEIGHT)
    } else {
        h
    };
    let avail_cards_h = (content_bottom - TOP_BAR_HEIGHT - CARD_PAD).max(0.0);
    (((avail_cards_h + CARD_PAD) / (CARD_HEIGHT + CARD_PAD)).floor() as usize).max(1)
}

pub fn ideal_window_height(num_graphs: usize, show_processes: bool) -> u32 {
    let n = num_graphs.max(1) as f32;
    let base = TOP_BAR_HEIGHT + CARD_PAD + n * (CARD_HEIGHT + CARD_PAD);
    let extra = if show_processes {
        PROCESS_DRAWER_HEIGHT
    } else {
        0.0
    };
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
    /// Verdadero si el cajón de procesos se abrió después de pausar el gráfico (sockets actuales, no del instante congelado)
    pub procs_post_pause: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAction {
    SaveScreenshot,
    ToggleFreeze,
    ToggleStyle,
    ToggleScaleType,
    ToggleTheme,
    ToggleMiniDesklet,
    ToggleProcesses,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ContextMenuState {
    pub is_open: bool,
    pub anchor_x: f32,
    pub anchor_y: f32,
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
    pub context_item_hitboxes: Vec<(HitRect, ContextAction)>,
    pub context_box_hitbox: Option<HitRect>,
}

impl PulseNetRenderer {
    pub fn new(width: u32, height: u32) -> Self {
        let font = Self::load_embedded_or_system_font();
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
            context_item_hitboxes: Vec::new(),
            context_box_hitbox: None,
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

    fn load_embedded_or_system_font() -> Option<FontVec> {
        #[cfg(windows)]
        {
            let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
            let win_candidates = [
                format!("{}\\Fonts\\consolab.ttf", windir),
                format!("{}\\Fonts\\consola.ttf", windir),
                format!("{}\\Fonts\\lucon.ttf", windir),
                format!("{}\\Fonts\\courbd.ttf", windir),
                format!("{}\\Fonts\\cour.ttf", windir),
            ];
            for path in &win_candidates {
                if let Ok(bytes) = fs::read(path) {
                    if let Ok(font) = FontVec::try_from_vec(bytes) {
                        return Some(font);
                    }
                }
            }
        }

        #[cfg(not(windows))]
        {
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
                    if let Ok(font) = FontVec::try_from_vec(bytes) {
                        return Some(font);
                    }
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
                            if let Ok(font) = FontVec::try_from_vec(bytes) {
                                return Some(font);
                            }
                        }
                    }
                }
            }
        }

        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "Aviso: no se encontró ninguna fuente TrueType monoespaciada válida; se renderizará sin texto."
        );
        None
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
        explicit_filter_iface: Option<&str>,
        popup: &ScalePopupState,
        freeze_state: FreezeState,
        top_processes: &[ProcessNetInfo],
        process_status: ProcessQueryStatus,
        ip_map_available: bool,
        show_top_processes: bool,
        is_mini_desklet: bool,
        is_minimal: bool,
        scroll_offset: &mut usize,
    ) {
        self.yaxis_hitboxes.clear();
        self.card_hitboxes.clear();
        self.popup_item_hitboxes.clear();
        self.popup_box_hitbox = None;
        self.context_item_hitboxes.clear();
        self.context_box_hitbox = None;

        let pal = Palette::for_theme(theme);
        self.pixmap.fill(pal.window_bg);

        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;

        if is_mini_desklet {
            if !interfaces.is_empty() {
                let clamped_idx = (*scroll_offset).min(interfaces.len() - 1);
                *scroll_offset = clamped_idx;
                let active = interfaces[clamped_idx];
                self.render_mini_desklet(
                    active,
                    scale_mode,
                    scale_type,
                    &pal,
                    style,
                    is_minimal,
                    freeze_state.is_frozen,
                );
            } else {
                self.fill_rect(0.0, 0.0, w, h, pal.card_bg);
                self.stroke_rect(0.0, 0.0, w, h, pal.card_border, 1.5);
                let msg = if explicit_filter_iface.is_some() {
                    filter_label
                } else {
                    "Sin interfaces activas"
                };
                self.draw_text(
                    &truncate_str(msg, 32),
                    12.0,
                    h * 0.5 - 14.0,
                    11.5,
                    if explicit_filter_iface.is_some() {
                        pal.text_alert
                    } else {
                        pal.text_primary
                    },
                );
                self.draw_text(
                    "[A] Todas  [I] Inact.  [M] Normal",
                    12.0,
                    h * 0.5 + 8.0,
                    10.0,
                    pal.text_muted,
                );
            }
            self.sync_bgra_buffer();
            return;
        }

        // Reservar espacio para el cajón de procesos antes de ubicar tarjetas
        let drawer_active = !is_minimal && show_top_processes;
        let content_bottom = if drawer_active {
            (h - PROCESS_DRAWER_HEIGHT - 6.0).max(TOP_BAR_HEIGHT)
        } else {
            h
        };
        let max_visible_cards = max_visible_cards_for_height(self.pixmap.height(), drawer_active);
        let max_scroll = interfaces.len().saturating_sub(max_visible_cards);
        if *scroll_offset > max_scroll {
            *scroll_offset = max_scroll;
        }
        let scroll_tag = if interfaces.len() > max_visible_cards {
            let first_idx = *scroll_offset + 1;
            let last_idx = (*scroll_offset + max_visible_cards).min(interfaces.len());
            format!(" [↕ {}-{}/{}]", first_idx, last_idx, interfaces.len())
        } else {
            String::new()
        };

        // Barra superior de estado
        self.fill_rect(0.0, 0.0, w, TOP_BAR_HEIGHT, pal.card_bg);
        self.stroke_line(
            0.0,
            TOP_BAR_HEIGHT,
            w,
            TOP_BAR_HEIGHT,
            pal.card_border,
            1.0,
            false,
        );

        if is_minimal {
            let freeze_prefix = if freeze_state.is_frozen {
                "[|| CONGELADO] "
            } else {
                ""
            };
            let left_col = if freeze_state.is_frozen {
                pal.text_alert
            } else {
                pal.text_primary
            };
            let left_full = format!(
                "{}Pulse-Net (Minimal)  |  {}{}  |  Escala: {}",
                freeze_prefix,
                filter_label,
                scroll_tag,
                scale_mode.label(),
            );
            let left_med = format!(
                "{}Pulse-Net (Min) | {}{} | {}",
                freeze_prefix,
                filter_label,
                scroll_tag,
                scale_mode.label(),
            );
            let right_full = format!(
                "[Doble Clic] Solo 1/Todas  [Clic Eje Y] Escala  [H] Half-Duplex: {}  [T] Tema",
                if show_half_duplex_total { "ON" } else { "OFF" }
            );
            let right_short = format!(
                "[2×Clic] 1/Todas [Clic Y] Escala [H] HD:{} [T] Tema",
                if show_half_duplex_total { "ON" } else { "OFF" }
            );

            let (chosen_left, chosen_right) = if 10.0
                + self.measure_text(&left_full, 12.5)
                + 14.0
                + self.measure_text(&right_full, 11.0)
                + 10.0
                <= w
            {
                (left_full, Some(right_full))
            } else if 10.0
                + self.measure_text(&left_full, 12.5)
                + 14.0
                + self.measure_text(&right_short, 11.0)
                + 10.0
                <= w
            {
                (left_full, Some(right_short))
            } else if 10.0
                + self.measure_text(&left_med, 12.5)
                + 14.0
                + self.measure_text(&right_short, 11.0)
                + 10.0
                <= w
            {
                (left_med, Some(right_short))
            } else {
                let max_chars = ((w - 20.0) / 7.5).max(16.0) as usize;
                let base = if self.measure_text(&left_full, 12.5) <= w - 20.0 {
                    left_full
                } else if self.measure_text(&left_med, 12.5) <= w - 20.0 {
                    left_med
                } else {
                    truncate_str(
                        &format!(
                            "{}Pulse-Net | {}{}",
                            freeze_prefix, filter_label, scroll_tag
                        ),
                        max_chars,
                    )
                };
                (base, None)
            };

            self.draw_text(&chosen_left, 10.0, 8.0, 12.5, left_col);
            if let Some(hr) = chosen_right {
                let right_w = self.measure_text(&hr, 11.0);
                self.draw_text(&hr, w - right_w - 10.0, 9.0, 11.0, pal.text_muted);
            }
        } else {
            let freeze_prefix = if freeze_state.is_frozen {
                "[|| CONGELADO] "
            } else {
                ""
            };
            let left_col = if freeze_state.is_frozen {
                pal.text_alert
            } else {
                pal.text_primary
            };
            let left_full = format!(
                "{}Pulse-Net  |  {}{}  |  Escala: {} ({})  |  Estilo: {}",
                freeze_prefix,
                filter_label,
                scroll_tag,
                scale_mode.label(),
                scale_type.label(),
                style.label(),
            );
            let left_med = format!(
                "{}Pulse-Net | {}{} | {} ({})",
                freeze_prefix,
                filter_label,
                scroll_tag,
                scale_mode.label(),
                scale_type.label(),
            );
            let right_full = format!(
                "[Espacio] Pausa  [O] Opuesto  [L] Log  [M] Mini  [P] Procesos ({})  [T] Tema",
                if show_top_processes { "ON" } else { "OFF" }
            );
            let right_short = format!(
                "[Esp] Pausa [O] Op [L] Log [M] Mini [P] Proc:{} [T] Tema",
                if show_top_processes { "ON" } else { "OFF" }
            );
            let right_tiny = "[Esp] [O] [L] [M] [P] [T]".to_string();

            let (chosen_left, chosen_right) = if 10.0
                + self.measure_text(&left_full, 12.0)
                + 14.0
                + self.measure_text(&right_full, 11.0)
                + 10.0
                <= w
            {
                (left_full, Some(right_full))
            } else if 10.0
                + self.measure_text(&left_med, 12.0)
                + 14.0
                + self.measure_text(&right_short, 10.5)
                + 10.0
                <= w
            {
                (left_med, Some(right_short))
            } else if 10.0
                + self.measure_text(&left_med, 12.0)
                + 14.0
                + self.measure_text(&right_tiny, 10.5)
                + 10.0
                <= w
            {
                (left_med, Some(right_tiny))
            } else {
                let max_chars = ((w - 20.0) / 7.2).max(16.0) as usize;
                let base = if self.measure_text(&left_med, 12.0) <= w - 20.0 {
                    left_med
                } else {
                    truncate_str(
                        &format!(
                            "{}Pulse-Net | {}{}",
                            freeze_prefix, filter_label, scroll_tag
                        ),
                        max_chars,
                    )
                };
                (base, None)
            };

            self.draw_text(&chosen_left, 10.0, 8.0, 12.0, left_col);
            if let Some(hr) = chosen_right {
                let r_font = if hr.len() > 60 { 11.0 } else { 10.5 };
                let right_w = self.measure_text(&hr, r_font);
                self.draw_text(&hr, w - right_w - 10.0, 9.0, r_font, pal.text_muted);
            }
        }

        if interfaces.is_empty() {
            let max_msg_w = (w - 40.0).max(80.0);
            let raw_empty = if explicit_filter_iface.is_some() {
                format!("Interfaz {}", filter_label)
            } else {
                "No hay interfaces de red activas para mostrar.".to_string()
            };
            let empty_txt = self.fit_text_to_width(&raw_empty, 14.0, max_msg_w);
            self.draw_text(
                &empty_txt,
                20.0,
                TOP_BAR_HEIGHT + 30.0,
                14.0,
                pal.text_primary,
            );
        } else {
            for (slot, iface) in interfaces
                .iter()
                .skip(*scroll_offset)
                .take(max_visible_cards)
                .enumerate()
            {
                let y0 = TOP_BAR_HEIGHT + CARD_PAD + (slot as f32) * (CARD_HEIGHT + CARD_PAD);
                if slot > 0 && y0 + CARD_HEIGHT > content_bottom + 2.0 {
                    break;
                }
                let card_h = CARD_HEIGHT.min((content_bottom - y0).max(80.0));
                let card_w = w - CARD_PAD * 2.0;
                self.card_hitboxes.push((
                    HitRect {
                        x: CARD_PAD,
                        y: y0,
                        w: card_w,
                        h: card_h,
                    },
                    iface.name.clone(),
                ));
                self.render_interface_panel(
                    iface,
                    CARD_PAD,
                    y0,
                    card_w,
                    card_h,
                    scale_mode,
                    scale_type,
                    style,
                    show_half_duplex_total,
                    freeze_state,
                    is_minimal,
                    &pal,
                );
            }
        }

        if drawer_active {
            let drawer_y = h - PROCESS_DRAWER_HEIGHT - 2.0;
            let filter_iface_owned = if let Some(explicit) = explicit_filter_iface {
                Some(explicit.to_string())
            } else if self.card_hitboxes.len() == 1 {
                Some(self.card_hitboxes[0].1.clone())
            } else {
                None
            };
            self.render_processes_drawer(
                top_processes,
                process_status,
                ip_map_available,
                filter_iface_owned.as_deref(),
                freeze_state.is_frozen && freeze_state.procs_post_pause,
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

    /// Dibuja el menú contextual de clic derecho sobre el cuadro ya renderizado y sincroniza el buffer X11.
    pub fn draw_context_menu(
        &mut self,
        menu: &ContextMenuState,
        theme: ThemeMode,
        is_frozen: bool,
        is_mini_desklet: bool,
        is_minimal: bool,
    ) {
        self.context_item_hitboxes.clear();
        self.context_box_hitbox = None;
        if !menu.is_open {
            return;
        }

        let pal = Palette::for_theme(theme);
        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;

        let mut items: Vec<(&str, ContextAction)> = Vec::new();
        items.push((
            "Guardar captura (.png)    [S]",
            ContextAction::SaveScreenshot,
        ));
        items.push((
            if is_frozen {
                "Reanudar gráfico        [Esp]"
            } else {
                "Pausar gráfico          [Esp]"
            },
            ContextAction::ToggleFreeze,
        ));
        if !is_mini_desklet {
            items.push(("Estilo Clásico / Opuesto  [O]", ContextAction::ToggleStyle));
            items.push((
                "Escala Lineal / Log       [L]",
                ContextAction::ToggleScaleType,
            ));
            items.push(("Tema Oscuro / Claro       [T]", ContextAction::ToggleTheme));
            items.push((
                "Modo Mini-Desklet         [M]",
                ContextAction::ToggleMiniDesklet,
            ));
            if !is_minimal {
                items.push((
                    "Cajón de procesos         [P]",
                    ContextAction::ToggleProcesses,
                ));
            }
        } else {
            items.push((
                "Salir de Mini-Desklet     [M]",
                ContextAction::ToggleMiniDesklet,
            ));
        }

        let menu_w = (224.0_f32).min((w - 8.0).max(110.0));
        let item_h = if is_mini_desklet { 22.0 } else { 21.0 };
        let pad_y = 6.0;
        let menu_h = (pad_y * 2.0 + (items.len() as f32) * item_h).min((h - 6.0).max(40.0));

        let max_x = (w - menu_w - 4.0).max(4.0);
        let max_y = (h - menu_h - 4.0).max(4.0);
        let mx = menu.anchor_x.clamp(4.0, max_x);
        let my = menu.anchor_y.clamp(4.0, max_y);

        self.context_box_hitbox = Some(HitRect {
            x: mx,
            y: my,
            w: menu_w,
            h: menu_h,
        });

        self.fill_rect(
            mx + 3.0,
            my + 3.0,
            menu_w,
            menu_h,
            Color::from_rgba8(0, 0, 0, 95),
        );
        self.fill_rect(mx, my, menu_w, menu_h, pal.popup_bg);
        self.stroke_rect(mx, my, menu_w, menu_h, pal.popup_border, 1.4);

        let max_chars = ((menu_w - 14.0) / 6.6).floor().max(12.0) as usize;
        let mut cy = my + pad_y;
        for (idx, (label, action)) in items.into_iter().enumerate() {
            if cy + item_h > my + menu_h - 2.0 {
                break;
            }
            let rect = HitRect {
                x: mx + 4.0,
                y: cy,
                w: menu_w - 8.0,
                h: item_h - 1.0,
            };
            if idx == 0 {
                self.fill_rect(rect.x, rect.y, rect.w, rect.h, pal.popup_active_bg);
            }
            let txt_col = if idx == 0 {
                pal.text_accent
            } else {
                pal.text_primary
            };
            self.draw_text(
                &truncate_str(label, max_chars),
                rect.x + 5.0,
                rect.y + 4.0,
                11.0,
                txt_col,
            );
            self.context_item_hitboxes.push((rect, action));
            cy += item_h;
        }

        self.sync_bgra_buffer();
    }

    /// Dibuja un aviso breve (toast) en la esquina inferior derecha sin contaminar capturas PNG.
    pub fn draw_toast(&mut self, message: &str, is_error: bool, theme: ThemeMode) {
        let pal = Palette::for_theme(theme);
        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;
        if w < 80.0 || h < 40.0 {
            return;
        }
        let max_w = (w - 16.0).max(60.0);
        let max_chars = ((max_w - 16.0) / 6.4).floor().max(10.0) as usize;
        let text = truncate_str(message, max_chars);
        let text_w = self.measure_text(&text, 11.0);
        let box_w = (text_w + 18.0).min(max_w);
        let box_h = 24.0;
        let bx = (w - box_w - 8.0).max(4.0);
        let by = (h - box_h - 8.0).max(4.0);

        self.fill_rect(
            bx + 2.0,
            by + 2.0,
            box_w,
            box_h,
            Color::from_rgba8(0, 0, 0, 90),
        );
        self.fill_rect(bx, by, box_w, box_h, pal.popup_bg);
        self.stroke_rect(
            bx,
            by,
            box_w,
            box_h,
            if is_error {
                pal.card_alert_border
            } else {
                pal.rx_stroke
            },
            1.4,
        );
        self.draw_text(
            &text,
            bx + 9.0,
            by + 6.0,
            11.0,
            if is_error {
                pal.text_alert
            } else {
                pal.rx_text
            },
        );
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
        let border_w = if !is_minimal && iface.is_saturated {
            1.8
        } else {
            1.0
        };

        self.fill_rect(x, y, w, h, card_bg);
        self.stroke_rect(x, y, w, h, card_border, border_w);

        let ceil_bps = iface.effective_ceiling_bps(scale_mode);
        let max_bytes_per_sec = ceil_bps / 8.0;

        // LEDs de tráfico RX/TX en tiempo real (estilo Win95 Dial-Up / wmnet)
        if !is_minimal {
            let rx_active = iface.last_sample_valid
                && (iface.rx_packets_delta > 0
                    || iface.history.back().map(|s| s.rx_bps).unwrap_or(0.0) > 1000.0);
            let tx_active = iface.last_sample_valid
                && (iface.tx_packets_delta > 0
                    || iface.history.back().map(|s| s.tx_bps).unwrap_or(0.0) > 1000.0);
            self.fill_led(
                x + 16.0,
                y + 13.0,
                4.0,
                if rx_active {
                    pal.led_rx_on
                } else {
                    pal.led_rx_off
                },
                rx_active,
            );
            self.draw_text(
                "RX",
                x + 24.0,
                y + 7.0,
                10.0,
                if rx_active {
                    pal.rx_text
                } else {
                    pal.text_muted
                },
            );

            self.fill_led(
                x + 46.0,
                y + 13.0,
                4.0,
                if tx_active {
                    pal.led_tx_on
                } else {
                    pal.led_tx_off
                },
                tx_active,
            );
            self.draw_text(
                "TX",
                x + 54.0,
                y + 7.0,
                10.0,
                if tx_active {
                    pal.tx_text
                } else {
                    pal.text_muted
                },
            );
        }

        let wifi_extra = if iface.is_wifi {
            let sig = iface
                .signal_dbm
                .map(|d| format!("{d} dBm"))
                .unwrap_or_else(|| "-".to_string());
            let phy_max = iface.tx_phy_mbps.max(iface.rx_phy_mbps);
            let phy = if iface.tx_phy_mbps > 0.0
                && iface.rx_phy_mbps > 0.0
                && (iface.tx_phy_mbps - iface.rx_phy_mbps).abs() >= 1.0
            {
                format!("TX {:.0}M/RX {:.0}M", iface.tx_phy_mbps, iface.rx_phy_mbps)
            } else if phy_max > 0.0 {
                format!("{:.0}M", phy_max)
            } else {
                "-".to_string()
            };
            let ssid_disp = if iface.ssid.is_empty() {
                "-"
            } else {
                &iface.ssid
            };
            format!(" | SSID: {} ({}, PHY {})", ssid_disp, sig, phy)
        } else {
            String::new()
        };

        let sat_badge = if !is_minimal && iface.is_saturated {
            let sat_wifi = iface
                .history
                .back()
                .map(|s| s.uses_wifi_rules)
                .unwrap_or_else(|| iface.uses_wifi_rules());
            if sat_wifi {
                " [⚠ SATURACIÓN CSMA/CA >=65%]"
            } else {
                " [⚠ SATURACIÓN ENLACE >=90%]"
            }
        } else {
            ""
        };

        let title_full = format!(
            "[{}] {} — {}{}{}",
            if iface.is_up { "UP" } else { "DOWN" },
            iface.name,
            iface.duplex.label(),
            wifi_extra,
            sat_badge
        );
        let sat_short = if !is_minimal && iface.is_saturated {
            " [⚠ SAT]"
        } else {
            ""
        };
        let title_compact_base = if iface.is_wifi {
            let sig = iface
                .signal_dbm
                .map(|d| format!("{d}dBm"))
                .unwrap_or_else(|| "-".to_string());
            let phy_max = iface.tx_phy_mbps.max(iface.rx_phy_mbps);
            let phy = if phy_max > 0.0 {
                format!("{:.0}M", phy_max)
            } else {
                "-".to_string()
            };
            let ssid_disp = if iface.ssid.is_empty() {
                "-"
            } else {
                &iface.ssid
            };
            format!(
                "[{}] {} — Wi-Fi {} ({}, {})",
                if iface.is_up { "UP" } else { "DOWN" },
                iface.name,
                truncate_str(ssid_disp, 16),
                sig,
                phy,
            )
        } else {
            format!(
                "[{}] {} — {}",
                if iface.is_up { "UP" } else { "DOWN" },
                iface.name,
                iface.duplex.label(),
            )
        };
        let title_compact = format!("{}{}", title_compact_base, sat_short);
        let title_col = if !is_minimal && iface.is_saturated {
            pal.text_alert
        } else {
            pal.text_primary
        };
        let title_x = if is_minimal { x + 10.0 } else { x + 76.0 };

        let using_unknown_phy = !iface.speed_known
            && matches!(
                scale_mode,
                ScaleMode::UnscaledPhy100 | ScaleMode::UnscaledGoodput65
            );
        let right_full = if using_unknown_phy {
            format!(
                "[▾ 100% Escala ≈ {} (sin PHY, fallback)]",
                format_bps(ceil_bps)
            )
        } else {
            format!(
                "[▾ 100% Escala = {} (MaxBytes: {:.1} MB/s)]",
                format_bps(ceil_bps),
                max_bytes_per_sec / 1_000_000.0
            )
        };
        let right_short = if using_unknown_phy {
            format!("[▾ 100%: ~{} (est.)]", short_bps(ceil_bps))
        } else {
            format!("[▾ 100%: {}]", short_bps(ceil_bps))
        };
        let full_l_w = self.measure_text(&title_full, 12.5);
        let comp_l_w = self.measure_text(&title_compact, 12.0);
        let full_r_w = self.measure_text(&right_full, 12.0);
        let short_r_w = self.measure_text(&right_short, 11.5);

        let (chosen_title, title_font, chosen_badge, badge_font) =
            if title_x + full_l_w + 12.0 + full_r_w + 14.0 <= x + w {
                (title_full, 12.5, Some(right_full), 12.0)
            } else if title_x + full_l_w + 12.0 + short_r_w + 14.0 <= x + w {
                (title_full, 12.5, Some(right_short), 11.5)
            } else if title_x + comp_l_w + 10.0 + short_r_w + 14.0 <= x + w {
                (title_compact, 12.0, Some(right_short), 11.5)
            } else {
                let avail_w = (x + w - title_x - 8.0).max(80.0);
                let t = if self.measure_text(&title_compact, 12.0) <= avail_w {
                    title_compact
                } else {
                    // Reservar siempre espacio para el aviso [⚠ SAT] truncando solo el título base
                    let sat_w = if sat_short.is_empty() {
                        0.0
                    } else {
                        self.measure_text(sat_short, 12.0)
                    };
                    let base_avail = (avail_w - sat_w).max(40.0);
                    let mut chars_limit = title_compact_base.chars().count();
                    let mut fitted = title_compact_base.clone();
                    while chars_limit > 8 && self.measure_text(&fitted, 12.0) > base_avail {
                        chars_limit -= 1;
                        fitted = truncate_str(&title_compact_base, chars_limit);
                    }
                    format!("{}{}", fitted, sat_short)
                };
                (t, 12.0, None, 11.5)
            };

        self.draw_text(&chosen_title, title_x, y + 6.0, title_font, title_col);
        if let Some(badge) = chosen_badge {
            let tr_w = self.measure_text(&badge, badge_font);
            let badge_x = x + w - tr_w - 14.0;
            self.draw_text(&badge, badge_x + 4.0, y + 6.0, badge_font, pal.text_accent);
            self.yaxis_hitboxes.push(HitRect {
                x: badge_x,
                y: y + 2.0,
                w: tr_w + 10.0,
                h: 22.0,
            });
        }

        let show_hd_curve = style == GraphStyle::ClassicMrtg
            && (iface.uses_shared_medium() || iface.has_shared_medium_in_window())
            && show_half_duplex_total;
        let footer_h = if show_hd_curve { 56.0 } else { 42.0 };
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
            h: plot_h + 20.0,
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
            plot_bottom + 4.0,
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
                    let color = if is_ceil {
                        pal.ceil_line
                    } else {
                        pal.grid_line
                    };
                    let width = if is_ceil { 1.5 } else { 1.0 };
                    let dashed = pct != 0;
                    self.stroke_line(plot_left, py, plot_right, py, color, width, dashed);

                    let bps_at_pct = ceil_bps * ((pct as f64) / 100.0);
                    let lbl = format!("{:>3}% {:>7}", pct, short_bps(bps_at_pct));
                    let txt_col = if is_ceil {
                        (239, 68, 68)
                    } else {
                        pal.text_primary
                    };
                    let lbl_y = if pct == 0 { py - 11.0 } else { py - 6.0 };
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, lbl_y, 11.5, txt_col);
                }
            }
            (GraphStyle::OpposingWmnet, ScaleType::Linear) => {
                // Mitad superior: RX cae desde plot_top (0%) hasta mid_y (100%)
                // Mitad inferior: TX sube desde plot_bottom (0%) hasta mid_y (100%)
                type YAxisMark = (f32, String, (u8, u8, u8), bool);
                let marks: [YAxisMark; 5] = [
                    (plot_top, "RX   0%".to_string(), pal.rx_text, false),
                    (
                        plot_top + half_h * 0.5,
                        format!("50% {:>7}", short_bps(ceil_bps * 0.5)),
                        pal.text_primary,
                        false,
                    ),
                    (
                        mid_y,
                        format!("100% {:>6}", short_bps(ceil_bps)),
                        (239, 68, 68),
                        true,
                    ),
                    (
                        mid_y + half_h * 0.5,
                        format!("50% {:>7}", short_bps(ceil_bps * 0.5)),
                        pal.text_primary,
                        false,
                    ),
                    (plot_bottom, "TX   0%".to_string(), pal.tx_text, false),
                ];
                for (py, lbl, txt_col, is_mid) in marks {
                    let color = if is_mid { pal.ceil_line } else { pal.grid_line };
                    let width = if is_mid { 1.5 } else { 1.0 };
                    let dashed =
                        !is_mid && (py - plot_top).abs() > 0.5 && (py - plot_bottom).abs() > 0.5;
                    self.stroke_line(plot_left, py, plot_right, py, color, width, dashed);
                    let lbl_y = if py >= plot_bottom - 1.0 {
                        py - 11.0
                    } else {
                        py - 6.0
                    };
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, lbl_y, 11.0, txt_col);
                }
            }
            (GraphStyle::ClassicMrtg, ScaleType::Logarithmic) => {
                let log_marks = [
                    1_000.0,
                    10_000.0,
                    100_000.0,
                    1_000_000.0,
                    10_000_000.0,
                    100_000_000.0,
                    1_000_000_000.0,
                ];
                let mut last_lbl_y: Option<f32> = None;
                for &mark in &log_marks {
                    if mark >= ceil_bps {
                        continue;
                    }
                    let ratio = calc_log_ratio(mark, ceil_bps);
                    let py = plot_top + plot_h * (1.0 - ratio);
                    if py < plot_top + 13.0 {
                        continue;
                    }
                    let lbl_y = (py - 5.0).min(plot_bottom - 11.0);
                    if let Some(prev_y) = last_lbl_y {
                        if (prev_y - lbl_y).abs() < 12.0 {
                            continue;
                        }
                    }
                    last_lbl_y = Some(lbl_y);
                    self.stroke_line(plot_left, py, plot_right, py, pal.grid_line, 1.0, true);
                    let lbl = format!("log {:>8}", short_bps(mark));
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, lbl_y, 10.5, pal.text_primary);
                }
                // Techo 100%
                self.stroke_line(
                    plot_left,
                    plot_top,
                    plot_right,
                    plot_top,
                    pal.ceil_line,
                    1.5,
                    false,
                );
                let lbl = format!("100% {:>7}", short_bps(ceil_bps));
                self.draw_text(
                    &lbl,
                    yaxis_rect.x + 5.0,
                    plot_top - 5.0,
                    11.0,
                    (239, 68, 68),
                );
            }
            (GraphStyle::OpposingWmnet, ScaleType::Logarithmic) => {
                let log_marks = [10_000.0, 1_000_000.0, 100_000_000.0];
                let mut last_rx_y: Option<f32> = None;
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
                    if let Some(prev_y) = last_rx_y {
                        if (py_rx - prev_y).abs() < 12.0 {
                            continue;
                        }
                    }
                    last_rx_y = Some(py_rx);
                    self.stroke_line(
                        plot_left,
                        py_rx,
                        plot_right,
                        py_rx,
                        pal.grid_line,
                        1.0,
                        true,
                    );
                    self.stroke_line(
                        plot_left,
                        py_tx,
                        plot_right,
                        py_tx,
                        pal.grid_line,
                        1.0,
                        true,
                    );
                    let lbl = format!("log {:>7}", short_bps(mark));
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py_rx - 5.0, 10.0, pal.rx_text);
                    self.draw_text(&lbl, yaxis_rect.x + 5.0, py_tx - 5.0, 10.0, pal.tx_text);
                }
                self.stroke_line(
                    plot_left,
                    mid_y,
                    plot_right,
                    mid_y,
                    pal.ceil_line,
                    1.5,
                    false,
                );
                let lbl = format!("100% {:>6}", short_bps(ceil_bps));
                self.draw_text(&lbl, yaxis_rect.x + 5.0, mid_y - 5.0, 10.5, (239, 68, 68));
            }
        }

        // Grilla vertical de tiempo real (ventana fija de 300 s alineada al borde derecho)
        const WINDOW_SECS: f32 = (HISTORY_LEN - 1) as f32;
        let latest_ts = iface.window_ref_ts();
        for mins_ago in 0..=5usize {
            let age_s = (mins_ago * 60) as f32;
            let px = plot_right - (age_s / WINDOW_SECS) * plot_w;
            if mins_ago > 0 && mins_ago < 5 {
                self.stroke_line(px, plot_top, px, plot_bottom, pal.grid_line, 1.0, true);
            }
            let t_lbl = if mins_ago == 0 {
                "0m".to_string()
            } else {
                format!("-{}m", mins_ago)
            };
            let lbl_w = self.measure_text(&t_lbl, 10.5);
            let max_lbl_x = (plot_right - lbl_w).max(plot_left);
            let lbl_x = (px - lbl_w * 0.5).clamp(plot_left, max_lbl_x);
            self.draw_text(&t_lbl, lbl_x, plot_bottom + 2.0, 10.5, pal.text_muted);
        }

        if let Some(ref_ts) = latest_ts {
            const MAX_SAMPLE_GAP_SECS: f64 = 3.0;
            let mut rx_segs: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut tx_segs: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut hd_segs: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut prev_ts: Option<crate::collector::BootInstant> = None;
            let mut prev_hd_ts: Option<crate::collector::BootInstant> = None;

            for sample in &iface.history {
                let Some(ts) = sample.timestamp else {
                    continue;
                };
                let age_f64 = ref_ts.saturating_duration_since(ts).as_secs_f64();
                if age_f64 >= HISTORY_WINDOW_SECS {
                    continue;
                }
                let start_new_seg = prev_ts
                    .map(|p| ts.saturating_duration_since(p).as_secs_f64() > MAX_SAMPLE_GAP_SECS)
                    .unwrap_or(true);
                if start_new_seg {
                    rx_segs.push(Vec::new());
                    tx_segs.push(Vec::new());
                }
                prev_ts = Some(ts);

                let age_s = age_f64 as f32;
                let px = plot_right - (age_s / WINDOW_SECS) * plot_w;
                let rx_ratio = match scale_type {
                    ScaleType::Linear => (sample.rx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.rx_bps, ceil_bps),
                };
                let tx_ratio = match scale_type {
                    ScaleType::Linear => (sample.tx_bps / ceil_bps).clamp(0.0, 1.0) as f32,
                    ScaleType::Logarithmic => calc_log_ratio(sample.tx_bps, ceil_bps),
                };
                let hd_ratio = match scale_type {
                    ScaleType::Linear => {
                        ((sample.rx_bps + sample.tx_bps) / ceil_bps).clamp(0.0, 1.0) as f32
                    }
                    ScaleType::Logarithmic => {
                        calc_log_ratio(sample.rx_bps + sample.tx_bps, ceil_bps)
                    }
                };

                match style {
                    GraphStyle::ClassicMrtg => {
                        rx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, plot_top + plot_h * (1.0 - rx_ratio)));
                        tx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, plot_top + plot_h * (1.0 - tx_ratio)));
                        if sample.uses_shared_medium {
                            let start_new_hd = prev_hd_ts
                                .map(|p| {
                                    ts.saturating_duration_since(p).as_secs_f64()
                                        > MAX_SAMPLE_GAP_SECS
                                })
                                .unwrap_or(true);
                            if start_new_hd {
                                hd_segs.push(Vec::new());
                            }
                            prev_hd_ts = Some(ts);
                            hd_segs
                                .last_mut()
                                .unwrap()
                                .push((px, plot_top + plot_h * (1.0 - hd_ratio)));
                        } else {
                            prev_hd_ts = None;
                        }
                    }
                    GraphStyle::OpposingWmnet => {
                        // RX cae desde el techo hacia el centro (mitad superior, sin superponerse con TX)
                        rx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, plot_top + rx_ratio * half_h));
                        // TX sube desde el suelo hacia el centro (mitad inferior)
                        tx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, plot_bottom - tx_ratio * half_h));
                    }
                }
            }

            if show_hd_curve {
                for hd_pts in &hd_segs {
                    if hd_pts.len() >= 2 {
                        self.fill_area_under_curve(hd_pts, plot_bottom, pal.hd_fill);
                        self.stroke_polyline(hd_pts, pal.hd_stroke, 1.4, true);
                    }
                }
            }
            for (rx_pts, tx_pts) in rx_segs.iter().zip(tx_segs.iter()) {
                if rx_pts.len() >= 2 {
                    match style {
                        GraphStyle::ClassicMrtg => {
                            self.fill_area_under_curve(rx_pts, plot_bottom, pal.rx_fill);
                            self.stroke_polyline(rx_pts, pal.rx_stroke, 1.6, false);
                            self.stroke_polyline(tx_pts, pal.tx_stroke, 1.8, false);
                        }
                        GraphStyle::OpposingWmnet => {
                            // RX: relleno hacia el techo (top)
                            self.fill_area_from_top(rx_pts, plot_top, pal.rx_fill);
                            self.stroke_polyline(rx_pts, pal.rx_stroke, 1.6, false);
                            // TX: relleno hacia el suelo (bottom)
                            self.fill_area_under_curve(tx_pts, plot_bottom, pal.tx_fill);
                            self.stroke_polyline(tx_pts, pal.tx_stroke, 1.8, false);
                        }
                    }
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
                self.stroke_line(
                    plot_right - 70.0,
                    py_rx_peak,
                    plot_right,
                    py_rx_peak,
                    pal.rx_stroke,
                    2.0,
                    false,
                );
                let peak_bg = Color::from_rgba(
                    pal.plot_bg.red(),
                    pal.plot_bg.green(),
                    pal.plot_bg.blue(),
                    0.84,
                )
                .unwrap_or(pal.plot_bg);
                let rx_lbl = format!("▲ Peak {}", short_bps(iface.rx_peak_hold_bps));
                let rx_lbl_w = self.measure_text(&rx_lbl, 9.5);
                let rx_lbl_y = if py_rx_peak - 11.0 < plot_top {
                    (py_rx_peak + 2.0).min(plot_bottom - 11.0)
                } else {
                    py_rx_peak - 10.0
                };
                self.fill_rect(
                    plot_right - 70.0,
                    rx_lbl_y - 1.0,
                    (rx_lbl_w + 4.0).min(70.0),
                    11.0,
                    peak_bg,
                );
                self.draw_text(&rx_lbl, plot_right - 68.0, rx_lbl_y, 9.5, pal.rx_text);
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
                self.stroke_line(
                    plot_right - 145.0,
                    py_tx_peak,
                    plot_right - 75.0,
                    py_tx_peak,
                    pal.tx_stroke,
                    2.0,
                    false,
                );
                let peak_bg = Color::from_rgba(
                    pal.plot_bg.red(),
                    pal.plot_bg.green(),
                    pal.plot_bg.blue(),
                    0.84,
                )
                .unwrap_or(pal.plot_bg);
                let tx_lbl = format!("▲ Peak {}", short_bps(iface.tx_peak_hold_bps));
                let tx_lbl_w = self.measure_text(&tx_lbl, 9.5);
                let tx_lbl_y = if py_tx_peak - 11.0 < plot_top {
                    (py_tx_peak + 2.0).min(plot_bottom - 11.0)
                } else {
                    py_tx_peak - 10.0
                };
                self.fill_rect(
                    plot_right - 145.0,
                    tx_lbl_y - 1.0,
                    (tx_lbl_w + 4.0).min(70.0),
                    11.0,
                    peak_bg,
                );
                self.draw_text(&tx_lbl, plot_right - 143.0, tx_lbl_y, 9.5, pal.tx_text);
            }
        }

        self.stroke_rect(plot_left, plot_top, plot_w, plot_h, pal.card_border, 1.0);

        // Cursor de mira e inspección en pausa (Time-Freeze Crosshair sobre eje de tiempo real)
        if !is_minimal && freeze_state.is_frozen {
            if let Some((mx, my)) = freeze_state.hover_pos {
                if mx >= plot_left && mx <= plot_right && my >= plot_top && my <= plot_bottom {
                    let crosshair_col = Color::from_rgba8(
                        pal.text_accent.0,
                        pal.text_accent.1,
                        pal.text_accent.2,
                        230,
                    );
                    self.stroke_line(mx, plot_top, mx, plot_bottom, crosshair_col, 1.2, true);
                    let target_age_s = ((plot_right - mx) / plot_w).clamp(0.0, 1.0) * WINDOW_SECS;

                    let matched = latest_ts.and_then(|ref_ts| {
                        let oldest_age = iface
                            .history
                            .iter()
                            .filter_map(|s| s.timestamp)
                            .map(|ts| ref_ts.saturating_duration_since(ts).as_secs_f32())
                            .fold(0.0_f32, f32::max);
                        if target_age_s > oldest_age + 0.75 {
                            return None;
                        }
                        iface
                            .history
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, s)| {
                                let ts = s.timestamp?;
                                let age_f64 = ref_ts.saturating_duration_since(ts).as_secs_f64();
                                if age_f64 >= HISTORY_WINDOW_SECS {
                                    return None;
                                }
                                let age = age_f64 as f32;
                                let dist = (age - target_age_s).abs();
                                if dist > 2.0 {
                                    return None;
                                }
                                Some((idx, s, age, dist))
                            })
                            .min_by(|a, b| {
                                a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal)
                            })
                    });

                    if let Some((_, sample, age_s, _)) = matched {
                        let sec_ago = age_s.round() as u64;
                        let sample_ceil = iface.sample_ceiling_bps(scale_mode, sample);
                        let ceil_changed = (sample_ceil - ceil_bps).abs() > 1.0;
                        let tip_w = if ceil_changed { 210.0 } else { 185.0 };
                        let tip_h = if ceil_changed { 70.0 } else { 56.0 };
                        let tip_x = if mx + 8.0 + tip_w <= plot_right - 4.0 {
                            mx + 8.0
                        } else {
                            (mx - tip_w - 8.0).max(plot_left + 4.0)
                        };
                        let min_tip_y = plot_top + 4.0;
                        let max_tip_y = (plot_bottom - tip_h - 4.0).max(min_tip_y);
                        let tip_y = (my - tip_h * 0.5).clamp(min_tip_y, max_tip_y);

                        self.fill_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_bg);
                        self.stroke_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_border, 1.2);
                        let time_hdr = if sec_ago == 0 {
                            "Ahora".to_string()
                        } else {
                            format!("Hace {}s", sec_ago)
                        };
                        self.draw_text(&time_hdr, tip_x + 6.0, tip_y + 4.0, 11.0, pal.text_accent);
                        self.draw_text(
                            &format!(
                                "RX: {:>9} ({:>4.1}%)",
                                format_bps(sample.rx_bps),
                                (sample.rx_bps / sample_ceil) * 100.0
                            ),
                            tip_x + 6.0,
                            tip_y + 19.0,
                            11.0,
                            pal.rx_text,
                        );
                        self.draw_text(
                            &format!(
                                "TX: {:>9} ({:>4.1}%)",
                                format_bps(sample.tx_bps),
                                (sample.tx_bps / sample_ceil) * 100.0
                            ),
                            tip_x + 6.0,
                            tip_y + 34.0,
                            11.0,
                            pal.tx_text,
                        );
                        if ceil_changed {
                            self.draw_text(
                                &format!("Ref. en ese inst.: {}", format_bps(sample_ceil)),
                                tip_x + 6.0,
                                tip_y + 50.0,
                                10.0,
                                pal.text_muted,
                            );
                        }
                    } else {
                        let tip_w = 160.0;
                        let tip_h = 24.0;
                        let tip_x = if mx + 8.0 + tip_w <= plot_right - 4.0 {
                            mx + 8.0
                        } else {
                            (mx - tip_w - 8.0).max(plot_left + 4.0)
                        };
                        let min_tip_y = plot_top + 4.0;
                        let max_tip_y = (plot_bottom - tip_h - 4.0).max(min_tip_y);
                        let tip_y = (my - 12.0).clamp(min_tip_y, max_tip_y);
                        self.fill_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_bg);
                        self.stroke_rect(tip_x, tip_y, tip_w, tip_h, pal.popup_border, 1.2);
                        self.draw_text(
                            "Sin datos en este instante",
                            tip_x + 6.0,
                            tip_y + 6.0,
                            10.5,
                            pal.text_muted,
                        );
                    }
                }
            }
        }

        let (rx_max, rx_avg, rx_cur) = iface.stats_rx();
        let (tx_max, tx_avg, tx_cur) = iface.stats_tx();
        let fmt_cur = |val: f64| -> (String, String, String) {
            if iface.last_sample_valid {
                let pct = (val / ceil_bps) * 100.0;
                (
                    format_bps(val),
                    format!("{:>5.1}%", pct),
                    format!("{:>4.1}%", pct),
                )
            } else {
                ("N/D".to_string(), "  N/D".to_string(), " N/D".to_string())
            }
        };
        let (rx_cur_s, rx_cur_p5, rx_cur_p4) = fmt_cur(rx_cur);
        let (tx_cur_s, tx_cur_p5, tx_cur_p4) = fmt_cur(tx_cur);

        let avail_leg_w = (x + w - plot_left - 8.0).max(120.0);
        let leg_font = if avail_leg_w < 420.0 { 11.0 } else { 12.0 };
        let leg_y1 = plot_bottom + 13.0;
        let rx_full = format!(
            "■ RX (Bajada):    Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({})",
            format_bps(rx_max),
            (rx_max / ceil_bps) * 100.0,
            format_bps(rx_avg),
            (rx_avg / ceil_bps) * 100.0,
            rx_cur_s,
            rx_cur_p5,
        );
        let rx_line = if self.measure_text(&rx_full, leg_font) <= avail_leg_w {
            rx_full
        } else {
            let rx_med = format!(
                "■ RX: Act {:>9} ({})  Máx {:>9}  Prom {:>9}",
                rx_cur_s,
                rx_cur_p4,
                format_bps(rx_max),
                format_bps(rx_avg),
            );
            if self.measure_text(&rx_med, leg_font) <= avail_leg_w {
                rx_med
            } else {
                format!(
                    "■ RX: {:>9} ({})  Máx {:>9}",
                    rx_cur_s,
                    rx_cur_p4,
                    format_bps(rx_max),
                )
            }
        };
        self.draw_text(&rx_line, plot_left, leg_y1, leg_font, pal.rx_text);

        let leg_y2 = leg_y1 + 13.0;
        let tx_full = format!(
            "━ TX (Subida):    Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({})",
            format_bps(tx_max),
            (tx_max / ceil_bps) * 100.0,
            format_bps(tx_avg),
            (tx_avg / ceil_bps) * 100.0,
            tx_cur_s,
            tx_cur_p5,
        );
        let tx_line = if self.measure_text(&tx_full, leg_font) <= avail_leg_w {
            tx_full
        } else {
            let tx_med = format!(
                "━ TX: Act {:>9} ({})  Máx {:>9}  Prom {:>9}",
                tx_cur_s,
                tx_cur_p4,
                format_bps(tx_max),
                format_bps(tx_avg),
            );
            if self.measure_text(&tx_med, leg_font) <= avail_leg_w {
                tx_med
            } else {
                format!(
                    "━ TX: {:>9} ({})  Máx {:>9}",
                    tx_cur_s,
                    tx_cur_p4,
                    format_bps(tx_max),
                )
            }
        };
        self.draw_text(&tx_line, plot_left, leg_y2, leg_font, pal.tx_text);

        if show_hd_curve {
            let (hd_max, hd_avg, hd_cur) = iface.stats_total_half_duplex();
            let (hd_cur_s, hd_cur_p5, hd_cur_p4) = if iface.uses_shared_medium() {
                fmt_cur(hd_cur)
            } else {
                ("N/D".to_string(), "  N/D".to_string(), " N/D".to_string())
            };
            let leg_y3 = leg_y2 + 13.0;
            let hd_full = format!(
                "┈ Canal (RX+TX):  Máx: {:>10} ({:>5.1}%)   Prom: {:>10} ({:>5.1}%)   Actual: {:>10} ({})  [Half-Duplex]",
                format_bps(hd_max),
                (hd_max / ceil_bps) * 100.0,
                format_bps(hd_avg),
                (hd_avg / ceil_bps) * 100.0,
                hd_cur_s,
                hd_cur_p5,
            );
            let hd_line = if self.measure_text(&hd_full, leg_font) <= avail_leg_w {
                hd_full
            } else {
                format!(
                    "┈ RX+TX: {:>9} ({})  Máx {:>9}",
                    hd_cur_s,
                    hd_cur_p4,
                    format_bps(hd_max),
                )
            };
            self.draw_text(&hd_line, plot_left, leg_y3, leg_font, pal.hd_text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_processes_drawer(
        &mut self,
        top_processes: &[ProcessNetInfo],
        process_status: ProcessQueryStatus,
        ip_map_available: bool,
        filter_iface: Option<&str>,
        procs_post_pause: bool,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pal: &Palette,
    ) {
        self.fill_rect(x, y, w, h, pal.popup_bg);
        self.stroke_rect(x, y, w, h, pal.popup_border, 1.2);

        let max_title_w = (w - 20.0).max(80.0);
        let max_body_w = (w - 24.0).max(80.0);

        let post_tag = if procs_post_pause {
            " [actuales, post-pausa]"
        } else {
            ""
        };
        #[cfg(windows)]
        let (proc_src_long, proc_src_short) = ("IP Helper", "API");
        #[cfg(not(windows))]
        let (proc_src_long, proc_src_short) = ("ss -tupn", "ss");
        let title_full = match filter_iface {
            Some(name) => format!(
                "⚡ Procesos y Sockets Activos ({}){} — [P] ocultar",
                name, post_tag
            ),
            None => format!(
                "⚡ Procesos y Sockets Activos ({}){} — [P] ocultar",
                proc_src_long, post_tag
            ),
        };
        let title = if self.measure_text(&title_full, 11.5) <= max_title_w {
            title_full
        } else {
            let short_post = if procs_post_pause {
                " [post-pausa]"
            } else {
                ""
            };
            let title_short = match filter_iface {
                Some(name) => format!("⚡ Procesos ({}){} — [P]", name, short_post),
                None => format!("⚡ Procesos ({}){} — [P]", proc_src_short, short_post),
            };
            self.fit_text_to_width(&title_short, 11.5, max_title_w)
        };
        self.draw_text(&title, x + 10.0, y + 6.0, 11.5, pal.text_accent);
        self.stroke_line(
            x + 6.0,
            y + 22.0,
            x + w - 6.0,
            y + 22.0,
            pal.card_border,
            1.0,
            false,
        );

        match process_status {
            ProcessQueryStatus::Loading => {
                #[cfg(windows)]
                let loading_txt = "Consultando sockets activos (IP Helper API)...";
                #[cfg(not(windows))]
                let loading_txt = "Consultando sockets activos (ss -tupn)...";
                let msg = self.fit_text_to_width(loading_txt, 11.0, max_body_w);
                self.draw_text(&msg, x + 12.0, y + 36.0, 11.0, pal.text_muted);
                return;
            }
            ProcessQueryStatus::SsMissing => {
                let msg = self.fit_text_to_width(
                    "No se encontró 'ss' (paquete iproute2) en el sistema.",
                    11.0,
                    max_body_w,
                );
                self.draw_text(&msg, x + 12.0, y + 36.0, 11.0, pal.text_alert);
                return;
            }
            ProcessQueryStatus::SsFailed => {
                #[cfg(windows)]
                let failed_txt = "Error al consultar tablas TCP/UDP de Windows (IP Helper API).";
                #[cfg(not(windows))]
                let failed_txt = "Error al ejecutar 'ss -tupn' (verificá permisos o iproute2).";
                let msg = self.fit_text_to_width(failed_txt, 11.0, max_body_w);
                self.draw_text(&msg, x + 12.0, y + 36.0, 11.0, pal.text_alert);
                return;
            }
            ProcessQueryStatus::Ready => {}
        }

        if let Some(name) = filter_iface {
            if !ip_map_available {
                #[cfg(windows)]
                let raw = format!(
                    "No se pudo filtrar sockets por {} (falló GetAdaptersAddresses).",
                    name
                );
                #[cfg(not(windows))]
                let raw = format!(
                    "No se pudo filtrar sockets por {} ('ip' no disponible o falló).",
                    name
                );
                let msg = self.fit_text_to_width(&raw, 11.0, max_body_w);
                self.draw_text(&msg, x + 12.0, y + 36.0, 11.0, pal.text_alert);
                return;
            }
        }

        let visible: Vec<&ProcessNetInfo> = top_processes
            .iter()
            .filter(|p| match filter_iface {
                Some(name) => p.ifaces.iter().any(|i| i == name),
                None => true,
            })
            .take(4)
            .collect();

        if visible.is_empty() {
            let raw = match filter_iface {
                Some(name) => format!("No hay sockets TCP/UDP activos detectados en {}.", name),
                None => "No hay sockets TCP/UDP con procesos activos detectados en este momento."
                    .to_string(),
            };
            let empty_msg = self.fit_text_to_width(&raw, 11.0, max_body_w);
            self.draw_text(&empty_msg, x + 12.0, y + 36.0, 11.0, pal.text_muted);
            return;
        }

        let mut py = y + 26.0;
        let max_line_chars = ((w - 20.0) / 6.6).floor().max(42.0) as usize;
        for proc in visible {
            let ambiguous = filter_iface.is_some() && proc.ifaces.len() > 1;
            let row = if ambiguous {
                format!(
                    "~{}",
                    format_process_row(proc, max_line_chars.saturating_sub(1))
                )
            } else {
                format_process_row(proc, max_line_chars)
            };
            self.draw_text(&row, x + 10.0, py, 11.0, pal.text_primary);
            py += 16.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_mini_desklet(
        &mut self,
        iface: &InterfaceData,
        scale_mode: ScaleMode,
        scale_type: ScaleType,
        pal: &Palette,
        style: GraphStyle,
        is_minimal: bool,
        is_frozen: bool,
    ) {
        let w = self.pixmap.width() as f32;
        let h = self.pixmap.height() as f32;

        self.fill_rect(0.0, 0.0, w, h, pal.card_bg);
        self.stroke_rect(0.0, 0.0, w, h, pal.card_border, 1.5);

        let head_x = if is_minimal {
            8.0
        } else {
            let rx_active = iface.last_sample_valid
                && (iface.rx_packets_delta > 0
                    || iface.history.back().map(|s| s.rx_bps).unwrap_or(0.0) > 1000.0);
            let tx_active = iface.last_sample_valid
                && (iface.tx_packets_delta > 0
                    || iface.history.back().map(|s| s.tx_bps).unwrap_or(0.0) > 1000.0);
            self.fill_led(
                12.0,
                10.0,
                3.5,
                if rx_active {
                    pal.led_rx_on
                } else {
                    pal.led_rx_off
                },
                rx_active,
            );
            self.fill_led(
                22.0,
                10.0,
                3.5,
                if tx_active {
                    pal.led_tx_on
                } else {
                    pal.led_tx_off
                },
                tx_active,
            );
            32.0
        };

        let phy_max = iface.tx_phy_mbps.max(iface.rx_phy_mbps);
        let head = if !iface.is_up {
            format!("{} (DOWN)", iface.name)
        } else if phy_max > 0.0 {
            format!("{} ({:.0}M)", iface.name, phy_max)
        } else {
            iface.name.clone()
        };
        let ceil_bps = iface.effective_ceiling_bps(scale_mode);
        let using_unknown_phy = !iface.speed_known
            && matches!(
                scale_mode,
                ScaleMode::UnscaledPhy100 | ScaleMode::UnscaledGoodput65
            );
        let ceil_prefix = if using_unknown_phy { "100%:~" } else { "100%:" };
        let ceil_tag = if is_frozen {
            format!("[||] {}{}", ceil_prefix, short_bps(ceil_bps))
        } else {
            format!("{}{}", ceil_prefix, short_bps(ceil_bps))
        };
        let ctag_w = self.measure_text(&ceil_tag, 10.0);
        let ctag_x = (w - ctag_w - 8.0).max(head_x + 40.0);
        let max_head_chars = (((ctag_x - head_x - 6.0).max(24.0)) / 6.9).floor() as usize;
        self.draw_text(
            &truncate_str(&head, max_head_chars.max(4)),
            head_x,
            4.0,
            11.5,
            pal.text_primary,
        );
        self.draw_text(
            &ceil_tag,
            w - ctag_w - 8.0,
            4.0,
            10.0,
            if is_frozen {
                pal.text_alert
            } else {
                pal.text_accent
            },
        );

        let sp_left = 8.0;
        let sp_right = w - 8.0;
        let sp_top = 22.0;
        let sp_bottom = h - 26.0;
        let sp_w = sp_right - sp_left;
        let sp_h = sp_bottom - sp_top;
        let sp_half_h = sp_h * 0.5;

        self.fill_rect(sp_left, sp_top, sp_w, sp_h, pal.plot_bg);
        if style == GraphStyle::OpposingWmnet {
            self.stroke_line(
                sp_left,
                sp_top + sp_half_h,
                sp_right,
                sp_top + sp_half_h,
                pal.grid_line,
                1.0,
                true,
            );
        }
        self.stroke_rect(sp_left, sp_top, sp_w, sp_h, pal.card_border, 1.0);

        const WINDOW_SECS: f32 = (HISTORY_LEN - 1) as f32;
        const MAX_SAMPLE_GAP_SECS: f64 = 3.0;
        if let Some(ref_ts) = iface.window_ref_ts() {
            let mut rx_segs: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut tx_segs: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut prev_ts: Option<crate::collector::BootInstant> = None;
            for sample in &iface.history {
                let Some(ts) = sample.timestamp else {
                    continue;
                };
                let age_f64 = ref_ts.saturating_duration_since(ts).as_secs_f64();
                if age_f64 >= HISTORY_WINDOW_SECS {
                    continue;
                }
                let start_new_seg = prev_ts
                    .map(|p| ts.saturating_duration_since(p).as_secs_f64() > MAX_SAMPLE_GAP_SECS)
                    .unwrap_or(true);
                if start_new_seg {
                    rx_segs.push(Vec::new());
                    tx_segs.push(Vec::new());
                }
                prev_ts = Some(ts);

                let age_s = age_f64 as f32;
                let px = sp_right - (age_s / WINDOW_SECS) * sp_w;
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
                        rx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, sp_top + sp_h * (1.0 - rx_r)));
                        tx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, sp_top + sp_h * (1.0 - tx_r)));
                    }
                    GraphStyle::OpposingWmnet => {
                        rx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, sp_top + rx_r * sp_half_h));
                        tx_segs
                            .last_mut()
                            .unwrap()
                            .push((px, sp_bottom - tx_r * sp_half_h));
                    }
                }
            }

            for (rx_pts, tx_pts) in rx_segs.iter().zip(tx_segs.iter()) {
                if rx_pts.len() >= 2 {
                    match style {
                        GraphStyle::ClassicMrtg => {
                            self.fill_area_under_curve(rx_pts, sp_bottom, pal.rx_fill);
                            self.stroke_polyline(rx_pts, pal.rx_stroke, 1.2, false);
                            self.stroke_polyline(tx_pts, pal.tx_stroke, 1.4, false);
                        }
                        GraphStyle::OpposingWmnet => {
                            self.fill_area_from_top(rx_pts, sp_top, pal.rx_fill);
                            self.stroke_polyline(rx_pts, pal.rx_stroke, 1.2, false);
                            self.fill_area_under_curve(tx_pts, sp_bottom, pal.tx_fill);
                            self.stroke_polyline(tx_pts, pal.tx_stroke, 1.4, false);
                        }
                    }
                }
            }
        }

        let (_, _, rx_cur) = iface.stats_rx();
        let (_, _, tx_cur) = iface.stats_tx();
        let foot = if iface.last_sample_valid {
            format!(
                "↓ {:>7}  ↑ {:>7}  [M]",
                format_bps(rx_cur),
                format_bps(tx_cur)
            )
        } else {
            "↓     N/D  ↑     N/D  [M]".to_string()
        };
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
        let item_h =
            ((win_h - header_h - footer_h - 8.0) / (presets.len() as f32)).clamp(15.0, 20.0);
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
            let glow_col =
                Color::from_rgba(color.red(), color.green(), color.blue(), 0.35).unwrap_or(color);
            self.fill_rect(
                cx - r - 2.0,
                cy - r - 2.0,
                (r + 2.0) * 2.0,
                (r + 2.0) * 2.0,
                glow_col,
            );
        }
        self.fill_rect(cx - r, cy - r, r * 2.0, r * 2.0, color);
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if let Some(rect) = Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = false;
            self.pixmap
                .fill_rect(rect, &paint, Transform::identity(), None);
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

    #[allow(clippy::too_many_arguments)]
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

    fn fit_text_to_width(&self, text: &str, px_size: f32, max_w: f32) -> String {
        if self.measure_text(text, px_size) <= max_w {
            return text.to_string();
        }
        let mut limit = text.chars().count();
        let mut fitted = text.to_string();
        while limit > 4 && self.measure_text(&fitted, px_size) > max_w {
            limit -= 1;
            fitted = truncate_str(text, limit);
        }
        fitted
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
            let glyph =
                glyph_id.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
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
                        data[idx + 1] =
                            ((rgb.1 as f32) * alpha + (data[idx + 1] as f32) * inv) as u8;
                        data[idx + 2] =
                            ((rgb.2 as f32) * alpha + (data[idx + 2] as f32) * inv) as u8;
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
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            dst_chunk[0] = src_chunk[2]; // B
            dst_chunk[1] = src_chunk[1]; // G
            dst_chunk[2] = src_chunk[0]; // R
            dst_chunk[3] = 255; // A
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
    if max_len == 0 {
        return String::new();
    }
    if s.chars().count() > max_len {
        let truncated: String = s.chars().take(max_len.saturating_sub(1)).collect();
        format!("{}…", truncated)
    } else {
        s.to_string()
    }
}

/// Trunca una dirección `host:puerto` preservando el `:puerto` cuando cabe en `max_len`
fn truncate_endpoint(ep: &str, max_len: usize) -> String {
    if ep.chars().count() <= max_len {
        return ep.to_string();
    }
    if let Some((host, port)) = ep.rsplit_once(':') {
        let suffix = format!(":{}", port);
        let suffix_len = suffix.chars().count();
        if suffix_len + 2 <= max_len {
            let host_budget = max_len - suffix_len - 1;
            let host_trunc: String = host.chars().take(host_budget).collect();
            return format!("{}…{}", host_trunc, suffix);
        }
    }
    truncate_str(ep, max_len)
}

/// Formatea una fila del cajón de procesos con columnas fijas y alineadas al espacio disponible
fn format_process_row(proc: &ProcessNetInfo, max_chars: usize) -> String {
    if max_chars < 82 {
        // Modo angosto (ej. 420 px hasta anchos intermedios): omitir PID y usar ancho fijo de 12 chars para el estado
        let comm_w = 9usize;
        let state_w = 12usize;
        let state_tag = format!("[{}]", truncate_str(&proc.state, state_w - 2));
        // "{:<3} {:<9} {:<ep}->{:<ep} {:<12}" -> 3 + 1 + 9 + 1 + 2 + 1 + 12 = 29
        let ep_w = (max_chars.saturating_sub(17 + state_w) / 2).max(10);
        format!(
            "{:<3} {:<comm_w$} {:<ep_w$}->{:<ep_w$} {:<state_w$}",
            truncate_str(&proc.proto, 3),
            truncate_str(&proc.comm, comm_w),
            truncate_endpoint(&proc.local, ep_w),
            truncate_endpoint(&proc.peer, ep_w),
            state_tag,
        )
    } else {
        // Reservar 11 chars para PID (soporta hasta 7 dígitos: "PID 4194304")
        let pid_str = proc
            .pid
            .map(|p| format!("PID {:>7}", p))
            .unwrap_or_else(|| "           ".to_string());
        let comm_w = 14usize;
        // Ancho fijo de 12 chars para el estado: entran [CLOSE-WAIT], [FIN-WAIT-1], [FIN-WAIT-2], [TIME-WAIT] completos
        let state_w = 12usize;
        let state_tag = format!("[{}]", truncate_str(&proc.state, state_w - 2));
        // "{:<4} {:<11} {:<14}  {:<ep} -> {:<ep} {:<12}" -> 38 + 12 = 50
        let ep_w = (max_chars.saturating_sub(38 + state_w) / 2).clamp(16, 44);
        format!(
            "{:<4} {:<11} {:<comm_w$}  {:<ep_w$} -> {:<ep_w$} {:<state_w$}",
            truncate_str(&proc.proto, 4),
            pid_str,
            truncate_str(&proc.comm, comm_w),
            truncate_endpoint(&proc.local, ep_w),
            truncate_endpoint(&proc.peer, ep_w),
            state_tag,
        )
    }
}

fn short_bps(bps: f64) -> String {
    if bps >= 999_950_000.0 {
        format!("{:.1}G", bps / 1_000_000_000.0)
    } else if bps >= 999_500.0 {
        format!("{:.1}M", bps / 1_000_000.0)
    } else if bps >= 999.5 {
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
        '✓' => '+',
        '↕' => '|',
        _ => return gid,
    };
    font.glyph_id(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dummy_iface(name: &str) -> InterfaceData {
        let mut iface = InterfaceData::new(name.to_string(), 0, 0, 0, 0);
        iface.is_up = true;
        iface.negotiated_bps = 1_000_000_000.0;
        iface.tx_phy_mbps = 1000.0;
        iface.rx_phy_mbps = 1000.0;
        iface.speed_known = true;
        iface
    }

    #[test]
    fn test_cards_with_process_drawer_no_overlap() {
        for n in 1..=4usize {
            let owned: Vec<InterfaceData> = (0..n)
                .map(|i| make_dummy_iface(&format!("eth{i}")))
                .collect();
            let refs: Vec<&InterfaceData> = owned.iter().collect();

            for show_procs in [false, true] {
                let h = ideal_window_height(n, show_procs);
                let mut renderer = MrtgRenderer::new(880, h);
                let popup = ScalePopupState::new();
                let mut scroll_offset = 0usize;

                renderer.render(
                    &refs,
                    ScaleMode::UnscaledPhy100,
                    ScaleType::Linear,
                    ThemeMode::DarkMrtg,
                    GraphStyle::ClassicMrtg,
                    true,
                    "Interfaces activas",
                    None,
                    &popup,
                    FreezeState::default(),
                    &[],
                    ProcessQueryStatus::Ready,
                    true,
                    show_procs,
                    false,
                    false,
                    &mut scroll_offset,
                );

                assert_eq!(
                    renderer.card_hitboxes.len(),
                    n,
                    "Deben dibujarse las {n} tarjetas (show_procs={show_procs}, h={h})"
                );

                if show_procs {
                    let drawer_y = h as f32 - PROCESS_DRAWER_HEIGHT - 2.0;
                    for (rect, name) in &renderer.card_hitboxes {
                        assert!(
                            rect.y + rect.h <= drawer_y + 0.1,
                            "La tarjeta {name} (bottom={}) se superpone con el cajón (drawer_y={drawer_y}) para n={n}",
                            rect.y + rect.h
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_empty_interfaces_renders_popup_and_drawer() {
        let h = ideal_window_height(1, true);
        let mut renderer = MrtgRenderer::new(880, h);
        let mut popup = ScalePopupState::new();
        popup.is_open = true;
        popup.anchor_y = 40.0;
        let mut scroll_offset = 0usize;

        renderer.render(
            &[],
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Interfaces activas",
            None,
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            true,
            false,
            false,
            &mut scroll_offset,
        );

        assert!(
            renderer.popup_box_hitbox.is_some(),
            "El menú de escala abierto debe renderizarse y registrar popup_box_hitbox aunque no haya interfaces"
        );

        // Verificar que la zona del cajón de procesos tenga píxeles distintos del fondo window_bg
        let bg = Palette::for_theme(ThemeMode::DarkMrtg)
            .window_bg
            .to_color_u8();
        let bg_rgba = [bg.red(), bg.green(), bg.blue(), bg.alpha()];
        let drawer_y_start = (h as f32 - PROCESS_DRAWER_HEIGHT - 2.0).max(0.0) as u32;
        let width = renderer.pixmap.width();
        let data = renderer.pixmap.data();

        let mut non_bg_pixels = 0usize;
        for py in drawer_y_start..h {
            for px in 0..width {
                let idx = ((py * width + px) * 4) as usize;
                if data[idx..idx + 4] != bg_rgba {
                    non_bg_pixels += 1;
                }
            }
        }
        assert!(
            non_bg_pixels > 0,
            "La zona del cajón de procesos debe dibujarse con píxeles distintos del fondo incluso sin interfaces"
        );
    }

    #[test]
    fn test_extreme_window_sizes_never_panic() {
        let mut wifi = make_dummy_iface("wlp3s0");
        wifi.is_wifi = true;
        wifi.duplex = crate::collector::DuplexMode::HalfDuplexWifi;
        wifi.ssid = "Café Español 📶".to_string();
        wifi.signal_dbm = Some(-58);
        wifi.is_saturated = true;
        let now = crate::collector::BootInstant::now();
        wifi.history.push_back(crate::collector::TrafficSample {
            rx_bps: 350_000_000.0,
            tx_bps: 120_000_000.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: crate::collector::SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        let refs = vec![&wifi];

        let sizes = [(120u32, 80u32), (270, 125), (420, 251), (880, 464)];
        for (w, h) in sizes {
            let mut renderer = MrtgRenderer::new(w, h);
            let mut popup = ScalePopupState::new();
            popup.is_open = true;
            popup.anchor_y = 40.0;
            let freeze = FreezeState {
                is_frozen: true,
                hover_pos: Some((w as f32 * 0.5, h as f32 * 0.5)),
                procs_post_pause: false,
            };
            for style in [GraphStyle::ClassicMrtg, GraphStyle::OpposingWmnet] {
                for scale_type in [ScaleType::Linear, ScaleType::Logarithmic] {
                    for is_mini in [false, true] {
                        let mut scroll = 0usize;
                        renderer.render(
                            &refs,
                            ScaleMode::UnscaledPhy100,
                            scale_type,
                            ThemeMode::DarkMrtg,
                            style,
                            true,
                            "Interfaces activas",
                            None,
                            &popup,
                            freeze,
                            &[],
                            ProcessQueryStatus::Ready,
                            true,
                            true,
                            is_mini,
                            false,
                            &mut scroll,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_truncate_str_utf8_safe() {
        assert_eq!(truncate_str("España", 6), "España");
        assert_eq!(truncate_str("España", 5), "Espa…");
        assert_eq!(truncate_str("ñññññ", 3), "ññ…");
        assert_eq!(truncate_str("🚀📶🔥⚡", 2), "🚀…");
        assert_eq!(truncate_str("hola", 0), "");
        assert_eq!(short_bps(999_960_000.0), "1.0G");
        assert_eq!(short_bps(999_600.0), "1.0M");
        assert_eq!(short_bps(999.6), "1K");
    }

    #[test]
    fn test_vertical_scroll_clamps_and_slices_cards() {
        let owned: Vec<InterfaceData> = (0..6)
            .map(|i| make_dummy_iface(&format!("eth{i}")))
            .collect();
        let refs: Vec<&InterfaceData> = owned.iter().collect();

        // 700 px sin cajón: entran 3 tarjetas completas (30 + 8 + 3*213 = 677 <= 700)
        let mut renderer = MrtgRenderer::new(880, 700);
        let popup = ScalePopupState::new();
        let mut scroll_offset = 99usize; // por encima de max_scroll (= 6 - 3 = 3)

        renderer.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Interfaces activas",
            None,
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            false,
            false,
            &mut scroll_offset,
        );

        assert_eq!(
            scroll_offset, 3,
            "scroll_offset debe acotarse a max_scroll=3"
        );
        assert_eq!(renderer.card_hitboxes.len(), 3);
        let names: Vec<&str> = renderer
            .card_hitboxes
            .iter()
            .map(|(_, n)| n.as_str())
            .collect();
        assert_eq!(names, vec!["eth3", "eth4", "eth5"]);
    }

    #[test]
    fn test_process_row_preserves_ports_and_fits_420px() {
        let proc_v4 = ProcessNetInfo {
            proto: "tcp".to_string(),
            pid: Some(1234),
            comm: "firefox".to_string(),
            local: "192.168.100.123:54321".to_string(),
            peer: "142.250.218.14:443".to_string(),
            state: "ESTAB".to_string(),
            ifaces: vec!["wlp3s0".to_string()],
            queue_bytes: 0,
        };
        let row_880 = format_process_row(&proc_v4, 127);
        assert!(
            row_880.contains("192.168.100.123:54321"),
            "row_880={row_880}"
        );
        assert!(row_880.contains("[ESTAB]"), "row_880={row_880}");

        // Verificar que CLOSE-WAIT y FIN-WAIT-1/2 no se corten a 880 px y que las flechas queden alineadas
        let mut proc_cw = proc_v4.clone();
        proc_cw.state = "CLOSE-WAIT".to_string();
        let row_cw = format_process_row(&proc_cw, 127);
        assert!(row_cw.contains("[CLOSE-WAIT]"), "row_cw={row_cw}");
        assert_eq!(
            row_880.find(" -> "),
            row_cw.find(" -> "),
            "Las columnas de direcciones deben quedar alineadas entre filas"
        );

        let row_420 = format_process_row(&proc_v4, 58);
        assert!(
            row_420.chars().count() <= 59,
            "A 420 px la fila no debe desbordar: len={} ({row_420})",
            row_420.chars().count()
        );
        assert!(
            row_420.trim_end().ends_with("[ESTAB]"),
            "Debe verse el estado: {row_420}"
        );
        assert!(
            row_420.contains(":54321"),
            "Debe preservar el puerto: {row_420}"
        );

        let mut proc_fw2 = proc_v4.clone();
        proc_fw2.state = "FIN-WAIT-2".to_string();
        let row_420_fw2 = format_process_row(&proc_fw2, 58);
        assert!(
            row_420_fw2.contains("[FIN-WAIT-2]"),
            "A 420 px debe entrar FIN-WAIT-2: {row_420_fw2}"
        );
        assert!(row_420_fw2.chars().count() <= 59);

        let ep_v6 = truncate_endpoint("[2001:db8:85a3::8a2e:370:7334]:443", 22);
        assert!(
            ep_v6.ends_with(":443"),
            "IPv6 debe preservar puerto: {ep_v6}"
        );
        assert!(ep_v6.chars().count() <= 22);

        // PID de 7 dígitos y ancho intermedio exacto (82 chars) sin desbordar ni desalinear
        let mut proc_big_pid = proc_v4.clone();
        proc_big_pid.pid = Some(4_194_304);
        let row_82 = format_process_row(&proc_big_pid, 82);
        assert!(
            row_82.chars().count() <= 82,
            "A 82 chars con PID de 7 dígitos no debe desbordar: len={} ({row_82})",
            row_82.chars().count()
        );
        assert_eq!(
            format_process_row(&proc_v4, 82).find(" -> "),
            row_82.find(" -> "),
            "PID de 4 y 7 dígitos deben quedar alineados"
        );
    }

    #[test]
    fn test_mini_desklet_paused_shows_visual_indicator() {
        let iface = make_dummy_iface("wlp3s0");
        let refs = vec![&iface];
        let popup = ScalePopupState::new();
        let mut scroll = 0usize;

        let mut r_live = MrtgRenderer::new(MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT);
        r_live.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Solo wlp3s0",
            Some("wlp3s0"),
            &popup,
            FreezeState {
                is_frozen: false,
                hover_pos: None,
                procs_post_pause: false,
            },
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            true,
            false,
            &mut scroll,
        );

        let mut r_paused = MrtgRenderer::new(MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT);
        r_paused.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Solo wlp3s0",
            Some("wlp3s0"),
            &popup,
            FreezeState {
                is_frozen: true,
                hover_pos: None,
                procs_post_pause: false,
            },
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            true,
            false,
            &mut scroll,
        );

        // La cabecera del Mini-Desklet (primeras 20 filas) debe diferir al estar pausado ([||])
        let header_bytes = (MINI_DESKLET_WIDTH as usize) * 20 * 4;
        assert_ne!(
            &r_live.x11_bgra_buf[..header_bytes],
            &r_paused.x11_bgra_buf[..header_bytes],
            "Mini-Desklet pausado debe mostrar indicador visual en la cabecera"
        );

        // Mini-Desklet debe respetar scroll_offset
        let iface2 = make_dummy_iface("enp0s31f6");
        let two_refs = vec![&iface, &iface2];
        let mut r_scrolled = MrtgRenderer::new(MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT);
        let mut scroll_1 = 1usize;
        r_scrolled.render(
            &two_refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Interfaces activas",
            None,
            &popup,
            FreezeState {
                is_frozen: false,
                hover_pos: None,
                procs_post_pause: false,
            },
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            true,
            false,
            &mut scroll_1,
        );
        assert_eq!(scroll_1, 1);
        assert_ne!(
            &r_live.x11_bgra_buf[..header_bytes],
            &r_scrolled.x11_bgra_buf[..header_bytes],
            "Mini-Desklet con scroll_offset=1 debe mostrar la segunda interfaz"
        );
    }

    #[test]
    fn test_context_menu_and_toast_render_cleanly() {
        let iface = make_dummy_iface("wlp3s0");
        let refs = vec![&iface];
        let popup = ScalePopupState::new();

        // 1. Modo normal (880x464): el menú contextual registra 7 acciones con SaveScreenshot primera
        let mut r = MrtgRenderer::new(880, 464);
        let mut scroll = 0usize;
        r.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Interfaces activas",
            None,
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            false,
            false,
            &mut scroll,
        );
        let before_overlay = r.x11_bgra_buf.clone();
        let ctx_menu = ContextMenuState {
            is_open: true,
            anchor_x: 820.0,
            anchor_y: 420.0,
        };
        r.draw_context_menu(&ctx_menu, ThemeMode::DarkMrtg, false, false, false);
        assert!(r.context_box_hitbox.is_some());
        assert_eq!(r.context_item_hitboxes.len(), 7);
        assert_eq!(r.context_item_hitboxes[0].1, ContextAction::SaveScreenshot);
        let box_rect = r.context_box_hitbox.unwrap();
        assert!(box_rect.x >= 0.0 && box_rect.x + box_rect.w <= 880.0);
        assert!(box_rect.y >= 0.0 && box_rect.y + box_rect.h <= 464.0);
        assert_ne!(
            before_overlay, r.x11_bgra_buf,
            "El menú contextual debe dibujar sobre el frame"
        );

        // 2. Mini-Desklet (270x125): menú contextual compacto y toast sin pánico ni desborde
        let mut r_mini = MrtgRenderer::new(MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT);
        r_mini.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::ClassicLightMrtg,
            GraphStyle::OpposingWmnet,
            true,
            "Interfaces activas",
            None,
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            true,
            false,
            &mut scroll,
        );
        let mini_clean = r_mini.x11_bgra_buf.clone();
        r_mini.draw_toast(
            "Captura: pulse-net_2026-12-25.png",
            false,
            ThemeMode::ClassicLightMrtg,
        );
        r_mini.draw_context_menu(
            &ContextMenuState {
                is_open: true,
                anchor_x: 200.0,
                anchor_y: 100.0,
            },
            ThemeMode::ClassicLightMrtg,
            true,
            true,
            false,
        );
        assert!(r_mini.context_box_hitbox.is_some());
        assert_eq!(
            r_mini.context_item_hitboxes[0].1,
            ContextAction::SaveScreenshot
        );
        assert_ne!(
            mini_clean, r_mini.x11_bgra_buf,
            "El toast/menú en Mini-Desklet debe dibujarse sobre el frame"
        );
    }

    #[test]
    fn test_historical_half_duplex_curve_survives_switch_to_full_duplex() {
        let now = crate::collector::BootInstant::now();
        let mut tun = make_dummy_iface("tailscale0");
        tun.is_wifi = false;
        tun.duplex = crate::collector::DuplexMode::Virtual;
        // Ahora heredando Ethernet Full-Duplex (uses_shared_medium() == false)
        tun.inherited_duplex = Some(crate::collector::DuplexMode::FullDuplex);
        tun.speed_known = true;
        tun.negotiated_bps = 100_000_000.0;
        tun.last_sample_valid = true;
        tun.history.clear();
        for i in 0..4u64 {
            tun.history.push_back(crate::collector::TrafficSample {
                rx_bps: 30_000_000.0,
                tx_bps: 30_000_000.0,
                negotiated_bps: 100_000_000.0,
                speed_known: true,
                uses_wifi_rules: true,
                uses_shared_medium: true,
                speed_origin: crate::collector::SampleSpeedOrigin::Inherited("wlp3s0".to_string()),
                dt_secs: 1.0,
                timestamp: Some(now - std::time::Duration::from_secs(10 - i)),
            });
        }
        tun.history.push_back(crate::collector::TrafficSample {
            rx_bps: 20_000_000.0,
            tx_bps: 10_000_000.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: crate::collector::SampleSpeedOrigin::Inherited("eth0".to_string()),
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        assert!(!tun.uses_shared_medium());
        assert!(tun.has_shared_medium_in_window());

        let refs = vec![&tun];
        let popup = ScalePopupState::new();
        let mut scroll_on = 0usize;
        let mut r_hd_on = MrtgRenderer::new(880, ideal_window_height(1, false));
        r_hd_on.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            true,
            "Solo tailscale0",
            Some("tailscale0"),
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            false,
            false,
            &mut scroll_on,
        );

        let mut scroll_off = 0usize;
        let mut r_hd_off = MrtgRenderer::new(880, ideal_window_height(1, false));
        r_hd_off.render(
            &refs,
            ScaleMode::UnscaledPhy100,
            ScaleType::Linear,
            ThemeMode::DarkMrtg,
            GraphStyle::ClassicMrtg,
            false,
            "Solo tailscale0",
            Some("tailscale0"),
            &popup,
            FreezeState::default(),
            &[],
            ProcessQueryStatus::Ready,
            true,
            false,
            false,
            false,
            &mut scroll_off,
        );

        assert_ne!(
            r_hd_on.x11_bgra_buf, r_hd_off.x11_bgra_buf,
            "La curva histórica Half-Duplex debe seguir dibujándose tras cambiar a Full-Duplex mientras haya muestras compartidas en ventana"
        );
    }
}
