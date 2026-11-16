mod collector;
mod icon;
mod renderer;

use std::env;
use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask,
    Gcontext, ImageFormat, PropMode, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

use crate::collector::{InterfaceData, NetworkCollector, ScaleMode, ScaleType};
use crate::renderer::{
    ideal_window_height, FreezeState, GraphStyle, MrtgRenderer, ScalePopupState, ThemeMode,
    MINI_DESKLET_HEIGHT, MINI_DESKLET_WIDTH,
};

#[derive(Debug, Clone)]
enum FilterMode {
    AllActive,
    SingleName(String),
    SingleIndex(usize),
}

fn print_help() {
    println!(
        "pulse-net (Suite Pulse) — Monitor ultraliviano de interfaces de red con escala fija

USO:
    pulse-net [OPCIONES] [INTERFAZ]
    pnet [OPCIONES] [INTERFAZ]

ARGUMENTOS:
    [INTERFAZ]         Opcional: iniciar mostrando solo esta interfaz (ej. wlp3s0)

OPCIONES:
    --minimal          Iniciar en modo minimalista puro (sin LEDs, peak hold ni chiches)
    -a, --all          Mostrar todas las interfaces de red (incluyendo inactivas)
    -i, --isp <MBPS>   Iniciar con escala fija al ancho de banda ISP en Mbps (ej. --isp 300)
    -c, --classic      Iniciar con el tema claro clásico
    -g, --goodput      Iniciar con el 100% fijado al Goodput efectivo CSMA/CA (65% PHY)
    -z, --autoscale    Iniciar en modo Auto-Escala
    -o, --opuesto      Iniciar con gráfico simétrico opuesto (wmnet style)
    -l, --log          Iniciar en modo de escala logarítmica (log₁₀)
    -m, --mini         Iniciar en modo Mini-Desklet compacto flotante
    -p, --proc         Iniciar con el cajón de procesos y sockets top abierto
    -h, --help         Mostrar esta ayuda

INTERACCIÓN CON EL MOUSE:
    Doble Clic en un Gráfico  Mostrar únicamente ese gráfico (achicando la ventana) o volver a mostrar todos
    Clic Izquierdo en Eje Y   Abrir selector de escala (Vínculo PHY, 65%, ISP 50..1000 Mbps o manual)
    Clic Derecho en Eje Y     Pasar rápidamente al siguiente preset de escala
    Rueda del Mouse en Eje Y  Subir / bajar entre las escalas predefinidas
    Hover en Modo Pausa       Mover el cursor de mira (Crosshair) con tooltip de fecha y velocidades

ATAJOS DE TECLADO EN LA VENTANA:
    Espacio            Pausar / Congelar el tiempo (Time-Freeze) y explorar el historial con el mouse
    O                  Alternar estilo de gráfico: Clásico <-> Simétrico Opuesto (wmnet)
    L                  Alternar escala: Lineal <-> Logarítmica (log₁₀)
    M / D              Alternar modo Mini-Desklet flotante compacto (Always-on-top)
    P                  Mostrar / ocultar cajón de procesos y sockets top (ss -tupn)
    U                  Alternar modos de escala fija / ISP / auto-escala
    H                  Mostrar / ocultar curva de ocupación total Half-Duplex (RX + TX)
    T                  Alternar tema: Oscuro Moderno <-> Claro Clásico
    A                  Mostrar todas las interfaces activas apiladas
    I                  Incluir / ocultar interfaces desconectadas (DOWN)
    1, 2, 3, 4         Ver únicamente la interfaz #1 (wlp3s0), #2, #3 o #4
    Q / Esc            Salir (o cerrar el menú de escala si está abierto)"
    );
}

fn count_visible_interfaces(
    collector: &NetworkCollector,
    filter_mode: &FilterMode,
    show_inactive: bool,
) -> usize {
    let all = collector.ordered_interfaces(show_inactive);
    match filter_mode {
        FilterMode::AllActive => all.len().max(1),
        FilterMode::SingleName(name) => {
            if all.iter().any(|i| &i.name == name) {
                1
            } else {
                all.len().max(1)
            }
        }
        FilterMode::SingleIndex(idx) => {
            if *idx < all.len() {
                1
            } else {
                all.len().max(1)
            }
        }
    }
}

fn resize_window_to_fit<C: Connection>(
    conn: &C,
    win_id: Window,
    cur_w: u32,
    cur_h: &mut u32,
    renderer: &mut MrtgRenderer,
    num_graphs: usize,
    show_processes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let target_h = ideal_window_height(num_graphs, show_processes);
    *cur_h = target_h;
    renderer.resize(cur_w, target_h);
    conn.configure_window(
        win_id,
        &ConfigureWindowAux::new()
            .width(cur_w)
            .height(target_h),
    )?;
    conn.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let prog_name = env::args().next().unwrap_or_default();
    let mut is_minimal_mode = prog_name.ends_with("minimal")
        || prog_name.ends_with("pnet-min")
        || prog_name.ends_with("mrtg-minimal");
    let mut filter_mode = FilterMode::AllActive;
    let mut scale_mode = ScaleMode::UnscaledPhy100;
    let mut scale_type = ScaleType::Linear;
    let mut graph_style = GraphStyle::ClassicMrtg;
    let mut theme_mode = ThemeMode::DarkMrtg;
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
                filter_mode = FilterMode::AllActive;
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
                if let Some(next_val) = args.get(i + 1) {
                    if let Ok(mbps) = next_val.parse::<f64>() {
                        if mbps > 0.0 {
                            scale_mode = ScaleMode::FixedMbps(mbps);
                        }
                    }
                    i += 1;
                }
            }
            other if !other.starts_with('-') => {
                filter_mode = FilterMode::SingleName(other.to_string());
            }
            _ => {}
        }
        i += 1;
    }

    let mut collector = NetworkCollector::new();
    if start_with_proc {
        collector.show_top_processes = true;
        collector.refresh_top_processes();
    }

    let initial_graphs = count_visible_interfaces(&collector, &filter_mode, show_inactive);

    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let win_id: Window = conn.generate_id()?;
    let gc_id: Gcontext = conn.generate_id()?;

    let (init_w, init_h) = if is_mini_desklet {
        (MINI_DESKLET_WIDTH as u16, MINI_DESKLET_HEIGHT as u16)
    } else {
        (880u16, ideal_window_height(initial_graphs, collector.show_top_processes) as u16)
    };

    let win_aux = CreateWindowAux::new()
        .background_pixel(screen.black_pixel)
        .event_mask(
            EventMask::EXPOSURE
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::KEY_PRESS
                | EventMask::BUTTON_PRESS
                | EventMask::POINTER_MOTION,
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
    conn.change_property8(
        PropMode::REPLACE,
        win_id,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        title.as_bytes(),
    )?;

    // Set WM_CLASS so desktop environments match this window with the .desktop file
    conn.change_property8(
        PropMode::REPLACE,
        win_id,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"pulse-net\0pulse-net\0",
    )?;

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
    let wm_delete_window = conn
        .intern_atom(false, b"WM_DELETE_WINDOW")?
        .reply()?
        .atom;
    let net_wm_name = conn.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
    let utf8_string = conn.intern_atom(false, b"UTF8_STRING")?.reply()?.atom;
    let net_wm_state = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
    let net_wm_state_above = conn.intern_atom(false, b"_NET_WM_STATE_ABOVE")?.reply()?.atom;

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
    let mut freeze_state = FreezeState::default();

    let mut cur_w = init_w as u32;
    let mut cur_h = init_h as u32;
    let mut saved_normal_size = (880u32, ideal_window_height(initial_graphs, collector.show_top_processes));
    let mut needs_redraw = true;
    let mut last_tick = Instant::now();

    let mut last_click_time: Option<Instant> = None;
    let mut last_click_pos: (f32, f32) = (0.0, 0.0);

    loop {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::Expose(ev) => {
                    if ev.count == 0 {
                        needs_redraw = true;
                    }
                }
                Event::ConfigureNotify(ev) => {
                    let nw = ev.width as u32;
                    let nh = ev.height as u32;
                    if nw != cur_w || nh != cur_h {
                        cur_w = nw;
                        cur_h = nh;
                        renderer.resize(cur_w, cur_h);
                        needs_redraw = true;
                    }
                }
                Event::ClientMessage(ev) => {
                    if is_delete_message(&ev, wm_delete_window) {
                        return Ok(());
                    }
                }
                Event::MotionNotify(ev) => {
                    if freeze_state.is_frozen {
                        freeze_state.hover_pos = Some((ev.event_x as f32, ev.event_y as f32));
                        needs_redraw = true;
                    }
                }
                Event::ButtonPress(ev) => {
                    let mx = ev.event_x as f32;
                    let my = ev.event_y as f32;

                    match ev.detail {
                        // Clic Izquierdo (1)
                        1 => {
                            if popup.is_open {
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
                                    needs_redraw = true;
                                }
                                last_click_time = None;
                            } else {
                                let hit_yaxis = renderer
                                    .yaxis_hitboxes
                                    .iter()
                                    .any(|r| r.contains(mx, my));
                                if hit_yaxis {
                                    popup.is_open = true;
                                    popup.anchor_y = (my - 30.0).max(4.0);
                                    popup.custom_input.clear();
                                    needs_redraw = true;
                                    last_click_time = None;
                                } else {
                                    let now_click = Instant::now();
                                    let is_double_click = if let Some(prev_t) = last_click_time {
                                        now_click.duration_since(prev_t) <= Duration::from_millis(400)
                                            && (mx - last_click_pos.0).abs() <= 16.0
                                            && (my - last_click_pos.1).abs() <= 16.0
                                    } else {
                                        false
                                    };

                                    if is_double_click {
                                        last_click_time = None;
                                        let clicked_card = renderer
                                            .card_hitboxes
                                            .iter()
                                            .find(|(rect, _)| rect.contains(mx, my))
                                            .map(|(_, name)| name.clone());

                                        if let Some(iface_name) = clicked_card {
                                            match &filter_mode {
                                                FilterMode::AllActive => {
                                                    filter_mode = FilterMode::SingleName(iface_name);
                                                }
                                                FilterMode::SingleName(_)
                                                | FilterMode::SingleIndex(_) => {
                                                    filter_mode = FilterMode::AllActive;
                                                }
                                            }
                                            let vis_count = count_visible_interfaces(
                                                &collector,
                                                &filter_mode,
                                                show_inactive,
                                            );
                                            resize_window_to_fit(
                                                &conn,
                                                win_id,
                                                cur_w,
                                                &mut cur_h,
                                                &mut renderer,
                                                vis_count,
                                                collector.show_top_processes,
                                            )?;
                                            needs_redraw = true;
                                        }
                                    } else {
                                        last_click_time = Some(now_click);
                                        last_click_pos = (mx, my);
                                    }
                                }
                            }
                        }
                        // Clic Derecho (3)
                        3 => {
                            let hit_yaxis = renderer
                                .yaxis_hitboxes
                                .iter()
                                .any(|r| r.contains(mx, my));
                            if hit_yaxis || popup.is_open {
                                scale_mode = scale_mode.next();
                                needs_redraw = true;
                            }
                        }
                        // Rueda arriba (4)
                        4 => {
                            let hit_yaxis = renderer
                                .yaxis_hitboxes
                                .iter()
                                .any(|r| r.contains(mx, my));
                            if hit_yaxis || popup.is_open {
                                scale_mode = scale_mode.prev();
                                needs_redraw = true;
                            }
                        }
                        // Rueda abajo (5)
                        5 => {
                            let hit_yaxis = renderer
                                .yaxis_hitboxes
                                .iter()
                                .any(|r| r.contains(mx, my));
                            if hit_yaxis || popup.is_open {
                                scale_mode = scale_mode.next();
                                needs_redraw = true;
                            }
                        }
                        _ => {}
                    }
                }
                Event::KeyPress(ev) => {
                    if popup.is_open {
                        if let Some(digit) = keycode_to_digit_or_dot(ev.detail) {
                            if popup.custom_input.len() < 8 {
                                popup.custom_input.push(digit);
                                needs_redraw = true;
                            }
                            continue;
                        }
                        match ev.detail {
                            22 => { // Backspace
                                popup.custom_input.pop();
                                needs_redraw = true;
                                continue;
                            }
                            36 | 104 => { // Enter
                                if let Ok(val) = popup.custom_input.trim().parse::<f64>() {
                                    if val > 0.0 {
                                        scale_mode = ScaleMode::FixedMbps(val);
                                    }
                                }
                                popup.is_open = false;
                                popup.custom_input.clear();
                                needs_redraw = true;
                                continue;
                            }
                            9 => { // Escape
                                popup.is_open = false;
                                popup.custom_input.clear();
                                needs_redraw = true;
                                continue;
                            }
                            _ => {}
                        }
                    }

                    match ev.detail {
                        // Q (24) o Escape (9)
                        24 | 9 => return Ok(()),
                        // Espacio (65): Pausar / Descongelar visualización
                        65 => {
                            freeze_state.is_frozen = !freeze_state.is_frozen;
                            if !freeze_state.is_frozen {
                                freeze_state.hover_pos = None;
                            }
                            needs_redraw = true;
                        }
                        // O (32): Alternar Clásico MRTG <-> Opuesto wmnet
                        32 => {
                            graph_style = graph_style.toggle();
                            needs_redraw = true;
                        }
                        // L (46): Alternar Lineal <-> Logarítmica
                        46 => {
                            scale_type = scale_type.toggle();
                            needs_redraw = true;
                        }
                        // M (58) o D (40): Alternar Mini-Desklet
                        58 | 40 => {
                            is_mini_desklet = !is_mini_desklet;
                            if is_mini_desklet {
                                saved_normal_size = (cur_w, cur_h);
                                cur_w = MINI_DESKLET_WIDTH;
                                cur_h = MINI_DESKLET_HEIGHT;
                                renderer.resize(cur_w, cur_h);
                                conn.configure_window(
                                    win_id,
                                    &ConfigureWindowAux::new().width(cur_w).height(cur_h),
                                )?;
                                conn.change_property32(
                                    PropMode::REPLACE,
                                    win_id,
                                    net_wm_state,
                                    AtomEnum::ATOM,
                                    &[net_wm_state_above],
                                )?;
                            } else {
                                cur_w = saved_normal_size.0;
                                cur_h = saved_normal_size.1;
                                renderer.resize(cur_w, cur_h);
                                conn.configure_window(
                                    win_id,
                                    &ConfigureWindowAux::new().width(cur_w).height(cur_h),
                                )?;
                                conn.delete_property(win_id, net_wm_state)?;
                            }
                            conn.flush()?;
                            needs_redraw = true;
                        }
                        // P (33): Cajón de procesos top
                        33 => {
                            collector.show_top_processes = !collector.show_top_processes;
                            if collector.show_top_processes {
                                collector.refresh_top_processes();
                            }
                            if !is_mini_desklet {
                                let vis_count = count_visible_interfaces(&collector, &filter_mode, show_inactive);
                                resize_window_to_fit(
                                    &conn,
                                    win_id,
                                    cur_w,
                                    &mut cur_h,
                                    &mut renderer,
                                    vis_count,
                                    collector.show_top_processes,
                                )?;
                            }
                            needs_redraw = true;
                        }
                        // U (30): cambiar modo de escala
                        30 => {
                            scale_mode = scale_mode.next();
                            needs_redraw = true;
                        }
                        // H (43): alternar curva Half-Duplex
                        43 => {
                            show_half_duplex_total = !show_half_duplex_total;
                            needs_redraw = true;
                        }
                        // T (28): alternar tema
                        28 => {
                            theme_mode = theme_mode.toggle();
                            needs_redraw = true;
                        }
                        // A (38): todas las interfaces
                        38 => {
                            filter_mode = FilterMode::AllActive;
                            let vis_count = count_visible_interfaces(
                                &collector,
                                &filter_mode,
                                show_inactive,
                            );
                            resize_window_to_fit(
                                &conn,
                                win_id,
                                cur_w,
                                &mut cur_h,
                                &mut renderer,
                                vis_count,
                                collector.show_top_processes,
                            )?;
                            needs_redraw = true;
                        }
                        // I (31): alternar inactivas
                        31 => {
                            show_inactive = !show_inactive;
                            let vis_count = count_visible_interfaces(
                                &collector,
                                &filter_mode,
                                show_inactive,
                            );
                            resize_window_to_fit(
                                &conn,
                                win_id,
                                cur_w,
                                &mut cur_h,
                                &mut renderer,
                                vis_count,
                                collector.show_top_processes,
                            )?;
                            needs_redraw = true;
                        }
                        // 1..4 (10..13)
                        code @ 10..=13 => {
                            let idx = (code - 10) as usize;
                            filter_mode = FilterMode::SingleIndex(idx);
                            let vis_count = count_visible_interfaces(
                                &collector,
                                &filter_mode,
                                show_inactive,
                            );
                            resize_window_to_fit(
                                &conn,
                                win_id,
                                cur_w,
                                &mut cur_h,
                                &mut renderer,
                                vis_count,
                                collector.show_top_processes,
                            )?;
                            needs_redraw = true;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        let now = Instant::now();
        if now.duration_since(last_tick) >= Duration::from_secs(1) {
            collector.sample();
            last_tick = now;
            needs_redraw = true;
        }

        if needs_redraw {
            let all_ordered = collector.ordered_interfaces(show_inactive);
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
                    let filtered: Vec<&InterfaceData> = all_ordered
                        .iter()
                        .copied()
                        .filter(|i| &i.name == name)
                        .collect();
                    if filtered.is_empty() {
                        (all_ordered, format!("{} (no encontrada, mostrando todas)", name))
                    } else {
                        (filtered, format!("Solo {}", name))
                    }
                }
                FilterMode::SingleIndex(idx) => {
                    if let Some(&iface) = all_ordered.get(*idx) {
                        let name = iface.name.clone();
                        (vec![iface], format!("Solo #{} ({})", idx + 1, name))
                    } else {
                        (all_ordered, "Interfaces activas".to_string())
                    }
                }
            };

            renderer.render(
                &selected,
                scale_mode,
                scale_type,
                theme_mode,
                graph_style,
                show_half_duplex_total,
                &filter_label,
                &popup,
                freeze_state,
                &collector.top_processes,
                collector.show_top_processes,
                is_mini_desklet,
                is_minimal_mode,
            );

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

        thread::sleep(Duration::from_millis(30));
    }
}

fn keycode_to_digit_or_dot(code: u8) -> Option<char> {
    match code {
        10 => Some('1'),
        11 => Some('2'),
        12 => Some('3'),
        13 => Some('4'),
        14 => Some('5'),
        15 => Some('6'),
        16 => Some('7'),
        17 => Some('8'),
        18 => Some('9'),
        19 => Some('0'),
        90 => Some('0'),
        87 => Some('1'),
        88 => Some('2'),
        89 => Some('3'),
        83 => Some('4'),
        84 => Some('5'),
        85 => Some('6'),
        79 => Some('7'),
        80 => Some('8'),
        81 => Some('9'),
        60 | 59 | 91 => Some('.'),
        _ => None,
    }
}

fn is_delete_message(ev: &ClientMessageEvent, wm_delete_window: u32) -> bool {
    ev.format == 32 && ev.data.as_data32()[0] == wm_delete_window
}

fn present_buffer_chunked<C: Connection>(
    conn: &C,
    win: Window,
    gc: Gcontext,
    depth: u8,
    width: u16,
    height: u16,
    bgra: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let row_bytes = (width as usize) * 4;
    let rows_per_chunk = (65536 / row_bytes.max(1)).clamp(1, 64) as u16;

    let mut y: u16 = 0;
    while y < height {
        let chunk_h = rows_per_chunk.min(height - y);
        let start = (y as usize) * row_bytes;
        let end = start + (chunk_h as usize) * row_bytes;
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            win,
            gc,
            width,
            chunk_h,
            0,
            y as i16,
            0,
            depth,
            &bgra[start..end],
        )?;
        y += chunk_h;
    }
    Ok(())
}
