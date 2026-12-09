mod collector;
mod icon;
mod renderer;

use std::collections::BTreeMap;
use std::env;
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask,
    Gcontext, ImageFormat, PropMode, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

use crate::collector::{
    ordered_interfaces_from, InterfaceData, NetworkCollector, ScaleMode, ScaleType,
};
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
    [INTERFAZ]         Opcional: iniciar mostrando solo esta interfaz (ej. eth0, wlan0)

OPCIONES:
    --minimal          Iniciar en modo minimalista puro (sin LEDs, peak hold ni chiches)
    -a, --all          Mostrar todas las interfaces de red (incluyendo inactivas)
    -i, --isp <MBPS>   Iniciar con escala fija al ancho de banda ISP en Mbps (ej. --isp 300)
    -c, --classic, --light     Iniciar con el tema claro clásico
    -g, --goodput              Iniciar con el 100% fijado al Goodput efectivo CSMA/CA (65% PHY)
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
    Rueda del Mouse en Eje Y  Subir / bajar entre las escalas predefinidas
    Hover en Modo Pausa       Mover el cursor de mira (Crosshair) con tooltip de tiempo relativo y velocidades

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
    1, 2, 3, 4         Ver únicamente la interfaz #1, #2, #3 o #4
    Q / Esc            Salir (o cerrar el menú de escala si está abierto)"
    );
}

fn count_visible_interfaces(
    interfaces: &BTreeMap<String, InterfaceData>,
    filter_mode: &FilterMode,
    show_inactive: bool,
) -> usize {
    let all = ordered_interfaces_from(interfaces, show_inactive);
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
                    eprintln!("Error: {} requiere un valor numérico positivo en Mbps (ej. --isp 300).", args[i]);
                    process::exit(1);
                };
                match next_val.parse::<f64>() {
                    Ok(mbps) if mbps.is_finite() && mbps > 0.0 => {
                        scale_mode = ScaleMode::FixedMbps(mbps);
                        i += 1;
                    }
                    _ => {
                        eprintln!(
                            "Error: valor inválido '{}' para {} (se esperaba un número positivo en Mbps).",
                            next_val, args[i]
                        );
                        process::exit(1);
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("Error: opción desconocida '{}' (usá --help para ver las opciones).", other);
                process::exit(1);
            }
            other => {
                filter_mode = FilterMode::SingleName(other.to_string());
            }
        }
        i += 1;
    }

    let mut collector = NetworkCollector::new();
    if start_with_proc && !is_minimal_mode {
        collector.show_top_processes = true;
        collector.refresh_top_processes();
    }

    let initial_graphs = count_visible_interfaces(&collector.interfaces, &filter_mode, show_inactive);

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
    let mut frozen_snapshot: Option<BTreeMap<String, InterfaceData>> = None;
    let mut keymap = KeyboardMap::from_conn(&conn)?;

    let mut cur_w = init_w as u32;
    let mut cur_h = init_h as u32;
    let mut saved_normal_size = (880u32, ideal_window_height(initial_graphs, collector.show_top_processes));
    let mut last_vis_count = initial_graphs;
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
                Event::MappingNotify(_) => {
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
                }
                Event::ClientMessage(ev) => {
                    if is_delete_message(&ev, wm_protocols, wm_delete_window) {
                        return Ok(());
                    }
                }
                Event::MotionNotify(ev) => {
                    if freeze_state.is_frozen {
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
                                            let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                                            let vis_count = count_visible_interfaces(
                                                source_map,
                                                &filter_mode,
                                                show_inactive,
                                            );
                                            if is_mini_desklet {
                                                saved_normal_size.1 = ideal_window_height(
                                                    vis_count,
                                                    collector.show_top_processes,
                                                );
                                            } else {
                                                resize_window_to_fit(
                                                    &conn,
                                                    win_id,
                                                    cur_w,
                                                    &mut cur_h,
                                                    &mut renderer,
                                                    vis_count,
                                                    collector.show_top_processes,
                                                )?;
                                                saved_normal_size = (cur_w, cur_h);
                                            }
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
                    let sym = keymap.keysym(ev.detail);

                    if popup.is_open {
                        if let Some(digit) = keymap.digit_or_dot(ev.detail) {
                            let duplicate_dot = digit == '.' && popup.custom_input.contains('.');
                            if !duplicate_dot && popup.custom_input.len() < 8 {
                                popup.custom_input.push(digit);
                                needs_redraw = true;
                            }
                            continue;
                        }
                        match sym {
                            XK_BACKSPACE => {
                                popup.custom_input.pop();
                                needs_redraw = true;
                                continue;
                            }
                            XK_RETURN | XK_KP_ENTER => {
                                let trimmed = popup.custom_input.trim();
                                if trimmed.is_empty() {
                                    popup.is_open = false;
                                } else if let Ok(val) = trimmed.parse::<f64>() {
                                    if val.is_finite() && val > 0.0 {
                                        scale_mode = ScaleMode::FixedMbps(val);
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

                    match sym {
                        XK_LOWER_Q | XK_UPPER_Q | XK_ESCAPE => return Ok(()),
                        // Espacio: Pausar / Descongelar visualización con snapshot real
                        XK_SPACE => {
                            freeze_state.is_frozen = !freeze_state.is_frozen;
                            if freeze_state.is_frozen {
                                frozen_snapshot = Some(collector.interfaces.clone());
                            } else {
                                frozen_snapshot = None;
                                freeze_state.hover_pos = None;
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
                            if is_mini_desklet {
                                popup.is_open = false;
                                popup.custom_input.clear();
                                saved_normal_size = (cur_w, cur_h);
                                cur_w = MINI_DESKLET_WIDTH;
                                cur_h = MINI_DESKLET_HEIGHT;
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
                                cur_w = saved_normal_size.0;
                                cur_h = saved_normal_size.1;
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
                            if collector.show_top_processes {
                                collector.refresh_top_processes();
                            }
                            let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                            let vis_count = count_visible_interfaces(
                                source_map,
                                &filter_mode,
                                show_inactive,
                            );
                            if is_mini_desklet {
                                saved_normal_size.1 = ideal_window_height(
                                    vis_count,
                                    collector.show_top_processes,
                                );
                            } else {
                                resize_window_to_fit(
                                    &conn,
                                    win_id,
                                    cur_w,
                                    &mut cur_h,
                                    &mut renderer,
                                    vis_count,
                                    collector.show_top_processes,
                                )?;
                                saved_normal_size = (cur_w, cur_h);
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
                        // A: todas las interfaces
                        XK_LOWER_A | XK_UPPER_A => {
                            filter_mode = FilterMode::AllActive;
                            let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                            let vis_count = count_visible_interfaces(
                                source_map,
                                &filter_mode,
                                show_inactive,
                            );
                            if is_mini_desklet {
                                saved_normal_size.1 = ideal_window_height(
                                    vis_count,
                                    collector.show_top_processes,
                                );
                            } else {
                                resize_window_to_fit(
                                    &conn,
                                    win_id,
                                    cur_w,
                                    &mut cur_h,
                                    &mut renderer,
                                    vis_count,
                                    collector.show_top_processes,
                                )?;
                                saved_normal_size = (cur_w, cur_h);
                            }
                            needs_redraw = true;
                        }
                        // I: alternar inactivas
                        XK_LOWER_I | XK_UPPER_I => {
                            show_inactive = !show_inactive;
                            let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                            let vis_count = count_visible_interfaces(
                                source_map,
                                &filter_mode,
                                show_inactive,
                            );
                            if is_mini_desklet {
                                saved_normal_size.1 = ideal_window_height(
                                    vis_count,
                                    collector.show_top_processes,
                                );
                            } else {
                                resize_window_to_fit(
                                    &conn,
                                    win_id,
                                    cur_w,
                                    &mut cur_h,
                                    &mut renderer,
                                    vis_count,
                                    collector.show_top_processes,
                                )?;
                                saved_normal_size = (cur_w, cur_h);
                            }
                            needs_redraw = true;
                        }
                        // 1..4 (fila superior en cualquier layout o keypad con/sin NumLock)
                        _ => {
                            if let Some(ch @ '1'..='4') = keymap.digit_or_dot(ev.detail) {
                                let idx = (ch as u8 - b'1') as usize;
                                filter_mode = FilterMode::SingleIndex(idx);
                                let source_map = frozen_snapshot.as_ref().unwrap_or(&collector.interfaces);
                                let vis_count = count_visible_interfaces(
                                    source_map,
                                    &filter_mode,
                                    show_inactive,
                                );
                                if is_mini_desklet {
                                    saved_normal_size.1 = ideal_window_height(
                                        vis_count,
                                        collector.show_top_processes,
                                    );
                                } else {
                                    resize_window_to_fit(
                                        &conn,
                                        win_id,
                                        cur_w,
                                        &mut cur_h,
                                        &mut renderer,
                                        vis_count,
                                        collector.show_top_processes,
                                    )?;
                                    saved_normal_size = (cur_w, cur_h);
                                }
                                needs_redraw = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let now = Instant::now();
        if now.duration_since(last_tick) >= Duration::from_secs(1) {
            collector.sample();
            last_tick = now;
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

            let vis_count = selected.len().max(1);
            if vis_count != last_vis_count {
                last_vis_count = vis_count;
                if is_mini_desklet {
                    saved_normal_size.1 =
                        ideal_window_height(vis_count, collector.show_top_processes);
                } else {
                    resize_window_to_fit(
                        &conn,
                        win_id,
                        cur_w,
                        &mut cur_h,
                        &mut renderer,
                        vis_count,
                        collector.show_top_processes,
                    )?;
                    saved_normal_size = (cur_w, cur_h);
                }
            }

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

// X11 KeySym constants (layout-independent)
const XK_SPACE: u32 = 0x0020;
const XK_COMMA: u32 = 0x002c;
const XK_PERIOD: u32 = 0x002e;
const XK_0: u32 = 0x0030;
const XK_9: u32 = 0x0039;
const XK_UPPER_A: u32 = 0x0041;
const XK_UPPER_D: u32 = 0x0044;
const XK_UPPER_H: u32 = 0x0048;
const XK_UPPER_I: u32 = 0x0049;
const XK_UPPER_L: u32 = 0x004c;
const XK_UPPER_M: u32 = 0x004d;
const XK_UPPER_O: u32 = 0x004f;
const XK_UPPER_P: u32 = 0x0050;
const XK_UPPER_Q: u32 = 0x0051;
const XK_UPPER_T: u32 = 0x0054;
const XK_UPPER_U: u32 = 0x0055;
const XK_LOWER_A: u32 = 0x0061;
const XK_LOWER_D: u32 = 0x0064;
const XK_LOWER_H: u32 = 0x0068;
const XK_LOWER_I: u32 = 0x0069;
const XK_LOWER_L: u32 = 0x006c;
const XK_LOWER_M: u32 = 0x006d;
const XK_LOWER_O: u32 = 0x006f;
const XK_LOWER_P: u32 = 0x0070;
const XK_LOWER_Q: u32 = 0x0071;
const XK_LOWER_T: u32 = 0x0074;
const XK_LOWER_U: u32 = 0x0075;
const XK_BACKSPACE: u32 = 0xff08;
const XK_RETURN: u32 = 0xff0d;
const XK_ESCAPE: u32 = 0xff1b;
const XK_KP_ENTER: u32 = 0xff8d;
const XK_KP_DECIMAL: u32 = 0xffae;
const XK_KP_0: u32 = 0xffb0;
const XK_KP_9: u32 = 0xffb9;

struct KeyboardMap {
    min_keycode: u8,
    keysyms_per_keycode: usize,
    keysyms: Vec<u32>,
}

impl KeyboardMap {
    fn from_conn<C: Connection>(conn: &C) -> Result<Self, Box<dyn std::error::Error>> {
        let min_kc = conn.setup().min_keycode;
        let max_kc = conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let reply = conn.get_keyboard_mapping(min_kc, count)?.reply()?;
        Ok(Self {
            min_keycode: min_kc,
            keysyms_per_keycode: reply.keysyms_per_keycode as usize,
            keysyms: reply.keysyms,
        })
    }

    fn keysym(&self, keycode: u8) -> u32 {
        if keycode < self.min_keycode || self.keysyms_per_keycode == 0 {
            return 0;
        }
        let idx = (keycode - self.min_keycode) as usize * self.keysyms_per_keycode;
        self.keysyms.get(idx).copied().unwrap_or(0)
    }

    /// Busca dígitos (0-9, KP_0-KP_9) o separador decimal en las dos primeras
    /// posiciones del keycode para soportar NumLock (KP_End/KP_1) y layouts como AZERTY.
    fn digit_or_dot(&self, keycode: u8) -> Option<char> {
        if keycode < self.min_keycode || self.keysyms_per_keycode == 0 {
            return None;
        }
        let base = (keycode - self.min_keycode) as usize * self.keysyms_per_keycode;
        let cols = self.keysyms_per_keycode.min(2);
        for col in 0..cols {
            if let Some(&sym) = self.keysyms.get(base + col) {
                if let Some(ch) = keysym_to_digit_or_dot(sym) {
                    return Some(ch);
                }
            }
        }
        None
    }
}

fn keysym_to_digit_or_dot(sym: u32) -> Option<char> {
    match sym {
        XK_0..=XK_9 => char::from_u32(sym),
        XK_KP_0..=XK_KP_9 => char::from_u32(XK_0 + (sym - XK_KP_0)),
        XK_PERIOD | XK_COMMA | XK_KP_DECIMAL => Some('.'),
        _ => None,
    }
}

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

fn is_delete_message(ev: &ClientMessageEvent, wm_protocols: u32, wm_delete_window: u32) -> bool {
    ev.type_ == wm_protocols && ev.format == 32 && ev.data.as_data32()[0] == wm_delete_window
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
