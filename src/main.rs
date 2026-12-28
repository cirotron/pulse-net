mod collector;
#[cfg(windows)]
mod collector_win;
mod icon;
mod renderer;
#[cfg(windows)]
mod win_app;

use std::collections::BTreeMap;
#[cfg(not(windows))]
use std::collections::HashSet;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::mpsc;
use std::thread;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use x11rb::connection::Connection;
#[cfg(not(windows))]
use x11rb::protocol::randr::ConnectionExt as RandrConnectionExt;
#[cfg(not(windows))]
use x11rb::protocol::xkb::{self, ConnectionExt as XkbConnectionExt};
#[cfg(not(windows))]
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask,
    Gcontext, ImageFormat, PropMode, Window, WindowClass,
};
#[cfg(not(windows))]
use x11rb::protocol::Event;
#[cfg(not(windows))]
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

use crate::collector::{
    normalize_manual_mbps, ordered_interfaces_from, InterfaceData, ScaleMode, ScaleType,
    MAX_ISP_MBPS,
};
#[cfg(not(windows))]
use crate::collector::{BootInstant, NetworkCollector, ProcessNetInfo, ProcessQueryStatus};
#[cfg(not(windows))]
use crate::renderer::{
    ideal_window_height, max_visible_cards_for_height, ContextAction, ContextMenuState,
    FreezeState, MrtgRenderer, ScalePopupState, MINI_DESKLET_HEIGHT, MINI_DESKLET_WIDTH,
};
use crate::renderer::{GraphStyle, ThemeMode};

#[derive(Debug, Clone)]
pub(crate) enum FilterMode {
    AllActive,
    SingleName(String),
}

#[cfg(windows)]
pub(crate) struct AppConfig {
    pub filter_mode: FilterMode,
    pub scale_mode: ScaleMode,
    pub scale_type: ScaleType,
    pub graph_style: GraphStyle,
    pub theme_mode: ThemeMode,
    pub show_inactive: bool,
    pub is_mini_desklet: bool,
    pub is_minimal_mode: bool,
    pub start_with_proc: bool,
}

fn print_help() {
    #[cfg(windows)]
    let (proc_backend, shot_dest) = ("IP Helper API", "%USERPROFILE%\\Pictures o Desktop");
    #[cfg(not(windows))]
    let (proc_backend, shot_dest) = (
        "ss -tupn",
        "$XDG_PICTURES_DIR, user-dirs.dirs, ~/Imágenes o ~/Pictures",
    );
    let _ = writeln!(
        std::io::stdout(),
        "pulse-net (Suite Pulse) — Monitor ultraliviano de interfaces de red con escala fija

USO:
    pulse-net [OPCIONES] [INTERFAZ]
    pnet [OPCIONES] [INTERFAZ]

ARGUMENTOS:
    [INTERFAZ]         Opcional: iniciar mostrando solo esta interfaz (ej. eth0, wlan0, Wi-Fi)

OPCIONES:
    --minimal                  Iniciar en modo minimalista puro (desactiva LEDs, peak hold, saturación, crosshair y -p)
    -a, --all                  Mostrar todas las interfaces detectadas, incl. inactivas
    -i, --isp <MBPS>           Iniciar con escala fija al ancho de banda ISP en Mbps (ej. --isp 300)
    -c, --classic, --light     Iniciar con el tema claro clásico
    -g, --goodput              Iniciar con el 100% fijado al Goodput estimado CSMA/CA (65% PHY)
    -z, --autoscale            Iniciar en modo Auto-Escala
    -o, --opuesto, --wmnet     Iniciar con gráfico simétrico opuesto (wmnet style)
    -l, --log                  Iniciar en modo de escala logarítmica (log₁₀)
    -m, --mini, --desklet      Iniciar en modo Mini-Desklet compacto flotante
    -p, --proc                 Iniciar con el cajón de procesos y sockets top abierto
    -h, --help                 Mostrar esta ayuda

INTERACCIÓN CON EL MOUSE:
    Doble Clic en un Gráfico  Mostrar únicamente ese gráfico (achicando la ventana) o volver a mostrar todos
    Clic Izquierdo en Eje Y   Abrir selector de escala (Vínculo PHY, 65%, ISP 50..1000 Mbps o manual)
    Clic Derecho en Eje Y     Pasar rápidamente al siguiente preset de escala
    Clic Derecho en Ventana   Abrir menú contextual (Guardar captura .png y accesos rápidos)
    Rueda del Mouse en Eje Y  Subir / bajar entre las escalas predefinidas
    Rueda fuera del Eje Y     Desplazar verticalmente las tarjetas cuando superan la pantalla
    Hover en Modo Pausa       Cursor de mira (Crosshair) con tooltip de tiempo relativo (modo completo)

ATAJOS DE TECLADO EN LA VENTANA:
    Espacio            Pausar / Congelar el tiempo (Time-Freeze) y explorar el historial con el mouse
    O                  Alternar estilo de gráfico: Clásico <-> Simétrico Opuesto (wmnet)
    L                  Alternar escala: Lineal <-> Logarítmica (log₁₀)
    M / D              Alternar modo Mini-Desklet flotante compacto (Always-on-top)
    P                  Mostrar / ocultar cajón de procesos y sockets top ({proc_backend})
    U                  Alternar modos de escala fija / ISP / auto-escala
    H                  Mostrar / ocultar curva de ocupación total Half-Duplex (RX + TX)
    T                  Alternar tema: Oscuro Moderno <-> Claro Clásico
    A                  Mostrar todas las interfaces activas apiladas (y ocultar inactivas DOWN)
    I                  Incluir / ocultar interfaces desconectadas (DOWN)
    S / F12            Guardar captura de la ventana en PNG ({shot_dest})
    ↑ / ↓ / RePág/AvPág Desplazar verticalmente las tarjetas cuando hay más que el alto de pantalla
    1, 2, 3, 4         Ver únicamente la interfaz #1, #2, #3 o #4
    Q / Esc            Salir (o cerrar menú abierto)"
    );
}

pub(crate) fn count_visible_interfaces(
    interfaces: &BTreeMap<String, InterfaceData>,
    filter_mode: &FilterMode,
    show_inactive: bool,
) -> usize {
    let all = ordered_interfaces_from(interfaces, show_inactive);
    match filter_mode {
        FilterMode::AllActive => all.len().max(1),
        FilterMode::SingleName(_) => 1,
    }
}

pub(crate) const NORMAL_MIN_WIDTH: u32 = 420;

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
fn resize_window_to_fit<C: Connection>(
    conn: &C,
    win_id: Window,
    cur_w: u32,
    cur_h: &mut u32,
    max_win_h: u32,
    renderer: &mut MrtgRenderer,
    num_graphs: usize,
    show_processes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let target_h = ideal_window_height(num_graphs, show_processes).min(max_win_h);
    *cur_h = target_h;
    renderer.resize(cur_w, target_h);
    conn.configure_window(
        win_id,
        &ConfigureWindowAux::new().width(cur_w).height(target_h),
    )?;
    conn.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    unsafe {
        let _ = windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    let mut raw_args = env::args_os();
    let prog_name = raw_args
        .next()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut args: Vec<String> = Vec::new();
    for arg in raw_args {
        match arg.into_string() {
            Ok(s) => args.push(s),
            Err(bad) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Error: argumento no UTF-8 inválido '{}' (usá --help para ver las opciones).",
                    bad.to_string_lossy()
                );
                process::exit(1);
            }
        }
    }
    let prog_stem = prog_name
        .to_ascii_lowercase()
        .strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or_else(|| prog_name.to_ascii_lowercase());
    let mut is_minimal_mode = prog_stem.ends_with("minimal")
        || prog_stem.ends_with("pnet-min")
        || prog_stem.ends_with("mrtg-minimal");
    let mut filter_mode = FilterMode::AllActive;
    let mut cli_iface_arg: Option<String> = None;
    let mut scale_mode = ScaleMode::UnscaledPhy100;
    let mut scale_type = ScaleType::Linear;
    let mut graph_style = GraphStyle::ClassicMrtg;
    let mut theme_mode = ThemeMode::DarkMrtg;
    #[cfg(not(windows))]
    let mut show_half_duplex_total = true;
    let mut show_inactive = false;
    let mut is_mini_desklet = false;
    let mut start_with_proc = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            "--minimal" => {
                is_minimal_mode = true;
            }
            "-a" | "--all" => {
                show_inactive = true;
            }
            "-c" | "--classic" | "--light" => {
                theme_mode = ThemeMode::ClassicLightMrtg;
            }
            "-g" | "--goodput" => {
                scale_mode = ScaleMode::UnscaledGoodput65;
            }
            "-z" | "--autoscale" => {
                scale_mode = ScaleMode::AutoScale;
            }
            "-o" | "--opuesto" | "--wmnet" => {
                graph_style = GraphStyle::OpposingWmnet;
            }
            "-l" | "--log" => {
                scale_type = ScaleType::Logarithmic;
            }
            "-m" | "--mini" | "--desklet" => {
                is_mini_desklet = true;
            }
            "-p" | "--proc" => {
                start_with_proc = true;
            }
            "-i" | "--isp" => {
                let Some(next_val) = args.get(i + 1) else {
                    let _ = writeln!(
                        std::io::stderr(),
                        "Error: {} requiere un valor numérico positivo en Mbps (ej. --isp 300).",
                        args[i]
                    );
                    process::exit(1);
                };
                match next_val.parse::<f64>() {
                    Ok(mbps) if mbps.is_finite() && (0.1..=MAX_ISP_MBPS).contains(&mbps) => {
                        scale_mode = ScaleMode::FixedMbps(normalize_manual_mbps(mbps));
                        i += 1;
                    }
                    _ => {
                        let _ = writeln!(
                            std::io::stderr(),
                            "Error: valor inválido '{}' para {} (se esperaba un número entre 0.1 y {:.0} Mbps).",
                            next_val, args[i], MAX_ISP_MBPS
                        );
                        process::exit(1);
                    }
                }
            }
            other if other.starts_with('-') => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Error: opción desconocida '{}' (usá --help para ver las opciones).",
                    other
                );
                process::exit(1);
            }
            other => {
                if other.trim().is_empty() {
                    let _ = writeln!(
                        std::io::stderr(),
                        "Error: el nombre de interfaz no puede estar vacío."
                    );
                    process::exit(1);
                }
                if let Some(prev) = &cli_iface_arg {
                    let _ = writeln!(
                        std::io::stderr(),
                        "Error: argumento posicional inesperado '{}' (ya se especificó la interfaz '{}'; solo se admite una interfaz).",
                        other, prev
                    );
                    process::exit(1);
                }
                cli_iface_arg = Some(other.to_string());
                filter_mode = FilterMode::SingleName(other.to_string());
            }
        }
        i += 1;
    }

    #[cfg(windows)]
    {
        win_app::run(AppConfig {
            filter_mode,
            scale_mode,
            scale_type,
            graph_style,
            theme_mode,
            show_inactive,
            is_mini_desklet,
            is_minimal_mode,
            start_with_proc,
        })
    }

    #[cfg(not(windows))]
    {
        let mut collector = NetworkCollector::new();
        if start_with_proc && !is_minimal_mode {
            collector.show_top_processes = true;
            if !is_mini_desklet {
                collector.request_top_processes();
            }
        }

        let initial_graphs =
            count_visible_interfaces(&collector.interfaces, &filter_mode, show_inactive);

        let (conn, screen_num) = match x11rb::connect(None) {
            Ok(pair) => pair,
            Err(e) => {
                let _ = writeln!(
                std::io::stderr(),
                "Error: no se pudo conectar al servidor X11 ({}). pulse-net requiere una sesión gráfica X11 o XWayland con DISPLAY configurado.",
                e
            );
                process::exit(1);
            }
        };
        let screen = &conn.setup().roots[screen_num];
        let win_id: Window = conn.generate_id()?;
        let gc_id: Gcontext = conn.generate_id()?;

        let monitor_h = query_monitor_height(&conn, screen.root, None, screen.height_in_pixels);
        let mut max_win_h: u32 = (monitor_h as u32)
            .saturating_sub(60)
            .max(260)
            .min(u16::MAX as u32);

        let (init_w, init_h) = if is_mini_desklet {
            (MINI_DESKLET_WIDTH as u16, MINI_DESKLET_HEIGHT as u16)
        } else {
            (
                880u16,
                ideal_window_height(initial_graphs, collector.show_top_processes).min(max_win_h)
                    as u16,
            )
        };

        let win_aux = CreateWindowAux::new()
            .background_pixel(screen.black_pixel)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::FOCUS_CHANGE
                    | EventMask::BUTTON_PRESS
                    | EventMask::POINTER_MOTION
                    | EventMask::LEAVE_WINDOW,
            );

        conn.create_window(
            screen.root_depth,
            win_id,
            screen.root,
            0,
            0,
            init_w,
            init_h,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &win_aux,
        )?;

        let title = "Pulse-Net — Suite Pulse (Tráfico TX/RX)";
        let ascii_title = "Pulse-Net - Suite Pulse (Trafico TX/RX)";
        conn.change_property8(
            PropMode::REPLACE,
            win_id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            ascii_title.as_bytes(),
        )?;

        // Set WM_CLASS so desktop environments match this window with the .desktop file
        conn.change_property8(
            PropMode::REPLACE,
            win_id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"pulse-net\0pulse-net\0",
        )?;

        // Establecer tamaño mínimo ICCCM (WM_NORMAL_HINTS) acorde al modo activo
        if is_mini_desklet {
            set_window_min_size(&conn, win_id, MINI_DESKLET_WIDTH, MINI_DESKLET_HEIGHT)?;
        } else {
            set_window_min_size(
                &conn,
                win_id,
                NORMAL_MIN_WIDTH,
                ideal_window_height(1, collector.show_top_processes).min(max_win_h),
            )?;
        }

        // Set _NET_WM_ICON for direct window manager / Alt-Tab icon rendering
        let net_wm_icon = conn.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
        conn.change_property32(
            PropMode::REPLACE,
            win_id,
            net_wm_icon,
            AtomEnum::CARDINAL,
            crate::icon::ICON_DATA,
        )?;

        let wm_protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
        let wm_delete_window = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
        let net_wm_name = conn.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
        let utf8_string = conn.intern_atom(false, b"UTF8_STRING")?.reply()?.atom;
        let net_wm_state = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
        let net_wm_state_above = conn
            .intern_atom(false, b"_NET_WM_STATE_ABOVE")?
            .reply()?
            .atom;

        conn.change_property8(
            PropMode::REPLACE,
            win_id,
            net_wm_name,
            utf8_string,
            title.as_bytes(),
        )?;
        conn.change_property32(
            PropMode::REPLACE,
            win_id,
            wm_protocols,
            AtomEnum::ATOM,
            &[wm_delete_window],
        )?;

        if is_mini_desklet {
            conn.change_property32(
                PropMode::REPLACE,
                win_id,
                net_wm_state,
                AtomEnum::ATOM,
                &[net_wm_state_above],
            )?;
        }

        conn.create_gc(gc_id, win_id, &Default::default())?;
        conn.map_window(win_id)?;
        conn.flush()?;

        let mut renderer = MrtgRenderer::new(init_w as u32, init_h as u32);
        let mut popup = ScalePopupState::new();
        let mut context_menu = ContextMenuState::default();
        let mut toast: Option<(String, bool, BootInstant)> = None;
        let mut pending_screenshot = false;
        let mut should_exit = false;
        let screenshot_worker = ScreenshotWorker::new();
        let mut freeze_state = FreezeState::default();
        let mut frozen_snapshot: Option<BTreeMap<String, InterfaceData>> = None;
        let mut frozen_processes: Option<(Vec<ProcessNetInfo>, ProcessQueryStatus, bool)> = None;
        let mut refresh_frozen_procs_once = false;
        let mut scroll_offset: usize = 0;
        let mut pressed_keys: HashSet<u8> = HashSet::new();
        let mut keymap = KeyboardMap::from_conn(&conn)?;
        if let Ok(c) = conn.xkb_per_client_flags(
            u16::from(xkb::ID::USE_CORE_KBD),
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
        ) {
            let _ = c.reply();
        }
        let xkb_map_events = xkb::EventType::NEW_KEYBOARD_NOTIFY | xkb::EventType::MAP_NOTIFY;
        if let Ok(c) = conn.xkb_select_events(
            u16::from(xkb::ID::USE_CORE_KBD),
            xkb::EventType::default(),
            xkb_map_events,
            xkb::MapPart::KEY_SYMS,
            xkb::MapPart::KEY_SYMS,
            &xkb::SelectEventsAux::new(),
        ) {
            let _ = c.check(); // sin XKB, seguir con MappingNotify del protocolo core
        }

        let mut cur_w = init_w as u32;
        let mut cur_h = init_h as u32;
        let mut saved_normal_size = (
            880u32,
            ideal_window_height(initial_graphs, collector.show_top_processes).min(max_win_h),
        );
        let mut last_vis_count = initial_graphs;
        let mut last_show_procs = collector.show_top_processes;
        let mut needs_redraw = true;
        let mut last_tick = BootInstant::now();

        let mut last_click_time: Option<Instant> = None;
        let mut last_click_pos: (f32, f32) = (0.0, 0.0);
        let mut last_click_card: Option<String> = None;

        loop {
            while let Some(event) = conn.poll_for_event()? {
                match event {
                    Event::Expose(ev) => {
                        if ev.count == 0 {
                            needs_redraw = true;
                        }
                    }
                    Event::MappingNotify(_)
                    | Event::XkbNewKeyboardNotify(_)
                    | Event::XkbMapNotify(_) => {
                        if let Ok(new_map) = KeyboardMap::from_conn(&conn) {
                            keymap = new_map;
                        }
                    }
                    Event::ConfigureNotify(ev) => {
                        let nw = ev.width as u32;
                        let nh = ev.height as u32;
                        if nw != cur_w || nh != cur_h {
                            cur_w = nw;
                            cur_h = nh;
                            if !is_mini_desklet {
                                saved_normal_size = (cur_w, cur_h);
                            }
                            renderer.resize(cur_w, cur_h);
                            needs_redraw = true;
                        }
                        // Actualizar el alto máximo según el monitor XRandR que contiene la ventana
                        if let Ok(cookie) = conn.translate_coordinates(win_id, screen.root, 0, 0) {
                            if let Ok(tr) = cookie.reply() {
                                let cx = i32::from(tr.dst_x) + (cur_w as i32 / 2);
                                let cy = i32::from(tr.dst_y) + (cur_h as i32 / 2);
                                let mon_h = query_monitor_height(
                                    &conn,
                                    screen.root,
                                    Some((cx, cy)),
                                    screen.height_in_pixels,
                                );
                                let new_max_h = (mon_h as u32)
                                    .saturating_sub(60)
                                    .max(260)
                                    .min(u16::MAX as u32);
                                if new_max_h != max_win_h {
                                    max_win_h = new_max_h;
                                    if !is_mini_desklet {
                                        let min_h =
                                            ideal_window_height(1, collector.show_top_processes)
                                                .min(max_win_h);
                                        set_window_min_size(
                                            &conn,
                                            win_id,
                                            NORMAL_MIN_WIDTH,
                                            min_h,
                                        )?;
                                        if cur_h > max_win_h {
                                            cur_h = max_win_h;
                                            saved_normal_size.1 = cur_h;
                                            renderer.resize(cur_w, cur_h);
                                            conn.configure_window(
                                                win_id,
                                                &ConfigureWindowAux::new()
                                                    .width(cur_w)
                                                    .height(cur_h),
                                            )?;
                                            conn.flush()?;
                                            needs_redraw = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Event::ClientMessage(ev) => {
                        if is_delete_message(&ev, wm_protocols, wm_delete_window) {
                            should_exit = true;
                            break;
                        }
                    }
                    Event::MotionNotify(ev) => {
                        if freeze_state.is_frozen && !is_minimal_mode && !is_mini_desklet {
                            freeze_state.hover_pos = Some((ev.event_x as f32, ev.event_y as f32));
                            needs_redraw = true;
                        }
                    }
                    Event::LeaveNotify(_) => {
                        if freeze_state.hover_pos.take().is_some() {
                            needs_redraw = true;
                        }
                    }
                    Event::ButtonPress(ev) => {
                        let mx = ev.event_x as f32;
                        let my = ev.event_y as f32;

                        match ev.detail {
                            // Clic Izquierdo (1)
                            1 => {
                                if context_menu.is_open {
                                    let mut clicked_action = None;
                                    for &(rect, action) in &renderer.context_item_hitboxes {
                                        if rect.contains(mx, my) {
                                            clicked_action = Some(action);
                                            break;
                                        }
                                    }
                                    context_menu.is_open = false;
                                    needs_redraw = true;
                                    last_click_time = None;
                                    if let Some(action) = clicked_action {
                                        match action {
                                            ContextAction::SaveScreenshot => {
                                                popup.is_open = false;
                                                popup.custom_input.clear();
                                                pending_screenshot = true;
                                            }
                                            ContextAction::ToggleFreeze => {
                                                freeze_state.is_frozen = !freeze_state.is_frozen;
                                                freeze_state.procs_post_pause = false;
                                                if freeze_state.is_frozen {
                                                    frozen_snapshot =
                                                        Some(collector.interfaces.clone());
                                                    if collector.show_top_processes
                                                        && !is_mini_desklet
                                                    {
                                                        frozen_processes = Some((
                                                            collector.top_processes.clone(),
                                                            collector.process_status,
                                                            collector.ip_map_available,
                                                        ));
                                                        refresh_frozen_procs_once = collector
                                                            .process_status
                                                            == ProcessQueryStatus::Loading;
                                                    } else {
                                                        frozen_processes = None;
                                                        refresh_frozen_procs_once = false;
                                                    }
                                                } else {
                                                    frozen_snapshot = None;
                                                    frozen_processes = None;
                                                    refresh_frozen_procs_once = false;
                                                    freeze_state.hover_pos = None;
                                                    if !is_minimal_mode
                                                        && collector.show_top_processes
                                                        && !is_mini_desklet
                                                    {
                                                        collector.reopen_top_processes();
                                                    }
                                                }
                                            }
                                            ContextAction::ToggleStyle => {
                                                graph_style = graph_style.toggle();
                                            }
                                            ContextAction::ToggleScaleType => {
                                                scale_type = scale_type.toggle();
                                            }
                                            ContextAction::ToggleTheme => {
                                                theme_mode = theme_mode.toggle();
                                            }
                                            ContextAction::ToggleMiniDesklet => {
                                                is_mini_desklet = !is_mini_desklet;
                                                freeze_state.hover_pos = None;
                                                if is_mini_desklet {
                                                    popup.is_open = false;
                                                    popup.custom_input.clear();
                                                    saved_normal_size = (cur_w, cur_h);
                                                    cur_w = MINI_DESKLET_WIDTH;
                                                    cur_h = MINI_DESKLET_HEIGHT;
                                                    set_window_min_size(
                                                        &conn,
                                                        win_id,
                                                        MINI_DESKLET_WIDTH,
                                                        MINI_DESKLET_HEIGHT,
                                                    )?;
                                                    renderer.resize(cur_w, cur_h);
                                                    conn.configure_window(
                                                        win_id,
                                                        &ConfigureWindowAux::new()
                                                            .width(cur_w)
                                                            .height(cur_h),
                                                    )?;
                                                    set_window_always_on_top(
                                                        &conn,
                                                        screen.root,
                                                        win_id,
                                                        net_wm_state,
                                                        net_wm_state_above,
                                                        true,
                                                    )?;
                                                } else {
                                                    cur_w =
                                                        saved_normal_size.0.max(NORMAL_MIN_WIDTH);
                                                    cur_h = saved_normal_size.1.min(max_win_h);
                                                    set_window_min_size(
                                                        &conn,
                                                        win_id,
                                                        NORMAL_MIN_WIDTH,
                                                        ideal_window_height(
                                                            1,
                                                            collector.show_top_processes,
                                                        )
                                                        .min(max_win_h),
                                                    )?;
                                                    renderer.resize(cur_w, cur_h);
                                                    conn.configure_window(
                                                        win_id,
                                                        &ConfigureWindowAux::new()
                                                            .width(cur_w)
                                                            .height(cur_h),
                                                    )?;
                                                    set_window_always_on_top(
                                                        &conn,
                                                        screen.root,
                                                        win_id,
                                                        net_wm_state,
                                                        net_wm_state_above,
                                                        false,
                                                    )?;
                                                    if !is_minimal_mode
                                                        && collector.show_top_processes
                                                    {
                                                        if !freeze_state.is_frozen {
                                                            collector.reopen_top_processes();
                                                        } else if frozen_processes.is_none()
                                                            || freeze_state.procs_post_pause
                                                            || matches!(
                                                                frozen_processes,
                                                                Some((
                                                                    _,
                                                                    ProcessQueryStatus::Loading,
                                                                    _
                                                                ))
                                                            )
                                                        {
                                                            frozen_processes = Some((
                                                                Vec::new(),
                                                                ProcessQueryStatus::Loading,
                                                                true,
                                                            ));
                                                            refresh_frozen_procs_once = true;
                                                            freeze_state.procs_post_pause = true;
                                                            collector.reopen_top_processes();
                                                        }
                                                    }
                                                }
                                                conn.flush()?;
                                            }
                                            ContextAction::ToggleProcesses => {
                                                if !is_minimal_mode {
                                                    collector.show_top_processes =
                                                        !collector.show_top_processes;
                                                    if !is_mini_desklet {
                                                        set_window_min_size(
                                                            &conn,
                                                            win_id,
                                                            NORMAL_MIN_WIDTH,
                                                            ideal_window_height(
                                                                1,
                                                                collector.show_top_processes,
                                                            )
                                                            .min(max_win_h),
                                                        )?;
                                                    }
                                                    if collector.show_top_processes
                                                        && !is_mini_desklet
                                                    {
                                                        if !freeze_state.is_frozen {
                                                            collector.reopen_top_processes();
                                                        } else if frozen_processes.is_none()
                                                            || freeze_state.procs_post_pause
                                                            || matches!(
                                                                frozen_processes,
                                                                Some((
                                                                    _,
                                                                    ProcessQueryStatus::Loading,
                                                                    _
                                                                ))
                                                            )
                                                        {
                                                            frozen_processes = Some((
                                                                Vec::new(),
                                                                ProcessQueryStatus::Loading,
                                                                true,
                                                            ));
                                                            refresh_frozen_procs_once = true;
                                                            freeze_state.procs_post_pause = true;
                                                            collector.reopen_top_processes();
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else if popup.is_open {
                                    let mut clicked_preset = None;
                                    for &(rect, mode) in &renderer.popup_item_hitboxes {
                                        if rect.contains(mx, my) {
                                            clicked_preset = Some(mode);
                                            break;
                                        }
                                    }
                                    if let Some(chosen) = clicked_preset {
                                        scale_mode = chosen;
                                        popup.is_open = false;
                                        popup.custom_input.clear();
                                        needs_redraw = true;
                                    } else if let Some(box_rect) = renderer.popup_box_hitbox {
                                        if !box_rect.contains(mx, my) {
                                            popup.is_open = false;
                                            popup.custom_input.clear();
                                            needs_redraw = true;
                                        }
                                    } else {
                                        popup.is_open = false;
                                        popup.custom_input.clear();
                                        needs_redraw = true;
                                    }
                                    last_click_time = None;
                                    last_click_card = None;
                                } else {
                                    let hit_yaxis =
                                        renderer.yaxis_hitboxes.iter().any(|r| r.contains(mx, my));
                                    if hit_yaxis {
                                        popup.is_open = true;
                                        popup.anchor_y = (my - 30.0).max(4.0);
                                        popup.custom_input.clear();
                                        needs_redraw = true;
                                        last_click_time = None;
                                        last_click_card = None;
                                    } else {
                                        let clicked_card = renderer
                                            .card_hitboxes
                                            .iter()
                                            .find(|(rect, _)| rect.contains(mx, my))
                                            .map(|(_, name)| name.clone());
                                        let now_click = Instant::now();
                                        let is_double_click = if let Some(prev_t) = last_click_time
                                        {
                                            now_click.duration_since(prev_t)
                                                <= Duration::from_millis(400)
                                                && (mx - last_click_pos.0).abs() <= 16.0
                                                && (my - last_click_pos.1).abs() <= 16.0
                                                && clicked_card.is_some()
                                                && clicked_card == last_click_card
                                        } else {
                                            false
                                        };

                                        if is_double_click {
                                            last_click_time = None;
                                            last_click_card = None;

                                            if let Some(iface_name) = clicked_card {
                                                match &filter_mode {
                                                    FilterMode::SingleName(cur)
                                                        if cur == &iface_name =>
                                                    {
                                                        filter_mode = FilterMode::AllActive;
                                                    }
                                                    _ => {
                                                        filter_mode =
                                                            FilterMode::SingleName(iface_name);
                                                    }
                                                }
                                                needs_redraw = true;
                                            }
                                        } else {
                                            last_click_time = Some(now_click);
                                            last_click_pos = (mx, my);
                                            last_click_card = clicked_card;
                                        }
                                    }
                                }
                            }
                            // Clic Derecho (3): si cae sobre el menú contextual abierto lo cierra; si no, preset rápido en eje Y o menú contextual
                            3 => {
                                let hit_ctx = context_menu.is_open
                                    && renderer
                                        .context_box_hitbox
                                        .map(|r| r.contains(mx, my))
                                        .unwrap_or(false);
                                if hit_ctx {
                                    context_menu.is_open = false;
                                    needs_redraw = true;
                                    continue;
                                }
                                let hit_yaxis =
                                    renderer.yaxis_hitboxes.iter().any(|r| r.contains(mx, my));
                                let hit_popup = popup.is_open
                                    && renderer
                                        .popup_box_hitbox
                                        .map(|r| r.contains(mx, my))
                                        .unwrap_or(false);
                                if hit_yaxis || hit_popup {
                                    context_menu.is_open = false;
                                    scale_mode = scale_mode.next();
                                    needs_redraw = true;
                                } else {
                                    popup.is_open = false;
                                    popup.custom_input.clear();
                                    context_menu.is_open = true;
                                    context_menu.anchor_x = mx;
                                    context_menu.anchor_y = my;
                                    needs_redraw = true;
                                }
                            }
                            // Rueda arriba (4)
                            4 => {
                                if context_menu.is_open {
                                    continue;
                                }
                                let hit_yaxis =
                                    renderer.yaxis_hitboxes.iter().any(|r| r.contains(mx, my));
                                if hit_yaxis || popup.is_open {
                                    scale_mode = scale_mode.prev();
                                    needs_redraw = true;
                                } else if !is_mini_desklet && scroll_offset > 0 {
                                    scroll_offset = scroll_offset.saturating_sub(1);
                                    needs_redraw = true;
                                }
                            }
                            // Rueda abajo (5)
                            5 => {
                                if context_menu.is_open {
                                    continue;
                                }
                                let hit_yaxis =
                                    renderer.yaxis_hitboxes.iter().any(|r| r.contains(mx, my));
                                if hit_yaxis || popup.is_open {
                                    scale_mode = scale_mode.next();
                                    needs_redraw = true;
                                } else if !is_mini_desklet {
                                    scroll_offset = scroll_offset.saturating_add(1);
                                    needs_redraw = true;
                                }
                            }
                            _ => {}
                        }
                    }
                    Event::KeyRelease(ev) => {
                        pressed_keys.remove(&ev.detail);
                    }
                    Event::FocusOut(_) => {
                        pressed_keys.clear();
                    }
                    Event::KeyPress(ev) => {
                        let is_repeat = !pressed_keys.insert(ev.detail);
                        let key_state = u16::from(ev.state);
                        // Ignorar combinaciones con Ctrl (0x04), Alt/Mod1 (0x08) o Super/Mod4 (0x40)
                        if key_state & (0x0004 | 0x0008 | 0x0040) != 0 {
                            continue;
                        }
                        let sym = keymap.keysym(ev.detail, key_state);

                        // En el selector de escala abierto, permitir dígitos/punto antes de filtrar AltGr (Mod5)
                        if popup.is_open {
                            if let Some(digit) = keymap.digit_or_dot(ev.detail, key_state) {
                                let duplicate_dot =
                                    digit == '.' && popup.custom_input.contains('.');
                                if !duplicate_dot && popup.custom_input.len() < 12 {
                                    popup.custom_input.push(digit);
                                    needs_redraw = true;
                                }
                                continue;
                            }
                        }

                        // Ignorar AltGr (Mod5, 0x80) y autorrepetición en atajos (permitiendo scroll repetido)
                        if should_ignore_shortcut(key_state, is_repeat, sym) {
                            continue;
                        }

                        if context_menu.is_open
                            && matches!(sym, XK_ESCAPE | XK_LOWER_Q | XK_UPPER_Q)
                        {
                            context_menu.is_open = false;
                            needs_redraw = true;
                            continue;
                        }

                        if popup.is_open {
                            match sym {
                                XK_BACKSPACE => {
                                    popup.custom_input.pop();
                                    needs_redraw = true;
                                    continue;
                                }
                                XK_RETURN | XK_KP_ENTER => {
                                    if is_repeat {
                                        continue;
                                    }
                                    let trimmed = popup.custom_input.trim();
                                    if trimmed.is_empty() {
                                        popup.is_open = false;
                                    } else if let Ok(val) = trimmed.parse::<f64>() {
                                        if val.is_finite() && (0.1..=MAX_ISP_MBPS).contains(&val) {
                                            scale_mode =
                                                ScaleMode::FixedMbps(normalize_manual_mbps(val));
                                            popup.is_open = false;
                                            popup.custom_input.clear();
                                        } else {
                                            popup.custom_input.clear();
                                        }
                                    } else {
                                        popup.custom_input.clear();
                                    }
                                    needs_redraw = true;
                                    continue;
                                }
                                XK_ESCAPE | XK_LOWER_Q | XK_UPPER_Q => {
                                    popup.is_open = false;
                                    popup.custom_input.clear();
                                    needs_redraw = true;
                                    continue;
                                }
                                _ => {}
                            }
                        }

                        if context_menu.is_open
                            && is_recognized_shortcut(
                                sym,
                                &keymap,
                                ev.detail,
                                key_state,
                                is_minimal_mode,
                            )
                        {
                            context_menu.is_open = false;
                            needs_redraw = true;
                        }

                        match sym {
                            XK_LOWER_Q | XK_UPPER_Q | XK_ESCAPE => {
                                should_exit = true;
                                break;
                            }
                            // Espacio: Pausar / Descongelar visualización con snapshot real
                            XK_SPACE => {
                                freeze_state.is_frozen = !freeze_state.is_frozen;
                                freeze_state.procs_post_pause = false;
                                if freeze_state.is_frozen {
                                    frozen_snapshot = Some(collector.interfaces.clone());
                                    if collector.show_top_processes && !is_mini_desklet {
                                        frozen_processes = Some((
                                            collector.top_processes.clone(),
                                            collector.process_status,
                                            collector.ip_map_available,
                                        ));
                                        refresh_frozen_procs_once =
                                            collector.process_status == ProcessQueryStatus::Loading;
                                    } else {
                                        frozen_processes = None;
                                        refresh_frozen_procs_once = false;
                                    }
                                } else {
                                    frozen_snapshot = None;
                                    frozen_processes = None;
                                    refresh_frozen_procs_once = false;
                                    freeze_state.hover_pos = None;
                                    if !is_minimal_mode
                                        && collector.show_top_processes
                                        && !is_mini_desklet
                                    {
                                        collector.reopen_top_processes();
                                    }
                                }
                                needs_redraw = true;
                            }
                            // O: Alternar Clásico Pulse <-> Opuesto wmnet
                            XK_LOWER_O | XK_UPPER_O => {
                                graph_style = graph_style.toggle();
                                needs_redraw = true;
                            }
                            // L: Alternar Lineal <-> Logarítmica
                            XK_LOWER_L | XK_UPPER_L => {
                                scale_type = scale_type.toggle();
                                needs_redraw = true;
                            }
                            // M o D: Alternar Mini-Desklet con EWMH Always-on-Top
                            XK_LOWER_M | XK_UPPER_M | XK_LOWER_D | XK_UPPER_D => {
                                is_mini_desklet = !is_mini_desklet;
                                freeze_state.hover_pos = None;
                                if is_mini_desklet {
                                    popup.is_open = false;
                                    popup.custom_input.clear();
                                    saved_normal_size = (cur_w, cur_h);
                                    cur_w = MINI_DESKLET_WIDTH;
                                    cur_h = MINI_DESKLET_HEIGHT;
                                    set_window_min_size(
                                        &conn,
                                        win_id,
                                        MINI_DESKLET_WIDTH,
                                        MINI_DESKLET_HEIGHT,
                                    )?;
                                    renderer.resize(cur_w, cur_h);
                                    conn.configure_window(
                                        win_id,
                                        &ConfigureWindowAux::new().width(cur_w).height(cur_h),
                                    )?;
                                    set_window_always_on_top(
                                        &conn,
                                        screen.root,
                                        win_id,
                                        net_wm_state,
                                        net_wm_state_above,
                                        true,
                                    )?;
                                } else {
                                    cur_w = saved_normal_size.0.max(NORMAL_MIN_WIDTH);
                                    cur_h = saved_normal_size.1.min(max_win_h);
                                    set_window_min_size(
                                        &conn,
                                        win_id,
                                        NORMAL_MIN_WIDTH,
                                        ideal_window_height(1, collector.show_top_processes)
                                            .min(max_win_h),
                                    )?;
                                    renderer.resize(cur_w, cur_h);
                                    conn.configure_window(
                                        win_id,
                                        &ConfigureWindowAux::new().width(cur_w).height(cur_h),
                                    )?;
                                    set_window_always_on_top(
                                        &conn,
                                        screen.root,
                                        win_id,
                                        net_wm_state,
                                        net_wm_state_above,
                                        false,
                                    )?;
                                    if !is_minimal_mode && collector.show_top_processes {
                                        if !freeze_state.is_frozen {
                                            collector.reopen_top_processes();
                                        } else if frozen_processes.is_none()
                                            || freeze_state.procs_post_pause
                                            || matches!(
                                                frozen_processes,
                                                Some((_, ProcessQueryStatus::Loading, _))
                                            )
                                        {
                                            frozen_processes = Some((
                                                Vec::new(),
                                                ProcessQueryStatus::Loading,
                                                true,
                                            ));
                                            refresh_frozen_procs_once = true;
                                            freeze_state.procs_post_pause = true;
                                            collector.reopen_top_processes();
                                        }
                                    }
                                }
                                conn.flush()?;
                                needs_redraw = true;
                            }
                            // P: Cajón de procesos top (deshabilitado en modo minimal)
                            XK_LOWER_P | XK_UPPER_P => {
                                if is_minimal_mode {
                                    continue;
                                }
                                collector.show_top_processes = !collector.show_top_processes;
                                if !is_mini_desklet {
                                    set_window_min_size(
                                        &conn,
                                        win_id,
                                        NORMAL_MIN_WIDTH,
                                        ideal_window_height(1, collector.show_top_processes)
                                            .min(max_win_h),
                                    )?;
                                }
                                if collector.show_top_processes && !is_mini_desklet {
                                    if !freeze_state.is_frozen {
                                        collector.reopen_top_processes();
                                    } else if frozen_processes.is_none()
                                        || freeze_state.procs_post_pause
                                        || matches!(
                                            frozen_processes,
                                            Some((_, ProcessQueryStatus::Loading, _))
                                        )
                                    {
                                        // Relanzar consulta post-pausa si no había snapshot del instante pausado
                                        frozen_processes =
                                            Some((Vec::new(), ProcessQueryStatus::Loading, true));
                                        refresh_frozen_procs_once = true;
                                        freeze_state.procs_post_pause = true;
                                        collector.reopen_top_processes();
                                    }
                                }
                                needs_redraw = true;
                            }
                            // U: cambiar modo de escala
                            XK_LOWER_U | XK_UPPER_U => {
                                scale_mode = scale_mode.next();
                                needs_redraw = true;
                            }
                            // H: alternar curva Half-Duplex
                            XK_LOWER_H | XK_UPPER_H => {
                                show_half_duplex_total = !show_half_duplex_total;
                                needs_redraw = true;
                            }
                            // T: alternar tema
                            XK_LOWER_T | XK_UPPER_T => {
                                theme_mode = theme_mode.toggle();
                                needs_redraw = true;
                            }
                            // A: todas las interfaces activas
                            XK_LOWER_A | XK_UPPER_A => {
                                filter_mode = FilterMode::AllActive;
                                show_inactive = false;
                                scroll_offset = 0;
                                needs_redraw = true;
                            }
                            // S / F12: Guardar captura PNG limpia de la ventana
                            XK_LOWER_S | XK_UPPER_S | XK_F12 => {
                                context_menu.is_open = false;
                                popup.is_open = false;
                                popup.custom_input.clear();
                                pending_screenshot = true;
                                needs_redraw = true;
                            }
                            // I: alternar inactivas
                            XK_LOWER_I | XK_UPPER_I => {
                                show_inactive = !show_inactive;
                                needs_redraw = true;
                            }
                            // Flechas / RePág / AvPág (y equivalentes del keypad con NumLock apagado): scroll vertical
                            XK_UP | XK_PAGE_UP => {
                                if !is_mini_desklet && scroll_offset > 0 {
                                    scroll_offset = scroll_offset.saturating_sub(1);
                                    needs_redraw = true;
                                }
                            }
                            XK_KP_UP | XK_KP_PAGE_UP if key_state & 0x0010 == 0 => {
                                if !is_mini_desklet && scroll_offset > 0 {
                                    scroll_offset = scroll_offset.saturating_sub(1);
                                    needs_redraw = true;
                                }
                            }
                            XK_DOWN | XK_PAGE_DOWN => {
                                if !is_mini_desklet {
                                    scroll_offset = scroll_offset.saturating_add(1);
                                    needs_redraw = true;
                                }
                            }
                            XK_KP_DOWN | XK_KP_PAGE_DOWN if key_state & 0x0010 == 0 => {
                                if !is_mini_desklet {
                                    scroll_offset = scroll_offset.saturating_add(1);
                                    needs_redraw = true;
                                }
                            }
                            // 1..4 (fila superior en cualquier layout, o teclado numérico con NumLock encendido)
                            _ => {
                                if let Some(ch @ '1'..='4') =
                                    keymap.digit_or_dot(ev.detail, key_state)
                                {
                                    let idx = (ch as u8 - b'1') as usize;
                                    let source_map =
                                        frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                                    let all_ordered =
                                        ordered_interfaces_from(source_map, show_inactive);
                                    if let Some(&iface) = all_ordered.get(idx) {
                                        filter_mode = FilterMode::SingleName(iface.name.clone());
                                        scroll_offset = 0;
                                        needs_redraw = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            let drawer_visible =
                !is_mini_desklet && !is_minimal_mode && collector.show_top_processes;
            let active_proc_filter_owned: Option<String> = match &filter_mode {
                FilterMode::SingleName(name) => Some(name.clone()),
                _ => {
                    let all_ordered = ordered_interfaces_from(&collector.interfaces, show_inactive);
                    let max_vis = max_visible_cards_for_height(cur_h, drawer_visible);
                    let max_scroll = all_ordered.len().saturating_sub(max_vis);
                    let eff_scroll = scroll_offset.min(max_scroll);
                    let visible_count = all_ordered.len().saturating_sub(eff_scroll).min(max_vis);
                    if visible_count == 1 {
                        all_ordered.get(eff_scroll).map(|i| i.name.clone())
                    } else {
                        None
                    }
                }
            };
            let (async_updated, procs_updated) =
                collector.poll_async_results(drawer_visible, active_proc_filter_owned.as_deref());
            if procs_updated && freeze_state.is_frozen && refresh_frozen_procs_once {
                frozen_processes = Some((
                    collector.top_processes.clone(),
                    collector.process_status,
                    collector.ip_map_available,
                ));
                refresh_frozen_procs_once = false;
                freeze_state.procs_post_pause = true;
                needs_redraw = true;
            } else if async_updated && !freeze_state.is_frozen {
                needs_redraw = true;
            }

            while let Ok(res) = screenshot_worker.res_rx.try_recv() {
                match res {
                    Ok(path) => {
                        let fname = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("captura.png");
                        let _ = writeln!(std::io::stdout(), "Captura guardada: {}", path.display());
                        toast = Some((
                            format!("✓ Captura: {}", fname),
                            false,
                            BootInstant::now() + Duration::from_millis(2500),
                        ));
                    }
                    Err(e) => {
                        let _ = writeln!(std::io::stderr(), "Error al guardar captura PNG: {}", e);
                        toast = Some((
                            format!("Error al guardar PNG: {}", e),
                            true,
                            BootInstant::now() + Duration::from_millis(3000),
                        ));
                    }
                }
                needs_redraw = true;
            }

            let now = BootInstant::now();
            if let Some((_, _, until)) = &toast {
                if now >= *until {
                    toast = None;
                    needs_redraw = true;
                }
            }
            if now.duration_since(last_tick) >= Duration::from_secs(1) {
                collector.sample(drawer_visible && !freeze_state.is_frozen);
                last_tick += Duration::from_secs(1);
                if now.duration_since(last_tick) >= Duration::from_millis(500) {
                    last_tick = now;
                }
                if !freeze_state.is_frozen {
                    needs_redraw = true;
                }
            }

            if needs_redraw {
                let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                let all_ordered = ordered_interfaces_from(source_map, show_inactive);
                let (selected, filter_label): (Vec<&InterfaceData>, String) = match &filter_mode {
                    FilterMode::AllActive => {
                        let lbl = if show_inactive {
                            "Todas las interfaces".to_string()
                        } else {
                            "Interfaces activas".to_string()
                        };
                        (all_ordered, lbl)
                    }
                    FilterMode::SingleName(name) => {
                        if let Some(iface) = source_map.get(name) {
                            (vec![iface], format!("Solo {}", name))
                        } else if is_mini_desklet {
                            (Vec::new(), format!("{} (no disponible)", name))
                        } else {
                            (Vec::new(), format!("{} (no disponible — A: todas)", name))
                        }
                    }
                };

                let vis_count = selected.len().max(1);
                if vis_count != last_vis_count || collector.show_top_processes != last_show_procs {
                    last_vis_count = vis_count;
                    last_show_procs = collector.show_top_processes;
                    if is_mini_desklet {
                        saved_normal_size.1 =
                            ideal_window_height(vis_count, collector.show_top_processes)
                                .min(max_win_h);
                    } else {
                        resize_window_to_fit(
                            &conn,
                            win_id,
                            cur_w,
                            &mut cur_h,
                            max_win_h,
                            &mut renderer,
                            vis_count,
                            collector.show_top_processes,
                        )?;
                        saved_normal_size = (cur_w, cur_h);
                    }
                }

                let (procs_slice, proc_status, ip_map_ok) = match &frozen_processes {
                    Some((procs, status, ip_ok)) => (procs.as_slice(), *status, *ip_ok),
                    None => (
                        collector.top_processes.as_slice(),
                        collector.process_status,
                        collector.ip_map_available,
                    ),
                };

                let explicit_filter_iface = match &filter_mode {
                    FilterMode::SingleName(name) => Some(name.as_str()),
                    FilterMode::AllActive => None,
                };

                renderer.render(
                    &selected,
                    scale_mode,
                    scale_type,
                    theme_mode,
                    graph_style,
                    show_half_duplex_total,
                    &filter_label,
                    explicit_filter_iface,
                    &popup,
                    freeze_state,
                    procs_slice,
                    proc_status,
                    ip_map_ok,
                    collector.show_top_processes,
                    is_mini_desklet,
                    is_minimal_mode,
                    &mut scroll_offset,
                );

                if pending_screenshot {
                    pending_screenshot = false;
                    if let Err(msg) = screenshot_worker.enqueue(renderer.pixmap.clone()) {
                        let _ =
                            writeln!(std::io::stderr(), "Error al guardar captura PNG: {}", msg);
                        toast = Some((
                            msg.to_string(),
                            true,
                            BootInstant::now() + Duration::from_millis(2000),
                        ));
                    }
                }

                if should_exit {
                    return Ok(());
                }

                if let Some((ref msg, is_err, _)) = toast {
                    renderer.draw_toast(msg, is_err, theme_mode);
                }
                if context_menu.is_open {
                    renderer.draw_context_menu(
                        &context_menu,
                        theme_mode,
                        freeze_state.is_frozen,
                        is_mini_desklet,
                        is_minimal_mode,
                    );
                }

                present_buffer_chunked(
                    &conn,
                    win_id,
                    gc_id,
                    screen.root_depth,
                    renderer.pixmap.width() as u16,
                    renderer.pixmap.height() as u16,
                    &renderer.x11_bgra_buf,
                )?;
                conn.flush()?;
                needs_redraw = false;
            }

            if should_exit {
                return Ok(());
            }

            thread::sleep(Duration::from_millis(30));
        }
    }
}

// X11 KeySym constants (layout-independent)
#[cfg(not(windows))]
use x11_keysyms::*;
#[cfg(not(windows))]
mod x11_keysyms {
    pub const XK_SPACE: u32 = 0x0020;
    pub const XK_COMMA: u32 = 0x002c;
    pub const XK_PERIOD: u32 = 0x002e;
    pub const XK_0: u32 = 0x0030;
    pub const XK_9: u32 = 0x0039;
    pub const XK_UPPER_A: u32 = 0x0041;
    pub const XK_UPPER_D: u32 = 0x0044;
    pub const XK_UPPER_H: u32 = 0x0048;
    pub const XK_UPPER_I: u32 = 0x0049;
    pub const XK_UPPER_L: u32 = 0x004c;
    pub const XK_UPPER_M: u32 = 0x004d;
    pub const XK_UPPER_O: u32 = 0x004f;
    pub const XK_UPPER_P: u32 = 0x0050;
    pub const XK_UPPER_Q: u32 = 0x0051;
    pub const XK_UPPER_S: u32 = 0x0053;
    pub const XK_UPPER_T: u32 = 0x0054;
    pub const XK_UPPER_U: u32 = 0x0055;
    pub const XK_LOWER_A: u32 = 0x0061;
    pub const XK_LOWER_D: u32 = 0x0064;
    pub const XK_LOWER_H: u32 = 0x0068;
    pub const XK_LOWER_I: u32 = 0x0069;
    pub const XK_LOWER_L: u32 = 0x006c;
    pub const XK_LOWER_M: u32 = 0x006d;
    pub const XK_LOWER_O: u32 = 0x006f;
    pub const XK_LOWER_P: u32 = 0x0070;
    pub const XK_LOWER_Q: u32 = 0x0071;
    pub const XK_LOWER_S: u32 = 0x0073;
    pub const XK_LOWER_T: u32 = 0x0074;
    pub const XK_LOWER_U: u32 = 0x0075;
    pub const XK_F12: u32 = 0xffc9;
    pub const XK_BACKSPACE: u32 = 0xff08;
    pub const XK_RETURN: u32 = 0xff0d;
    pub const XK_ESCAPE: u32 = 0xff1b;
    pub const XK_UP: u32 = 0xff52;
    pub const XK_DOWN: u32 = 0xff54;
    pub const XK_PAGE_UP: u32 = 0xff55;
    pub const XK_PAGE_DOWN: u32 = 0xff56;
    pub const XK_KP_UP: u32 = 0xff97;
    pub const XK_KP_DOWN: u32 = 0xff99;
    pub const XK_KP_PAGE_UP: u32 = 0xff9a;
    pub const XK_KP_PAGE_DOWN: u32 = 0xff9b;
    pub const XK_KP_ENTER: u32 = 0xff8d;
    pub const XK_KP_SEPARATOR: u32 = 0xffac;
    pub const XK_KP_DECIMAL: u32 = 0xffae;
    pub const XK_KP_0: u32 = 0xffb0;
    pub const XK_KP_9: u32 = 0xffb9;
}

#[cfg(not(windows))]
struct KeyGroups {
    groups: Vec<Vec<u32>>,
}

#[cfg(not(windows))]
struct KeyboardMap {
    min_keycode: u8,
    keys: Vec<KeyGroups>,
}

#[cfg(not(windows))]
impl KeyboardMap {
    fn from_conn<C: Connection>(conn: &C) -> Result<Self, Box<dyn std::error::Error>> {
        // Inicializar la extensión XKB (1.0) para que el servidor X informe el grupo de layout activo
        // en los bits 13..=14 de KeyPressEvent.state y leer la tabla exacta de hasta 4 grupos.
        let xkb_ok = conn
            .xkb_use_extension(1, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.supported)
            .unwrap_or(false);

        if xkb_ok {
            if let Ok(cookie) = conn.xkb_get_map(
                u16::from(xkb::ID::USE_CORE_KBD),
                xkb::MapPart::KEY_SYMS,
                xkb::MapPart::default(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                xkb::VMod::default(),
                0,
                0,
                0,
                0,
                0,
                0,
            ) {
                if let Ok(reply) = cookie.reply() {
                    if let Some(syms_rtrn) = reply.map.syms_rtrn {
                        let keys = syms_rtrn
                            .into_iter()
                            .map(|ksm| {
                                let num_groups = ((ksm.group_info & 0x0f) as usize).clamp(1, 4);
                                let width = (ksm.width as usize).max(1);
                                let mut groups = Vec::with_capacity(num_groups);
                                for g in 0..num_groups {
                                    let start = g * width;
                                    if start >= ksm.syms.len() {
                                        break;
                                    }
                                    let end = (start + width).min(ksm.syms.len());
                                    groups.push(ksm.syms[start..end].to_vec());
                                }
                                KeyGroups { groups }
                            })
                            .collect();
                        return Ok(Self {
                            min_keycode: reply.first_key_sym,
                            keys,
                        });
                    }
                }
            }
        }

        // Respaldo al protocolo core si el servidor X no soporta XKB
        let min_kc = conn.setup().min_keycode;
        let max_kc = conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let reply = conn.get_keyboard_mapping(min_kc, count)?.reply()?;
        let per_kc = reply.keysyms_per_keycode as usize;
        let mut keys = Vec::with_capacity(count as usize);
        for idx in 0..(count as usize) {
            let base = idx * per_kc;
            let mut groups = Vec::new();
            if per_kc > 0 && base < reply.keysyms.len() {
                let g0_end = (base + 2).min(base + per_kc).min(reply.keysyms.len());
                groups.push(reply.keysyms[base..g0_end].to_vec());
                if per_kc > 2 && base + 2 < reply.keysyms.len() {
                    let g1_end = (base + 4).min(base + per_kc).min(reply.keysyms.len());
                    groups.push(reply.keysyms[base + 2..g1_end].to_vec());
                }
            }
            keys.push(KeyGroups { groups });
        }
        Ok(Self {
            min_keycode: min_kc,
            keys,
        })
    }

    fn active_group_index<'a>(&self, key: &'a KeyGroups, state: u16) -> Option<&'a [u32]> {
        if key.groups.is_empty() {
            return None;
        }
        let group = ((state >> 13) & 0x3) as usize;
        let g = if group < key.groups.len() {
            group
        } else {
            group % key.groups.len()
        };
        key.groups.get(g).map(Vec::as_slice)
    }

    fn keysym(&self, keycode: u8, state: u16) -> u32 {
        if keycode < self.min_keycode {
            return 0;
        }
        let Some(key) = self.keys.get((keycode - self.min_keycode) as usize) else {
            return 0;
        };
        let sym_active = self
            .active_group_index(key, state)
            .and_then(|lvls| lvls.first().copied())
            .filter(|&s| s != 0)
            .or_else(|| key.groups.first().and_then(|lvls| lvls.first().copied()))
            .unwrap_or(0);
        if sym_active < 0x0100 || (0xff00..=0xffff).contains(&sym_active) {
            return sym_active;
        }
        // Si el grupo activo es no latino (cirílico, griego, etc.), buscar letra latina en otros grupos
        for group in &key.groups {
            for &sym in group {
                if (0x0041..=0x005a).contains(&sym) || (0x0061..=0x007a).contains(&sym) {
                    return sym;
                }
            }
        }
        sym_active
    }

    /// Busca dígitos (0-9, KP_0-KP_9) o separador decimal en los niveles 0..2 del grupo activo
    /// (y como respaldo en el grupo 0) para soportar hasta 4 layouts XKB, NumLock y AZERTY.
    fn digit_or_dot(&self, keycode: u8, state: u16) -> Option<char> {
        if keycode < self.min_keycode {
            return None;
        }
        let numlock_on = state & 0x0010 != 0;
        let key = self.keys.get((keycode - self.min_keycode) as usize)?;
        if let Some(lvls) = self.active_group_index(key, state) {
            for &sym in lvls.iter().take(2) {
                if let Some(ch) = keysym_to_digit_or_dot(sym, numlock_on) {
                    return Some(ch);
                }
            }
        }
        if let Some(g0) = key.groups.first() {
            for &sym in g0.iter().take(2) {
                if let Some(ch) = keysym_to_digit_or_dot(sym, numlock_on) {
                    return Some(ch);
                }
            }
        }
        None
    }
}

#[cfg(not(windows))]
fn keysym_to_digit_or_dot(sym: u32, numlock_on: bool) -> Option<char> {
    match sym {
        XK_0..=XK_9 => char::from_u32(sym),
        XK_PERIOD | XK_COMMA => Some('.'),
        XK_KP_0..=XK_KP_9 if numlock_on => char::from_u32(XK_0 + (sym - XK_KP_0)),
        XK_KP_DECIMAL | XK_KP_SEPARATOR if numlock_on => Some('.'),
        _ => None,
    }
}

#[cfg(not(windows))]
fn set_window_always_on_top<C: Connection>(
    conn: &C,
    root: Window,
    win_id: Window,
    net_wm_state: u32,
    net_wm_state_above: u32,
    above: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let action: u32 = if above { 1 } else { 0 }; // _NET_WM_STATE_ADD = 1, _NET_WM_STATE_REMOVE = 0
    let ev = ClientMessageEvent::new(
        32,
        win_id,
        net_wm_state,
        [action, net_wm_state_above, 0, 1, 0],
    );
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ev,
    )?;
    Ok(())
}

#[cfg(not(windows))]
fn set_window_min_size<C: Connection>(
    conn: &C,
    win_id: Window,
    min_w: u32,
    min_h: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    // Estructura ICCCM WM_SIZE_HINTS (18 valores CARD32): flags[0] = PMinSize (1 << 4), min_width[5], min_height[6]
    let mut hints = [0u32; 18];
    hints[0] = 1 << 4; // PMinSize
    hints[5] = min_w;
    hints[6] = min_h;
    conn.change_property32(
        PropMode::REPLACE,
        win_id,
        AtomEnum::WM_NORMAL_HINTS,
        AtomEnum::WM_SIZE_HINTS,
        &hints,
    )?;
    Ok(())
}

pub(crate) struct ScreenshotWorker {
    req_tx: Option<mpsc::SyncSender<tiny_skia::Pixmap>>,
    pub(crate) res_rx: mpsc::Receiver<Result<PathBuf, String>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl ScreenshotWorker {
    pub(crate) fn new() -> Self {
        let (req_tx, req_rx) = mpsc::sync_channel::<tiny_skia::Pixmap>(2);
        let (res_tx, res_rx) = mpsc::channel::<Result<PathBuf, String>>();
        let handle = thread::spawn(move || {
            while let Ok(pixmap) = req_rx.recv() {
                let res = save_screenshot_png(&pixmap);
                let _ = res_tx.send(res);
            }
        });
        Self {
            req_tx: Some(req_tx),
            res_rx,
            handle: Some(handle),
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn new_mock() -> (Self, mpsc::Receiver<tiny_skia::Pixmap>) {
        let (req_tx, req_rx) = mpsc::sync_channel::<tiny_skia::Pixmap>(2);
        let (_res_tx, res_rx) = mpsc::channel::<Result<PathBuf, String>>();
        (
            Self {
                req_tx: Some(req_tx),
                res_rx,
                handle: None,
            },
            req_rx,
        )
    }

    pub(crate) fn enqueue(&self, pixmap: tiny_skia::Pixmap) -> Result<(), &'static str> {
        let Some(tx) = &self.req_tx else {
            return Err("trabajador de capturas cerrado");
        };
        match tx.try_send(pixmap) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err("Captura en curso, esperá un instante"),
            Err(mpsc::TrySendError::Disconnected(_)) => Err("trabajador de capturas detenido"),
        }
    }
}

impl Drop for ScreenshotWorker {
    fn drop(&mut self) {
        self.req_tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        while let Ok(res) = self.res_rx.try_recv() {
            match res {
                Ok(path) => {
                    let _ = writeln!(std::io::stdout(), "Captura guardada: {}", path.display());
                }
                Err(e) => {
                    let _ = writeln!(std::io::stderr(), "Error al guardar captura PNG: {}", e);
                }
            }
        }
    }
}

fn save_screenshot_png(pixmap: &tiny_skia::Pixmap) -> Result<PathBuf, String> {
    let dir = resolve_screenshot_dir();
    let slug = local_timestamp_slug();
    save_screenshot_png_to_dir(pixmap, &dir, &slug)
}

fn save_screenshot_png_to_dir(
    pixmap: &tiny_skia::Pixmap,
    dir: &Path,
    slug: &str,
) -> Result<PathBuf, String> {
    let png_bytes = pixmap
        .encode_png()
        .map_err(|e| format!("error codificando PNG: {}", e))?;
    let (path, mut file) = create_unique_screenshot_file(dir, slug)?;
    if let Err(e) = file.write_all(&png_bytes) {
        let _ = fs::remove_file(&path);
        return Err(format!("error escribiendo archivo: {}", e));
    }
    Ok(path)
}

fn create_unique_screenshot_file(dir: &Path, slug: &str) -> Result<(PathBuf, fs::File), String> {
    let base = dir.join(format!("pulse-net_{}.png", slug));
    match OpenOptions::new().write(true).create_new(true).open(&base) {
        Ok(f) => return Ok((base, f)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.to_string()),
    }
    for n in 1..1000u32 {
        let candidate = dir.join(format!("pulse-net_{}_{}.png", slug, n));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!(
        "se agotaron los nombres disponibles para pulse-net_{}.png (_1.._999)",
        slug
    ))
}

fn resolve_screenshot_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(profile) = env::var("USERPROFILE") {
            for candidate in ["Pictures", "Imágenes", "Desktop"] {
                let p = Path::new(&profile).join(candidate);
                if p.is_dir() {
                    return p;
                }
            }
            if Path::new(&profile).is_dir() {
                return PathBuf::from(profile);
            }
        }
        PathBuf::from(".")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = env::var("XDG_PICTURES_DIR") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() && Path::new(trimmed).is_dir() {
                return PathBuf::from(trimmed);
            }
        }
        let home = env::var("HOME").ok();
        let user_dirs_path = env::var("XDG_CONFIG_HOME")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(|cfg| PathBuf::from(cfg).join("user-dirs.dirs"))
            .or_else(|| {
                home.as_deref()
                    .map(|h| Path::new(h).join(".config/user-dirs.dirs"))
            });
        if let Some(user_dirs) = user_dirs_path {
            if let Ok(content) = fs::read_to_string(user_dirs) {
                for line in content.lines() {
                    let l = line.trim();
                    if let Some(rest) = l.strip_prefix("XDG_PICTURES_DIR=") {
                        let mut unquoted = rest.trim_matches('"').to_string();
                        if let Some(ref h) = home {
                            unquoted = unquoted.replace("$HOME", h);
                        }
                        if !unquoted.is_empty() && Path::new(&unquoted).is_dir() {
                            return PathBuf::from(unquoted);
                        }
                    }
                }
            }
        }
        if let Some(home) = home {
            for candidate in ["Imágenes", "Pictures"] {
                let p = Path::new(&home).join(candidate);
                if p.is_dir() {
                    return p;
                }
            }
            if Path::new(&home).is_dir() {
                return PathBuf::from(home);
            }
        }
        PathBuf::from(".")
    }
}

fn local_timestamp_slug() -> String {
    #[cfg(windows)]
    {
        let mut st = std::mem::MaybeUninit::<windows_sys::Win32::Foundation::SYSTEMTIME>::zeroed();
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(st.as_mut_ptr());
            let st = st.assume_init();
            format!(
                "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
            )
        }
    }
    #[cfg(unix)]
    {
        let now_sec: libc::time_t = unsafe { libc::time(std::ptr::null_mut()) };
        let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
        let ptr = unsafe { libc::localtime_r(&now_sec, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let tm = unsafe { tm.assume_init() };
            return format!(
                "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            );
        }
    }
    #[cfg(not(windows))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{}", secs)
    }
}

/// Devuelve `true` si la tecla debe ignorarse como atajo (Ctrl/Alt/Super/AltGr o autorrepetición en no-scroll).
#[cfg(not(windows))]
fn should_ignore_shortcut(key_state: u16, is_repeat: bool, sym: u32) -> bool {
    if key_state & (0x0004 | 0x0008 | 0x0040 | 0x0080) != 0 {
        return true;
    }
    let allows_repeat = matches!(
        sym,
        XK_BACKSPACE
            | XK_UP
            | XK_PAGE_UP
            | XK_DOWN
            | XK_PAGE_DOWN
            | XK_KP_UP
            | XK_KP_PAGE_UP
            | XK_KP_DOWN
            | XK_KP_PAGE_DOWN
    );
    is_repeat && !allows_repeat
}

/// Indica si un evento de teclado corresponde a un atajo reconocido (evita que teclas sueltas
/// como Shift o Bloq Mayús cierren el menú contextual).
#[cfg(not(windows))]
fn is_recognized_shortcut(
    sym: u32,
    keymap: &KeyboardMap,
    detail: u8,
    key_state: u16,
    is_minimal_mode: bool,
) -> bool {
    let numlock_off = key_state & 0x0010 == 0;
    match sym {
        XK_LOWER_Q | XK_UPPER_Q | XK_ESCAPE | XK_SPACE | XK_LOWER_O | XK_UPPER_O | XK_LOWER_L
        | XK_UPPER_L | XK_LOWER_M | XK_UPPER_M | XK_LOWER_D | XK_UPPER_D | XK_LOWER_U
        | XK_UPPER_U | XK_LOWER_H | XK_UPPER_H | XK_LOWER_T | XK_UPPER_T | XK_LOWER_A
        | XK_UPPER_A | XK_LOWER_S | XK_UPPER_S | XK_F12 | XK_LOWER_I | XK_UPPER_I | XK_UP
        | XK_PAGE_UP | XK_DOWN | XK_PAGE_DOWN => true,
        XK_LOWER_P | XK_UPPER_P => !is_minimal_mode,
        XK_KP_UP | XK_KP_PAGE_UP | XK_KP_DOWN | XK_KP_PAGE_DOWN if numlock_off => true,
        _ => matches!(keymap.digit_or_dot(detail, key_state), Some('1'..='4')),
    }
}

#[cfg(not(windows))]
fn query_monitor_height<C: Connection>(
    conn: &C,
    root: Window,
    window_center: Option<(i32, i32)>,
    fallback_h: u16,
) -> u16 {
    if let Ok(cookie) = conn.randr_get_monitors(root, true) {
        if let Ok(reply) = cookie.reply() {
            if let Some((cx, cy)) = window_center {
                if let Some(m) = reply.monitors.iter().find(|m| {
                    let x0 = i32::from(m.x);
                    let y0 = i32::from(m.y);
                    let x1 = x0 + i32::from(m.width);
                    let y1 = y0 + i32::from(m.height);
                    m.height > 0 && cx >= x0 && cx < x1 && cy >= y0 && cy < y1
                }) {
                    return m.height;
                }
            }
            if let Some(primary) = reply.monitors.iter().find(|m| m.primary && m.height > 0) {
                return primary.height;
            }
            if let Some(min_h) = reply
                .monitors
                .iter()
                .filter(|m| m.height > 0)
                .map(|m| m.height)
                .min()
            {
                return min_h;
            }
        }
    }
    fallback_h
}

#[cfg(not(windows))]
fn is_delete_message(ev: &ClientMessageEvent, wm_protocols: u32, wm_delete_window: u32) -> bool {
    ev.type_ == wm_protocols && ev.format == 32 && ev.data.as_data32()[0] == wm_delete_window
}

#[cfg(not(windows))]
fn present_buffer_chunked<C: Connection>(
    conn: &C,
    win: Window,
    gc: Gcontext,
    depth: u8,
    width: u16,
    height: u16,
    bgra: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    const MAX_CHUNK_BYTES: usize = 65536;
    const MAX_PIXELS_PER_TILE_ROW: usize = MAX_CHUNK_BYTES / 4; // 16.384 px

    let eff_w = (width as usize).min(i16::MAX as usize);
    let eff_h = (height as usize).min(i16::MAX as usize);
    let stride_bytes = (width as usize) * 4;
    if eff_w == 0 || eff_h == 0 || stride_bytes == 0 {
        return Ok(());
    }

    if stride_bytes <= MAX_CHUNK_BYTES && eff_w == width as usize {
        // Camino rápido sin copias: franjas horizontales completas <= 64 KB
        let rows_per_chunk = (MAX_CHUNK_BYTES / stride_bytes).clamp(1, 64);
        let mut y: usize = 0;
        while y < eff_h {
            let chunk_h = rows_per_chunk.min(eff_h - y);
            let start = y * stride_bytes;
            let end = start + chunk_h * stride_bytes;
            conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                gc,
                eff_w as u16,
                chunk_h as u16,
                0,
                y as i16,
                0,
                depth,
                &bgra[start..end],
            )?;
            y += chunk_h;
        }
    } else {
        // Ventanas ultra-anchas (>16.384 px): subdivisión horizontal por bloques de hasta 64 KB
        let mut y: usize = 0;
        while y < eff_h {
            let row_start = y * stride_bytes;
            let mut x: usize = 0;
            while x < eff_w {
                let tile_w = MAX_PIXELS_PER_TILE_ROW.min(eff_w - x);
                let byte_start = row_start + x * 4;
                let byte_end = byte_start + tile_w * 4;
                conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    win,
                    gc,
                    tile_w as u16,
                    1,
                    x as i16,
                    y as i16,
                    0,
                    depth,
                    &bgra[byte_start..byte_end],
                )?;
                x += tile_w;
            }
            y += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn test_keymap_numlock_azerty_and_non_latin_fallback() {
        // keycode 10: Keypad 1 (g0 = [KP_End, KP_1])
        // keycode 11: AZERTY '1' (g0 = [ampersand, '1'])
        // keycode 12: Cirílico 'й' en g0, 'q' en g1
        // keycode 13: Keypad Separator alemán
        // keycode 14: 4 layouts XKB (g0=US 'q' + AltGr '@', g1=FR 'a', g2='p', g3='m')
        let keymap = KeyboardMap {
            min_keycode: 10,
            keys: vec![
                KeyGroups {
                    groups: vec![vec![0xff9c, XK_KP_0 + 1]],
                },
                KeyGroups {
                    groups: vec![vec![0x0026, XK_0 + 1]],
                },
                KeyGroups {
                    groups: vec![vec![0x06ca, 0x06ea], vec![XK_LOWER_Q, XK_UPPER_Q]],
                },
                KeyGroups {
                    groups: vec![vec![XK_KP_SEPARATOR]],
                },
                KeyGroups {
                    groups: vec![
                        vec![XK_LOWER_Q, XK_UPPER_Q, 0x0040, 0x0040], // grupo 0 con niveles AltGr
                        vec![XK_LOWER_A, XK_UPPER_A],                 // grupo 1 (FR)
                        vec![XK_LOWER_P, XK_UPPER_P],                 // grupo 2 (3.er layout)
                        vec![XK_LOWER_M, XK_UPPER_M],                 // grupo 3 (4.to layout)
                    ],
                },
            ],
        };

        let numlock_state: u16 = 0x0010;
        let group1_state: u16 = 1 << 13;
        let group2_state: u16 = 2 << 13;
        let group3_state: u16 = 3 << 13;
        assert_eq!(
            keymap.digit_or_dot(10, numlock_state),
            Some('1'),
            "KP_1 con NumLock encendido"
        );
        assert_eq!(
            keymap.digit_or_dot(10, 0),
            None,
            "KP_1 sin NumLock no debe actuar como dígito"
        );
        assert_eq!(
            keymap.digit_or_dot(11, 0),
            Some('1'),
            "Fila numérica en AZERTY"
        );
        assert_eq!(
            keymap.digit_or_dot(13, numlock_state),
            Some('.'),
            "KP_Separator con NumLock en layout alemán"
        );
        assert_eq!(
            keymap.digit_or_dot(13, 0),
            None,
            "KP_Separator sin NumLock no debe escribir '.'"
        );
        assert_eq!(
            keymap.keysym(12, 0),
            XK_LOWER_Q,
            "Fallback a letra latina en layout cirílico"
        );
        assert_eq!(
            keymap.keysym(14, 0),
            XK_LOWER_Q,
            "Grupo 0 (US) debe leer 'q'"
        );
        assert_eq!(
            keymap.keysym(14, group1_state),
            XK_LOWER_A,
            "Grupo 1 (FR) debe leer 'a'"
        );
        assert_eq!(
            keymap.keysym(14, group2_state),
            XK_LOWER_P,
            "Grupo 2 (3.er layout) no debe leer AltGr"
        );
        assert_eq!(
            keymap.keysym(14, group3_state),
            XK_LOWER_M,
            "Grupo 3 (4.to layout) debe leer 'm'"
        );
    }

    #[test]
    fn test_unique_screenshot_path_and_timestamp_slug() {
        let slug = local_timestamp_slug();
        assert_eq!(
            slug.len(),
            19,
            "Formato esperado YYYY-MM-DD_HH-MM-SS: {}",
            slug
        );
        assert_eq!(&slug[4..5], "-");
        assert_eq!(&slug[7..8], "-");
        assert_eq!(&slug[10..11], "_");
        assert_eq!(&slug[13..14], "-");
        assert_eq!(&slug[16..17], "-");

        let tmp = std::env::temp_dir().join(format!("pulse_net_shot_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let (p0, _) = create_unique_screenshot_file(&tmp, "2026-12-25_22-00-00").unwrap();
        assert_eq!(p0.file_name().unwrap(), "pulse-net_2026-12-25_22-00-00.png");

        let (p1, _) = create_unique_screenshot_file(&tmp, "2026-12-25_22-00-00").unwrap();
        assert_eq!(
            p1.file_name().unwrap(),
            "pulse-net_2026-12-25_22-00-00_1.png"
        );

        let (p2, _) = create_unique_screenshot_file(&tmp, "2026-12-25_22-00-00").unwrap();
        assert_eq!(
            p2.file_name().unwrap(),
            "pulse-net_2026-12-25_22-00-00_2.png"
        );

        // Guardar PNG real de forma exclusiva no debe sobrescribir archivos existentes
        let pix = tiny_skia::Pixmap::new(16, 16).unwrap();
        let saved = save_screenshot_png_to_dir(&pix, &tmp, "2026-12-25_22-00-00").unwrap();
        assert_eq!(
            saved.file_name().unwrap(),
            "pulse-net_2026-12-25_22-00-00_3.png"
        );
        assert!(std::fs::metadata(&saved).unwrap().len() > 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(not(windows))]
    #[test]
    fn test_keyboard_shortcut_filters_altgr_repeat_and_modifiers() {
        let keymap = KeyboardMap {
            min_keycode: 10,
            keys: vec![KeyGroups {
                groups: vec![vec![XK_0 + 1]],
            }],
        };

        // AltGr (Mod5 = 0x0080) + Q debe ignorarse para no cerrar la app al escribir '@'
        assert!(should_ignore_shortcut(0x0080, false, XK_LOWER_Q));
        // Ctrl/Alt/Super también deben ignorarse
        assert!(should_ignore_shortcut(0x0004, false, XK_LOWER_Q));
        assert!(should_ignore_shortcut(0x0008, false, XK_LOWER_S));
        assert!(should_ignore_shortcut(0x0040, false, XK_LOWER_M));
        // Tecla normal sin repetición se acepta
        assert!(!should_ignore_shortcut(0, false, XK_LOWER_Q));
        assert!(!should_ignore_shortcut(0, false, XK_F12));

        // Autorrepetición: bloqueada en S/F12/Espacio/M, permitida en Backspace y scroll
        assert!(should_ignore_shortcut(0, true, XK_LOWER_S));
        assert!(should_ignore_shortcut(0, true, XK_F12));
        assert!(should_ignore_shortcut(0, true, XK_SPACE));
        assert!(should_ignore_shortcut(0, true, XK_LOWER_M));
        assert!(!should_ignore_shortcut(0, true, XK_BACKSPACE));
        assert!(!should_ignore_shortcut(0, true, XK_UP));
        assert!(!should_ignore_shortcut(0, true, XK_DOWN));
        assert!(!should_ignore_shortcut(0, true, XK_PAGE_UP));
        assert!(!should_ignore_shortcut(0, true, XK_PAGE_DOWN));

        // Teclas modificadoras solas (Shift_L = 0xffe1, Caps_Lock = 0xffe5) no son atajos reconocidos
        assert!(!is_recognized_shortcut(0xffe1, &keymap, 99, 0, false));
        assert!(!is_recognized_shortcut(0xffe5, &keymap, 99, 0, false));
        assert!(is_recognized_shortcut(XK_LOWER_M, &keymap, 99, 0, false));
        assert!(is_recognized_shortcut(0, &keymap, 10, 0, false)); // '1'

        // P se reconoce en modo normal pero no en --minimal
        assert!(is_recognized_shortcut(XK_LOWER_P, &keymap, 99, 0, false));
        assert!(!is_recognized_shortcut(XK_LOWER_P, &keymap, 99, 0, true));

        // Keypad 8/9 (KP_UP / KP_PAGE_UP) y 2/3 (KP_DOWN / KP_PAGE_DOWN) según NumLock
        let kp_keymap = KeyboardMap {
            min_keycode: 20,
            keys: vec![
                // keycode 20: KP_Up / KP_8
                KeyGroups {
                    groups: vec![vec![XK_KP_UP, XK_KP_0 + 8]],
                },
                // keycode 21: KP_Page_Up / KP_9
                KeyGroups {
                    groups: vec![vec![XK_KP_PAGE_UP, XK_KP_0 + 9]],
                },
                // keycode 22: KP_Down / KP_2
                KeyGroups {
                    groups: vec![vec![XK_KP_DOWN, XK_KP_0 + 2]],
                },
            ],
        };
        let numlock_on = 0x0010;
        // Con NumLock apagado, KP_UP / KP_PAGE_UP / KP_DOWN hacen scroll -> son atajos reconocidos
        assert!(is_recognized_shortcut(XK_KP_UP, &kp_keymap, 20, 0, false));
        assert!(is_recognized_shortcut(
            XK_KP_PAGE_UP,
            &kp_keymap,
            21,
            0,
            false
        ));
        assert!(is_recognized_shortcut(XK_KP_DOWN, &kp_keymap, 22, 0, false));
        // Con NumLock encendido, 8 y 9 no son atajos (no cierran el menú), mientras que 2 sí ('1'..='4')
        assert!(!is_recognized_shortcut(
            XK_KP_UP, &kp_keymap, 20, numlock_on, false
        ));
        assert!(!is_recognized_shortcut(
            XK_KP_PAGE_UP,
            &kp_keymap,
            21,
            numlock_on,
            false
        ));
        assert!(is_recognized_shortcut(
            XK_KP_DOWN, &kp_keymap, 22, numlock_on, false
        ));
    }
}
