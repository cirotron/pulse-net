use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::mem;
use std::ptr;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, StretchDIBits,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_F12, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_NUMLOCK, VK_NUMPAD0,
    VK_NUMPAD9, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SPACE, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateIcon, CreateWindowExW, DefWindowProcW, DestroyIcon, DispatchMessageW,
    GetClientRect, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, KillTimer,
    LoadCursorW, LoadImageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA, HICON, HTCAPTION, HWND_NOTOPMOST,
    HWND_TOPMOST, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MINMAXINFO, MSG, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOW, WM_CHAR, WM_CLOSE, WM_CREATE, WM_DESTROY,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};

use crate::collector::{
    normalize_manual_mbps, ordered_interfaces_from, BootInstant, InterfaceData, NetworkCollector,
    ProcessNetInfo, ProcessQueryStatus, ScaleMode, ScaleType, MAX_ISP_MBPS,
};
use crate::renderer::{
    ideal_window_height, max_visible_cards_for_height, ContextAction, ContextMenuState,
    FreezeState, GraphStyle, MrtgRenderer, ScalePopupState, ThemeMode, MINI_DESKLET_HEIGHT,
    MINI_DESKLET_WIDTH,
};
use crate::{count_visible_interfaces, AppConfig, FilterMode, ScreenshotWorker, NORMAL_MIN_WIDTH};

const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 50;
const WM_MOUSELEAVE: u32 = 0x02A3;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn loword(v: usize) -> i16 {
    (v & 0xFFFF) as u16 as i16
}

fn hiword(v: usize) -> i16 {
    ((v >> 16) & 0xFFFF) as u16 as i16
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

fn numlock_on() -> bool {
    unsafe { (GetKeyState(VK_NUMLOCK as i32) as u16 & 0x0001) != 0 }
}

fn create_app_icon() -> HICON {
    let data = crate::icon::ICON_DATA;
    if data.len() < 2 {
        return ptr::null_mut();
    }
    let w = data[0] as usize;
    let h = data[1] as usize;
    if w == 0 || h == 0 || data.len() < 2 + w * h {
        return ptr::null_mut();
    }
    let mut bgra = Vec::with_capacity(w * h * 4);
    for &argb in &data[2..2 + w * h] {
        let a = ((argb >> 24) & 0xFF) as u8;
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        bgra.extend_from_slice(&[b, g, r, a]);
    }
    let and_mask = vec![0u8; w.div_ceil(8) * h];
    unsafe {
        CreateIcon(
            ptr::null_mut(),
            w as i32,
            h as i32,
            1,
            32,
            and_mask.as_ptr(),
            bgra.as_ptr(),
        )
    }
}

fn query_monitor_work_height(hwnd: HWND) -> u32 {
    unsafe {
        if !hwnd.is_null() {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let mut info: MONITORINFO = mem::zeroed();
                info.cbSize = mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut info) != 0 {
                    let h = (info.rcWork.bottom - info.rcWork.top).max(240) as u32;
                    return h.saturating_sub(48).max(200);
                }
            }
        }
        let sh = GetSystemMetrics(SM_CYSCREEN).max(300) as u32;
        sh.saturating_sub(80).max(200)
    }
}

fn client_to_window_size(client_w: u32, client_h: u32, style: u32, ex_style: u32) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: client_w as i32,
        bottom: client_h as i32,
    };
    unsafe {
        AdjustWindowRectEx(&mut r, style, 0, ex_style);
    }
    ((r.right - r.left).max(1), (r.bottom - r.top).max(1))
}

enum DeferredWinAction {
    ResizeClient {
        w: u32,
        h: u32,
        style: u32,
        ex_style: u32,
    },
    SetMiniDeskletStyle {
        is_mini: bool,
        w: u32,
        h: u32,
    },
    StartDragCaption,
}

unsafe fn execute_deferred_actions(hwnd: HWND, actions: Vec<DeferredWinAction>) {
    for action in actions {
        match action {
            DeferredWinAction::ResizeClient {
                w,
                h,
                style,
                ex_style,
            } => {
                let (win_w, win_h) = client_to_window_size(w, h, style, ex_style);
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    0,
                    0,
                    win_w,
                    win_h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            DeferredWinAction::SetMiniDeskletStyle { is_mini, w, h } => {
                if is_mini {
                    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
                    let ex_style = WS_EX_TOPMOST | WS_EX_APPWINDOW;
                    SetWindowLongPtrW(
                        hwnd,
                        windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE,
                        style as isize,
                    );
                    let (win_w, win_h) = client_to_window_size(w, h, style, ex_style);
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        win_w,
                        win_h,
                        SWP_NOMOVE | windows_sys::Win32::UI::WindowsAndMessaging::SWP_FRAMECHANGED,
                    );
                } else {
                    SetWindowLongPtrW(
                        hwnd,
                        windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE,
                        WS_OVERLAPPEDWINDOW as isize,
                    );
                    let (win_w, win_h) =
                        client_to_window_size(w, h, WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW);
                    SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        win_w,
                        win_h,
                        SWP_NOMOVE | windows_sys::Win32::UI::WindowsAndMessaging::SWP_FRAMECHANGED,
                    );
                }
            }
            DeferredWinAction::StartDragCaption => {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
            }
        }
    }
}

struct WinAppState {
    hwnd: HWND,
    collector: NetworkCollector,
    renderer: MrtgRenderer,
    screenshot_worker: ScreenshotWorker,
    filter_mode: FilterMode,
    scale_mode: ScaleMode,
    scale_type: ScaleType,
    theme_mode: ThemeMode,
    graph_style: GraphStyle,
    show_half_duplex_total: bool,
    show_inactive: bool,
    is_mini_desklet: bool,
    is_minimal_mode: bool,
    scroll_offset: usize,
    popup: ScalePopupState,
    context_menu: ContextMenuState,
    freeze_state: FreezeState,
    frozen_snapshot: Option<BTreeMap<String, InterfaceData>>,
    frozen_processes: Option<(Vec<ProcessNetInfo>, ProcessQueryStatus, bool)>,
    refresh_frozen_procs_once: bool,
    toast: Option<(String, bool, BootInstant)>,
    pending_screenshot: bool,
    cur_w: u32,
    cur_h: u32,
    max_win_h: u32,
    saved_normal_size: (u32, u32),
    last_vis_count: usize,
    last_show_procs: bool,
    needs_redraw: bool,
    last_tick: BootInstant,
    tracking_mouse: bool,
    last_click_time: Option<Instant>,
    last_click_pos: (f32, f32),
    last_click_card: Option<String>,
    pending_win_actions: Vec<DeferredWinAction>,
}

impl WinAppState {
    fn current_style(&self) -> (u32, u32) {
        if self.is_mini_desklet {
            (WS_POPUP | WS_THICKFRAME, WS_EX_TOPMOST | WS_EX_APPWINDOW)
        } else {
            (WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW)
        }
    }

    fn resize_client(&mut self, w: u32, h: u32) {
        self.cur_w = w;
        self.cur_h = h;
        self.renderer.resize(w, h);
        let (style, ex_style) = self.current_style();
        self.pending_win_actions
            .push(DeferredWinAction::ResizeClient {
                w,
                h,
                style,
                ex_style,
            });
    }

    fn toggle_mini_desklet(&mut self) {
        self.is_mini_desklet = !self.is_mini_desklet;
        self.popup.is_open = false;
        self.popup.custom_input.clear();
        self.context_menu.is_open = false;
        self.freeze_state.hover_pos = None;
        if self.is_mini_desklet {
            self.saved_normal_size = (self.cur_w, self.cur_h);
            self.cur_w = MINI_DESKLET_WIDTH;
            self.cur_h = MINI_DESKLET_HEIGHT;
            self.renderer.resize(self.cur_w, self.cur_h);
            self.pending_win_actions
                .push(DeferredWinAction::SetMiniDeskletStyle {
                    is_mini: true,
                    w: self.cur_w,
                    h: self.cur_h,
                });
        } else {
            self.max_win_h = query_monitor_work_height(self.hwnd);
            self.cur_w = self.saved_normal_size.0.max(NORMAL_MIN_WIDTH);
            self.cur_h = self.saved_normal_size.1.min(self.max_win_h);
            self.renderer.resize(self.cur_w, self.cur_h);
            self.pending_win_actions
                .push(DeferredWinAction::SetMiniDeskletStyle {
                    is_mini: false,
                    w: self.cur_w,
                    h: self.cur_h,
                });
            if !self.is_minimal_mode && self.collector.show_top_processes {
                if !self.freeze_state.is_frozen {
                    self.collector.reopen_top_processes();
                } else if self.frozen_processes.is_none()
                    || self.freeze_state.procs_post_pause
                    || matches!(
                        self.frozen_processes,
                        Some((_, ProcessQueryStatus::Loading, _))
                    )
                {
                    self.frozen_processes = Some((Vec::new(), ProcessQueryStatus::Loading, true));
                    self.refresh_frozen_procs_once = true;
                    self.freeze_state.procs_post_pause = true;
                    self.collector.reopen_top_processes();
                }
            }
        }
        self.needs_redraw = true;
    }

    fn toggle_freeze(&mut self) {
        self.freeze_state.is_frozen = !self.freeze_state.is_frozen;
        self.freeze_state.procs_post_pause = false;
        if self.freeze_state.is_frozen {
            self.frozen_snapshot = Some(self.collector.interfaces.clone());
            if self.collector.show_top_processes && !self.is_mini_desklet {
                self.frozen_processes = Some((
                    self.collector.top_processes.clone(),
                    self.collector.process_status,
                    self.collector.ip_map_available,
                ));
                self.refresh_frozen_procs_once =
                    self.collector.process_status == ProcessQueryStatus::Loading;
            } else {
                self.frozen_processes = None;
                self.refresh_frozen_procs_once = false;
            }
        } else {
            self.frozen_snapshot = None;
            self.frozen_processes = None;
            self.refresh_frozen_procs_once = false;
            self.freeze_state.hover_pos = None;
            if !self.is_minimal_mode && self.collector.show_top_processes && !self.is_mini_desklet {
                self.collector.reopen_top_processes();
            }
        }
        self.needs_redraw = true;
    }

    fn toggle_processes(&mut self) {
        if self.is_minimal_mode {
            return;
        }
        self.collector.show_top_processes = !self.collector.show_top_processes;
        if self.collector.show_top_processes && !self.is_mini_desklet {
            if !self.freeze_state.is_frozen {
                self.collector.reopen_top_processes();
            } else if self.frozen_processes.is_none()
                || self.freeze_state.procs_post_pause
                || matches!(
                    self.frozen_processes,
                    Some((_, ProcessQueryStatus::Loading, _))
                )
            {
                self.frozen_processes = Some((Vec::new(), ProcessQueryStatus::Loading, true));
                self.refresh_frozen_procs_once = true;
                self.freeze_state.procs_post_pause = true;
                self.collector.reopen_top_processes();
            }
        }
        self.needs_redraw = true;
    }

    fn trigger_screenshot(&mut self) {
        self.context_menu.is_open = false;
        self.popup.is_open = false;
        self.popup.custom_input.clear();
        self.pending_screenshot = true;
        self.needs_redraw = true;
    }

    fn render_frame(&mut self) {
        let vis_count = {
            let source_map = self
                .frozen_snapshot
                .as_ref()
                .unwrap_or(&self.collector.interfaces);
            match &self.filter_mode {
                FilterMode::AllActive => ordered_interfaces_from(source_map, self.show_inactive)
                    .len()
                    .max(1),
                FilterMode::SingleName(_) => 1,
            }
        };
        if vis_count != self.last_vis_count
            || self.collector.show_top_processes != self.last_show_procs
        {
            self.last_vis_count = vis_count;
            self.last_show_procs = self.collector.show_top_processes;
            self.max_win_h = query_monitor_work_height(self.hwnd);
            if self.is_mini_desklet {
                self.saved_normal_size.1 =
                    ideal_window_height(vis_count, self.collector.show_top_processes)
                        .min(self.max_win_h);
            } else {
                let target_h = ideal_window_height(vis_count, self.collector.show_top_processes)
                    .min(self.max_win_h);
                self.resize_client(self.cur_w, target_h);
                self.saved_normal_size = (self.cur_w, self.cur_h);
            }
        }

        let source_map = self
            .frozen_snapshot
            .as_ref()
            .unwrap_or(&self.collector.interfaces);
        let all_ordered = ordered_interfaces_from(source_map, self.show_inactive);
        let (selected, filter_label): (Vec<&InterfaceData>, String) = match &self.filter_mode {
            FilterMode::AllActive => {
                let lbl = if self.show_inactive {
                    "Todas las interfaces".to_string()
                } else {
                    "Interfaces activas".to_string()
                };
                (all_ordered, lbl)
            }
            FilterMode::SingleName(name) => {
                if let Some(iface) = source_map.get(name) {
                    (vec![iface], format!("Solo {}", name))
                } else if self.is_mini_desklet {
                    (Vec::new(), format!("{} (no disponible)", name))
                } else {
                    (Vec::new(), format!("{} (no disponible — A: todas)", name))
                }
            }
        };

        let (procs_slice, proc_status, ip_map_ok) = match &self.frozen_processes {
            Some((procs, status, ip_ok)) => (procs.as_slice(), *status, *ip_ok),
            None => (
                self.collector.top_processes.as_slice(),
                self.collector.process_status,
                self.collector.ip_map_available,
            ),
        };

        let explicit_filter_iface = match &self.filter_mode {
            FilterMode::SingleName(name) => Some(name.as_str()),
            FilterMode::AllActive => None,
        };

        self.renderer.render(
            &selected,
            self.scale_mode,
            self.scale_type,
            self.theme_mode,
            self.graph_style,
            self.show_half_duplex_total,
            &filter_label,
            explicit_filter_iface,
            &self.popup,
            self.freeze_state,
            procs_slice,
            proc_status,
            ip_map_ok,
            self.collector.show_top_processes,
            self.is_mini_desklet,
            self.is_minimal_mode,
            &mut self.scroll_offset,
        );

        if self.pending_screenshot {
            self.pending_screenshot = false;
            if let Err(msg) = self.screenshot_worker.enqueue(self.renderer.pixmap.clone()) {
                let _ = writeln!(std::io::stderr(), "Error al guardar captura PNG: {}", msg);
                self.toast = Some((
                    msg.to_string(),
                    true,
                    BootInstant::now() + Duration::from_millis(2000),
                ));
            }
        }

        if let Some((ref msg, is_err, _)) = self.toast {
            self.renderer.draw_toast(msg, is_err, self.theme_mode);
        }
        if self.context_menu.is_open {
            self.renderer.draw_context_menu(
                &self.context_menu,
                self.theme_mode,
                self.freeze_state.is_frozen,
                self.is_mini_desklet,
                self.is_minimal_mode,
            );
        }
        self.needs_redraw = false;
    }

    fn on_timer(&mut self) {
        let drawer_visible =
            !self.is_mini_desklet && !self.is_minimal_mode && self.collector.show_top_processes;
        let active_proc_filter_owned: Option<String> = match &self.filter_mode {
            FilterMode::SingleName(name) => Some(name.clone()),
            _ => {
                let all_ordered =
                    ordered_interfaces_from(&self.collector.interfaces, self.show_inactive);
                let max_vis = max_visible_cards_for_height(self.cur_h, drawer_visible);
                let max_scroll = all_ordered.len().saturating_sub(max_vis);
                let eff_scroll = self.scroll_offset.min(max_scroll);
                let vis_count = all_ordered.len().saturating_sub(eff_scroll).min(max_vis);
                if vis_count == 1 {
                    all_ordered.get(eff_scroll).map(|i| i.name.clone())
                } else {
                    None
                }
            }
        };
        let active_proc_filter = active_proc_filter_owned.as_deref();
        let (wifi_changed, proc_changed) = self
            .collector
            .poll_async_results(active_proc_filter, drawer_visible);

        if !self.freeze_state.is_frozen {
            if wifi_changed || (drawer_visible && proc_changed) {
                self.needs_redraw = true;
            }
        } else if self.refresh_frozen_procs_once
            && self.collector.process_status != ProcessQueryStatus::Loading
        {
            self.frozen_processes = Some((
                self.collector.top_processes.clone(),
                self.collector.process_status,
                self.collector.ip_map_available,
            ));
            self.freeze_state.procs_post_pause = true;
            self.refresh_frozen_procs_once = false;
            self.needs_redraw = true;
        }

        while let Ok(res) = self.screenshot_worker.res_rx.try_recv() {
            match res {
                Ok(path) => {
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let _ = writeln!(std::io::stdout(), "Captura guardada: {}", path.display());
                    self.toast = Some((
                        format!("✓ {}", fname),
                        false,
                        BootInstant::now() + Duration::from_millis(2500),
                    ));
                }
                Err(e) => {
                    let _ = writeln!(std::io::stderr(), "Error al guardar captura PNG: {}", e);
                    self.toast = Some((
                        format!("Error PNG: {}", e),
                        true,
                        BootInstant::now() + Duration::from_millis(3000),
                    ));
                }
            }
            self.needs_redraw = true;
        }

        let now = BootInstant::now();
        if let Some((_, _, expires)) = self.toast {
            if now >= expires {
                self.toast = None;
                self.needs_redraw = true;
            }
        }

        if now.duration_since(self.last_tick) >= Duration::from_secs(1) {
            self.collector
                .sample(drawer_visible && !self.freeze_state.is_frozen);
            self.last_tick += Duration::from_secs(1);
            if now.duration_since(self.last_tick) >= Duration::from_millis(500) {
                self.last_tick = now;
            }
            if !self.freeze_state.is_frozen {
                self.needs_redraw = true;
            }
        }

        if self.needs_redraw {
            unsafe {
                InvalidateRect(self.hwnd, ptr::null(), 0);
            }
        }
    }

    fn on_left_click(&mut self, mx: f32, my: f32) {
        if self.context_menu.is_open {
            if let Some((_, action)) = self
                .renderer
                .context_item_hitboxes
                .iter()
                .find(|(r, _)| r.contains(mx, my))
                .cloned()
            {
                self.context_menu.is_open = false;
                match action {
                    ContextAction::SaveScreenshot => self.trigger_screenshot(),
                    ContextAction::ToggleFreeze => self.toggle_freeze(),
                    ContextAction::ToggleStyle => {
                        self.graph_style = self.graph_style.toggle();
                        self.needs_redraw = true;
                    }
                    ContextAction::ToggleScaleType => {
                        self.scale_type = self.scale_type.toggle();
                        self.needs_redraw = true;
                    }
                    ContextAction::ToggleTheme => {
                        self.theme_mode = self.theme_mode.toggle();
                        self.needs_redraw = true;
                    }
                    ContextAction::ToggleMiniDesklet => self.toggle_mini_desklet(),
                    ContextAction::ToggleProcesses => self.toggle_processes(),
                }
            } else {
                self.context_menu.is_open = false;
                self.needs_redraw = true;
            }
            self.last_click_time = None;
            self.last_click_card = None;
            return;
        }

        if self.is_mini_desklet {
            // Permitir arrastrar el Mini-Desklet con clic izquierdo (diferido fuera del borrow)
            self.pending_win_actions
                .push(DeferredWinAction::StartDragCaption);
            return;
        }

        if self.popup.is_open {
            if let Some((_, chosen_mode)) = self
                .renderer
                .popup_item_hitboxes
                .iter()
                .find(|(r, _)| r.contains(mx, my))
            {
                self.scale_mode = *chosen_mode;
                self.popup.is_open = false;
                self.popup.custom_input.clear();
                self.needs_redraw = true;
            } else if let Some(box_rect) = self.renderer.popup_box_hitbox {
                if !box_rect.contains(mx, my) {
                    self.popup.is_open = false;
                    self.popup.custom_input.clear();
                    self.needs_redraw = true;
                }
            } else {
                self.popup.is_open = false;
                self.popup.custom_input.clear();
                self.needs_redraw = true;
            }
            self.last_click_time = None;
            self.last_click_card = None;
            return;
        }

        let hit_yaxis = self
            .renderer
            .yaxis_hitboxes
            .iter()
            .any(|r| r.contains(mx, my));
        if hit_yaxis {
            self.popup.is_open = true;
            self.popup.anchor_y = (my - 30.0).max(4.0);
            self.popup.custom_input.clear();
            self.needs_redraw = true;
            self.last_click_time = None;
            self.last_click_card = None;
            return;
        }

        let clicked_card = self
            .renderer
            .card_hitboxes
            .iter()
            .find(|(rect, _)| rect.contains(mx, my))
            .map(|(_, name)| name.clone());
        let now_click = Instant::now();
        let is_double_click = if let Some(prev_t) = self.last_click_time {
            now_click.duration_since(prev_t) <= Duration::from_millis(400)
                && (mx - self.last_click_pos.0).abs() <= 16.0
                && (my - self.last_click_pos.1).abs() <= 16.0
                && clicked_card.is_some()
                && clicked_card == self.last_click_card
        } else {
            false
        };

        if is_double_click {
            self.last_click_time = None;
            self.last_click_card = None;
            if let Some(iface_name) = clicked_card {
                match &self.filter_mode {
                    FilterMode::SingleName(cur) if cur == &iface_name => {
                        self.filter_mode = FilterMode::AllActive;
                    }
                    _ => {
                        self.filter_mode = FilterMode::SingleName(iface_name);
                    }
                }
                self.needs_redraw = true;
            }
        } else {
            self.last_click_time = Some(now_click);
            self.last_click_pos = (mx, my);
            self.last_click_card = clicked_card;
        }
    }

    fn on_right_click(&mut self, mx: f32, my: f32) {
        let hit_ctx = self.context_menu.is_open
            && self
                .renderer
                .context_box_hitbox
                .map(|r| r.contains(mx, my))
                .unwrap_or(false);
        if hit_ctx {
            self.context_menu.is_open = false;
            self.needs_redraw = true;
            return;
        }
        let hit_yaxis = self
            .renderer
            .yaxis_hitboxes
            .iter()
            .any(|r| r.contains(mx, my));
        let hit_popup = self.popup.is_open
            && self
                .renderer
                .popup_box_hitbox
                .map(|r| r.contains(mx, my))
                .unwrap_or(false);
        if !self.is_mini_desklet && (hit_yaxis || hit_popup) {
            self.scale_mode = self.scale_mode.next();
            self.popup.is_open = false;
            self.popup.custom_input.clear();
            self.context_menu.is_open = false;
        } else {
            self.popup.is_open = false;
            self.popup.custom_input.clear();
            self.context_menu.is_open = true;
            self.context_menu.anchor_x = mx;
            self.context_menu.anchor_y = my;
        }
        self.needs_redraw = true;
    }

    fn on_wheel(&mut self, mx: f32, my: f32, delta: i16) {
        if self.context_menu.is_open || self.is_mini_desklet || delta == 0 {
            return;
        }
        let hit_yaxis = self
            .renderer
            .yaxis_hitboxes
            .iter()
            .any(|r| r.contains(mx, my));
        if hit_yaxis || self.popup.is_open {
            if delta > 0 {
                self.scale_mode = self.scale_mode.prev();
            } else {
                self.scale_mode = self.scale_mode.next();
            }
            self.needs_redraw = true;
        } else if delta > 0 {
            if self.scroll_offset > 0 {
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
                self.needs_redraw = true;
            }
        } else {
            self.scroll_offset = self.scroll_offset.saturating_add(1);
            self.needs_redraw = true;
        }
    }

    fn on_char(&mut self, ch: char) {
        if self.popup.is_open && (ch.is_ascii_digit() || ch == '.' || ch == ',') {
            let norm = if ch == ',' { '.' } else { ch };
            if self.popup.custom_input.len() < 12
                && (norm != '.' || !self.popup.custom_input.contains('.'))
            {
                self.popup.custom_input.push(norm);
                self.needs_redraw = true;
            }
        }
    }

    fn on_keydown(&mut self, vk: u16, lparam: LPARAM) {
        let is_repeat = (lparam & (1 << 30)) != 0;
        let ctrl = key_down(VK_CONTROL);
        let alt = key_down(VK_MENU);
        let win = key_down(VK_LWIN) || key_down(VK_RWIN);
        if ctrl || alt || win {
            return;
        }

        if self.popup.is_open {
            match vk {
                VK_BACK => {
                    self.popup.custom_input.pop();
                    self.needs_redraw = true;
                    return;
                }
                VK_RETURN => {
                    if !self.popup.custom_input.is_empty() {
                        if let Ok(mbps) = self.popup.custom_input.parse::<f64>() {
                            if (0.1..=MAX_ISP_MBPS).contains(&mbps) {
                                self.scale_mode = ScaleMode::FixedMbps(normalize_manual_mbps(mbps));
                                self.popup.is_open = false;
                                self.popup.custom_input.clear();
                            } else {
                                self.popup.custom_input.clear();
                            }
                        } else {
                            self.popup.custom_input.clear();
                        }
                        self.needs_redraw = true;
                    }
                    return;
                }
                VK_ESCAPE | 0x51 => {
                    // Esc / Q
                    self.popup.is_open = false;
                    self.popup.custom_input.clear();
                    self.needs_redraw = true;
                    return;
                }
                // Consumir dígitos y separadores decimales para que los procese WM_CHAR sin disparar atajos 1..4
                0x30..=0x39 | VK_NUMPAD0..=VK_NUMPAD9 | 0xBE | 0xBC | 0x6E => {
                    return;
                }
                _ => {}
            }
        }

        let allows_repeat = matches!(vk, VK_BACK | VK_UP | VK_PRIOR | VK_DOWN | VK_NEXT);
        if is_repeat && !allows_repeat {
            return;
        }

        if self.context_menu.is_open && matches!(vk, 0x51 | VK_ESCAPE) {
            self.context_menu.is_open = false;
            self.needs_redraw = true;
            return;
        }

        let is_numlock = numlock_on();
        let recognized = match vk {
            0x51 | VK_ESCAPE | VK_SPACE | 0x4F | 0x4C | 0x4D | 0x44 | 0x55 | 0x48 | 0x54 | 0x41
            | 0x53 | VK_F12 | 0x49 | VK_UP | VK_PRIOR | VK_DOWN | VK_NEXT => true,
            0x50 => !self.is_minimal_mode, // P
            0x31..=0x34 => true,           // 1..4 top row
            v if v > VK_NUMPAD0 && v <= VK_NUMPAD0 + 4 => is_numlock,
            _ => false,
        };
        if self.context_menu.is_open && recognized {
            self.context_menu.is_open = false;
            self.needs_redraw = true;
        }

        match vk {
            0x51 | VK_ESCAPE => {
                if self.pending_screenshot {
                    self.render_frame();
                }
                unsafe {
                    PostQuitMessage(0);
                }
            }
            VK_SPACE => self.toggle_freeze(),
            0x4F => {
                // O
                self.graph_style = self.graph_style.toggle();
                self.needs_redraw = true;
            }
            0x4C => {
                // L
                self.scale_type = self.scale_type.toggle();
                self.needs_redraw = true;
            }
            0x4D | 0x44 => self.toggle_mini_desklet(), // M / D
            0x50 => self.toggle_processes(),           // P
            0x55 => {
                // U
                self.scale_mode = self.scale_mode.next();
                self.needs_redraw = true;
            }
            0x48 => {
                // H
                self.show_half_duplex_total = !self.show_half_duplex_total;
                self.needs_redraw = true;
            }
            0x54 => {
                // T
                self.theme_mode = self.theme_mode.toggle();
                self.needs_redraw = true;
            }
            0x41 => {
                // A
                self.filter_mode = FilterMode::AllActive;
                self.show_inactive = false;
                self.scroll_offset = 0;
                self.needs_redraw = true;
            }
            0x53 | VK_F12 => self.trigger_screenshot(), // S / F12
            0x49 => {
                // I
                self.show_inactive = !self.show_inactive;
                self.needs_redraw = true;
            }
            VK_UP | VK_PRIOR => {
                if !self.is_mini_desklet && self.scroll_offset > 0 {
                    self.scroll_offset = self.scroll_offset.saturating_sub(1);
                    self.needs_redraw = true;
                }
            }
            VK_DOWN | VK_NEXT => {
                if !self.is_mini_desklet {
                    self.scroll_offset = self.scroll_offset.saturating_add(1);
                    self.needs_redraw = true;
                }
            }
            0x31..=0x34 => {
                self.isolate_index((vk - 0x31) as usize);
            }
            v if is_numlock && v > VK_NUMPAD0 && v <= VK_NUMPAD0 + 4 => {
                self.isolate_index((v - (VK_NUMPAD0 + 1)) as usize);
            }
            VK_LEFT | VK_RIGHT | VK_NUMPAD0..=VK_NUMPAD9 => {}
            _ => {}
        }
    }

    fn isolate_index(&mut self, idx: usize) {
        let source_map = self
            .frozen_snapshot
            .as_ref()
            .unwrap_or(&self.collector.interfaces);
        let all_ordered = ordered_interfaces_from(source_map, self.show_inactive);
        if let Some(&iface) = all_ordered.get(idx) {
            self.filter_mode = FilterMode::SingleName(iface.name.clone());
            self.scroll_offset = 0;
            self.needs_redraw = true;
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 0;
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WinAppState>;
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Ok(mut state) = (*state_ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    let (result, deferred) = match msg {
        WM_ERASEBKGND => (1, Vec::new()),
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut MINMAXINFO);
            if state.is_mini_desklet {
                let (w, h) = client_to_window_size(
                    MINI_DESKLET_WIDTH,
                    MINI_DESKLET_HEIGHT,
                    WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                    WS_EX_TOPMOST | WS_EX_APPWINDOW,
                );
                mmi.ptMinTrackSize.x = w;
                mmi.ptMinTrackSize.y = h;
                mmi.ptMaxTrackSize.x = w;
                mmi.ptMaxTrackSize.y = h;
            } else {
                let min_h =
                    ideal_window_height(1, state.collector.show_top_processes).min(state.max_win_h);
                let (w, h) = client_to_window_size(
                    NORMAL_MIN_WIDTH,
                    min_h,
                    WS_OVERLAPPEDWINDOW,
                    WS_EX_APPWINDOW,
                );
                mmi.ptMinTrackSize.x = w;
                mmi.ptMinTrackSize.y = h;
            }
            (0, Vec::new())
        }
        WM_SIZE => {
            let nw = (lparam & 0xFFFF) as u32;
            let nh = ((lparam >> 16) & 0xFFFF) as u32;
            if nw > 0 && nh > 0 && (nw != state.cur_w || nh != state.cur_h) {
                state.cur_w = nw;
                state.cur_h = nh;
                state.renderer.resize(nw, nh);
                if !state.is_mini_desklet {
                    state.saved_normal_size = (nw, nh);
                }
                state.needs_redraw = true;
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, Vec::new())
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                state.on_timer();
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_PAINT => {
            if state.needs_redraw {
                state.render_frame();
            }
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                let w = state.renderer.pixmap.width() as i32;
                let h = state.renderer.pixmap.height() as i32;
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h, // top-down DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [mem::zeroed()],
                };
                StretchDIBits(
                    hdc,
                    0,
                    0,
                    w,
                    h,
                    0,
                    0,
                    w,
                    h,
                    state.renderer.x11_bgra_buf.as_ptr() as *const _,
                    &bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
            EndPaint(hwnd, &ps);
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_MOUSEMOVE => {
            let mx = loword(lparam as usize) as f32;
            let my = hiword(lparam as usize) as f32;
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                state.tracking_mouse = true;
            }
            if state.freeze_state.is_frozen && !state.is_minimal_mode && !state.is_mini_desklet {
                state.freeze_state.hover_pos = Some((mx, my));
                state.needs_redraw = true;
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, Vec::new())
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            if state.freeze_state.hover_pos.is_some() {
                state.freeze_state.hover_pos = None;
                state.needs_redraw = true;
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, Vec::new())
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let mx = loword(lparam as usize) as f32;
            let my = hiword(lparam as usize) as f32;
            state.on_left_click(mx, my);
            if state.needs_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_RBUTTONDOWN => {
            let mx = loword(lparam as usize) as f32;
            let my = hiword(lparam as usize) as f32;
            state.on_right_click(mx, my);
            if state.needs_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wparam);
            let mut pt = POINT {
                x: loword(lparam as usize) as i32,
                y: hiword(lparam as usize) as i32,
            };
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            state.on_wheel(pt.x as f32, pt.y as f32, delta);
            if state.needs_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam as u32) {
                state.on_char(ch);
                if state.needs_redraw {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_KEYDOWN => {
            state.on_keydown(wparam as u16, lparam);
            if state.needs_redraw {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            (0, mem::take(&mut state.pending_win_actions))
        }
        WM_CLOSE => {
            if state.pending_screenshot {
                state.render_frame();
            }
            KillTimer(hwnd, TIMER_ID);
            PostQuitMessage(0);
            (0, Vec::new())
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_ID);
            PostQuitMessage(0);
            (0, Vec::new())
        }
        _ => {
            drop(state);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
    };

    drop(state);
    if !deferred.is_empty() {
        execute_deferred_actions(hwnd, deferred);
    }
    result
}

pub fn run(cfg: AppConfig) -> Result<(), Box<dyn std::error::Error>> {
    let mut collector = NetworkCollector::new();
    if cfg.start_with_proc && !cfg.is_minimal_mode {
        collector.show_top_processes = true;
        if !cfg.is_mini_desklet {
            collector.request_top_processes();
        }
    }

    let initial_graphs =
        count_visible_interfaces(&collector.interfaces, &cfg.filter_mode, cfg.show_inactive);
    let max_win_h = query_monitor_work_height(ptr::null_mut());
    let (init_w, init_h) = if cfg.is_mini_desklet {
        (MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT)
    } else {
        (
            880u32,
            ideal_window_height(initial_graphs, collector.show_top_processes).min(max_win_h),
        )
    };

    let saved_normal_size = (
        880u32,
        ideal_window_height(initial_graphs, collector.show_top_processes).min(max_win_h),
    );
    let last_show_procs = collector.show_top_processes;

    let state = Box::new(RefCell::new(WinAppState {
        hwnd: ptr::null_mut(),
        collector,
        renderer: MrtgRenderer::new(init_w, init_h),
        screenshot_worker: ScreenshotWorker::new(),
        filter_mode: cfg.filter_mode,
        scale_mode: cfg.scale_mode,
        scale_type: cfg.scale_type,
        theme_mode: cfg.theme_mode,
        graph_style: cfg.graph_style,
        show_half_duplex_total: true,
        show_inactive: cfg.show_inactive,
        is_mini_desklet: cfg.is_mini_desklet,
        is_minimal_mode: cfg.is_minimal_mode,
        scroll_offset: 0,
        popup: ScalePopupState::new(),
        context_menu: ContextMenuState::default(),
        freeze_state: FreezeState::default(),
        frozen_snapshot: None,
        frozen_processes: None,
        refresh_frozen_procs_once: false,
        toast: None,
        pending_screenshot: false,
        cur_w: init_w,
        cur_h: init_h,
        max_win_h,
        saved_normal_size,
        last_vis_count: initial_graphs,
        last_show_procs,
        needs_redraw: true,
        last_tick: BootInstant::now(),
        tracking_mouse: false,
        last_click_time: None,
        last_click_pos: (0.0, 0.0),
        last_click_card: None,
        pending_win_actions: Vec::new(),
    }));

    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let class_name = to_wide_null("PulseNetWindowClass");
        let title = to_wide_null(if cfg.is_minimal_mode {
            "Pulse-Net — Monitor de Red (Minimal)"
        } else {
            "Pulse-Net — Monitor de Red (Escala 100% Real)"
        });
        let icon_res_id = ptr::without_provenance::<u16>(1);
        let embedded_big = LoadImageW(
            hinstance,
            icon_res_id,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        ) as HICON;
        let embedded_sm =
            LoadImageW(hinstance, icon_res_id, IMAGE_ICON, 16, 16, LR_SHARED) as HICON;
        let (icon, icon_sm, owned_icon) = if !embedded_big.is_null() {
            (
                embedded_big,
                if embedded_sm.is_null() {
                    embedded_big
                } else {
                    embedded_sm
                },
                false,
            )
        } else {
            let fallback = create_app_icon();
            (fallback, fallback, !fallback.is_null())
        };

        let wc = WNDCLASSEXW {
            cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon_sm,
        };
        if RegisterClassExW(&wc) == 0 {
            if owned_icon {
                DestroyIcon(icon);
            }
            return Err("No se pudo registrar la clase de ventana Win32".into());
        }

        let (style, ex_style) = if cfg.is_mini_desklet {
            (
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                WS_EX_TOPMOST | WS_EX_APPWINDOW,
            )
        } else {
            (WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW)
        };
        let (win_w, win_h) = client_to_window_size(init_w, init_h, style, ex_style);

        let state_raw: *const RefCell<WinAppState> = &*state;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            state_raw as *mut _,
        );
        if hwnd.is_null() {
            if owned_icon {
                DestroyIcon(icon);
            }
            return Err("No se pudo crear la ventana Win32".into());
        }

        {
            let mut st = state.borrow_mut();
            st.hwnd = hwnd;
            let mut crect: RECT = mem::zeroed();
            if GetClientRect(hwnd, &mut crect) != 0 {
                let cw = (crect.right - crect.left).max(1) as u32;
                let ch = (crect.bottom - crect.top).max(1) as u32;
                st.cur_w = cw;
                st.cur_h = ch;
                st.renderer.resize(cw, ch);
            }
            let mut wrect: RECT = mem::zeroed();
            let _ = GetWindowRect(hwnd, &mut wrect);
            st.max_win_h = query_monitor_work_height(hwnd);
        }

        ShowWindow(hwnd, SW_SHOW);
        SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None);
        InvalidateRect(hwnd, ptr::null(), 0);

        let mut msg: MSG = mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if owned_icon {
            DestroyIcon(icon);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_win_app_helpers() {
        let wide = to_wide_null("Pulse-Net");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(
            String::from_utf16_lossy(&wide[..wide.len() - 1]),
            "Pulse-Net"
        );
        // Coordenadas firmadas (incluyendo monitores con coordenadas negativas)
        let packed = ((-120i16 as u16) as usize) | (((-45i16 as u16) as usize) << 16);
        assert_eq!(loword(packed), -120);
        assert_eq!(hiword(packed), -45);
        let (w, h) = client_to_window_size(880, 464, WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW);
        assert!(w >= 880 && h >= 464);
    }

    #[test]
    fn test_win_app_keyboard_popup_menu_and_screenshot_exit() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        for name in ["eth0", "eth1", "eth2"] {
            let mut iface = InterfaceData::new(name.to_string(), 0, 0, 0, 0);
            iface.is_up = true;
            iface.speed_known = true;
            collector.interfaces.insert(name.to_string(), iface);
        }

        let (screenshot_worker, shot_rx) = ScreenshotWorker::new_mock();
        let mut st = WinAppState {
            hwnd: ptr::null_mut(),
            collector,
            renderer: MrtgRenderer::new(880, 464),
            screenshot_worker,
            filter_mode: FilterMode::AllActive,
            scale_mode: ScaleMode::UnscaledPhy100,
            scale_type: ScaleType::Linear,
            theme_mode: ThemeMode::DarkMrtg,
            graph_style: GraphStyle::ClassicMrtg,
            show_half_duplex_total: true,
            show_inactive: false,
            is_mini_desklet: false,
            is_minimal_mode: false,
            scroll_offset: 0,
            popup: ScalePopupState::new(),
            context_menu: ContextMenuState::default(),
            freeze_state: FreezeState::default(),
            frozen_snapshot: None,
            frozen_processes: None,
            refresh_frozen_procs_once: false,
            toast: None,
            pending_screenshot: false,
            cur_w: 880,
            cur_h: 464,
            max_win_h: 1000,
            saved_normal_size: (880, 464),
            last_vis_count: 3,
            last_show_procs: false,
            needs_redraw: false,
            last_tick: BootInstant::now(),
            tracking_mouse: false,
            last_click_time: None,
            last_click_pos: (0.0, 0.0),
            last_click_card: None,
            pending_win_actions: Vec::new(),
        };

        // B01 + B11: escribir "300.125" (y hasta 12 caracteres) en el selector no debe aislar interfaz #3
        st.popup.is_open = true;
        for (vk, ch) in [
            (0x33u16, '3'),
            (0x30, '0'),
            (0x30, '0'),
            (0xBE, '.'),
            (0x31, '1'),
            (0x32, '2'),
            (0x35, '5'),
        ] {
            st.on_keydown(vk, 0);
            st.on_char(ch);
        }
        assert!(
            matches!(st.filter_mode, FilterMode::AllActive),
            "Escribir dígitos en el selector no debe cambiar filter_mode"
        );
        assert_eq!(st.popup.custom_input, "300.125");
        st.on_keydown(VK_RETURN, 0);
        assert!(!st.popup.is_open);
        assert_eq!(st.scale_mode, ScaleMode::FixedMbps(300.125));

        // B11: admite 12 caracteres exactos ("10000000.000")
        st.popup.is_open = true;
        for ch in "10000000.0009".chars() {
            st.on_char(ch);
        }
        assert_eq!(st.popup.custom_input, "10000000.000");
        st.on_keydown(VK_ESCAPE, 0);
        assert!(!st.popup.is_open);

        // B05: Esc/Q con menú contextual abierto cierra el menú sin cerrar la app
        st.context_menu.is_open = true;
        st.on_keydown(VK_ESCAPE, 0);
        assert!(!st.context_menu.is_open);

        // B14: S seguido de Q vacía pending_screenshot y encola el pixmap antes de salir (sin tocar disco)
        st.on_keydown(0x53, 0); // S
        assert!(st.pending_screenshot);
        st.on_keydown(0x51, 0); // Q
        assert!(
            !st.pending_screenshot,
            "Q debe renderizar y encolar la captura pendiente antes de salir"
        );
        assert!(
            shot_rx.try_recv().is_ok(),
            "El worker simulado debe haber recibido exactamente el framebuffer de la captura"
        );
    }
}
