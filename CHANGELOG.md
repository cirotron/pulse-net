# Changelog — `pulse-net` (`pnet`)

Registro cronológico completo de todas las funcionalidades, migraciones, auditorías y correcciones de **Pulse-Net** (Suite Pulse) desde el inicio del proyecto.

---

## [Sin publicar]

### Agregado
- **Capturas de ventana en `.png` (`S` / `F12`) y menú contextual con clic derecho:**
  - Habilitado el codificador PNG nativo de `tiny-skia` (`png-format`) para guardar capturas directamente desde el framebuffer sin subprocesos externos ni dependencias del sistema.
  - Atajos **`S`** y **`F12`** (activos en modo normal, Mini-Desklet y pausa) y **clic derecho** en cualquier punto de la ventana fuera del eje Y para abrir un menú contextual con **Guardar captura (.png) [S]** y accesos rápidos (`Pausar/Reanudar`, `Estilo`, `Escala`, `Tema`, `Mini-Desklet` y `Cajón de procesos`).
  - Las capturas se guardan limpias (antes de dibujar overlays de menú o toast) en `$XDG_PICTURES_DIR` (`~/.config/user-dirs.dirs` → `~/Imágenes` → `~/Pictures` → `$HOME` → `.`) como `pulse-net_YYYY-MM-DD_HH-MM-SS.png` (con sufijo `_1`, `_2`, ... ante colisiones), muestran un aviso temporal en la ventana durante `2,5 s` e imprimen la ruta en `stdout`.
  - Agregados tests unitarios para `draw_context_menu` / `draw_toast` (normal y Mini-Desklet) y para `local_timestamp_slug` / `create_unique_screenshot_file` / `save_screenshot_png_to_dir`.

### Corregido
- **Correlación histórica por muestra (`speed_source`):** `TrafficSample` guarda la interfaz física de origen (`speed_source: Option<String>`), permitiendo corregir muestras históricas de túneles/VLANs incluso si `iw` falla, cambia la ruta o la interfaz adquiere `has_own_speed` mientras `iw` está en vuelo.
- **Bridges y bonds con múltiples `lower_*`:** `resolve_parent_ifaces()` y `resolve_ancestors_from_parents()` exploran todas las ramas de `/sys/class/net/<iface>/lower_*` (incluyendo ramas anidadas a distinta profundidad, tanto para velocidad como en `find_physical_duplex()`), eligen el miembro activo más rápido con velocidad conocida y resuelven el dúplex físico exclusivamente desde esa rama ganadora; además, los bridges y VLANs que contienen puertos TUN/TAP o `veth` en cualquier nivel inferior (ej. `virbr0` con `vnet0`, `br0.10 -> br0 -> vnet0`, `lxdbr0`/`podman0` con `veth`) ignoran su `/sys/class/net/<iface>/speed` sintético de `10000 Mbps` (`has_synthetic_speed_in_hierarchy`, con tests sobre un árbol temporal de `sysfs`) para calcular la capacidad real únicamente desde sus puertos físicos.
- **Portabilidad FFI (`libc`), ventana temporal ante fallos, clic derecho y `XDG_CONFIG_HOME`:** Reemplazadas las declaraciones FFI manuales de `clock_gettime`/`time`/`localtime_r` por `libc` (seguro en Linux 32 bits con `time64`); incorporado `window_now` en `InterfaceData` y decaimiento de Peak Hold ante fallos de `/proc/net/dev` para que la ventana de `300 s` y los picos no queden congelados; el clic derecho fuera del eje Y y del selector cierra `popup` y abre el menú contextual en lugar de ciclar la escala; `resolve_screenshot_dir()` respeta `$XDG_CONFIG_HOME/user-dirs.dirs`; corregido y aislado totalmente `test_iw_late_response_does_not_overwrite_newer_sample` (`wlan_test0`, `last_sample_valid = true` + saturación positiva) y precisadas las notas en `README.md`, `NETWORK_MODEL.md` y `ARCHITECTURE.md`.
- **Capturas PNG exclusivas, limpias y asíncronas:** El guardado PNG usa `OpenOptions::create_new(true)` (sin sobrescrituras ni carrera entre instancias, devolviendo error si se agotan `_1.._999`), cierra también el selector de escala (`popup`) al disparar `S`/`F12` para garantizar capturas limpias, delega la compresión/escritura a un único hilo escritor con cola acotada (`sync_channel(2)`) que encola cualquier captura pendiente antes de salir, espera su finalización (`Drop`) y escribe las notificaciones en `stdout`/`stderr` con `let _ = writeln!(...)` para no abortar si la terminal o el pipe se cerraron (`disown`).
- **Licencia oficial, CI, entrada X11 y detalles visuales:** Reemplazado `LICENSE-APACHE` por el texto verbatim oficial de la Apache License 2.0, renovada la retención de 3 s en `update_peak_hold` al acoplarse a `cur_bps` durante el decaimiento y evitado el doble decaimiento al recuperarse `/proc/net/dev`, agregados fallbacks de glifos (`✓` -> `+`, `↕` -> `|`) en `resolve_glyph_id` para `Liberation Mono`, acotada la etiqueta `▲ Peak` dentro de `plot_top..plot_bottom` con fondo semitransparente para mantener contraste sobre las curvas, mostrado `SSID: -` cuando el SSID está vacío (tanto en el título completo como en el compacto) y preservado siempre el aviso `[⚠ SAT]` al truncar el título compacto a `420 px`, corregida la promoción de unidades en bordes de redondeo (`format_bps`/`short_bps`), eliminados los `println!`/`eprintln!` restantes (`--help`, errores de CLI y aviso de fuente) y migrada la CLI a `env::args_os()` para no abortar ante bytes no UTF-8, mensaje explicativo claro si falla la conexión X11, filtrado de `AltGr` (`Mod5`) y autorrepetición del teclado (`XKB DetectableAutoRepeat`, con tests unitarios), cierre del menú contextual solo al usar atajos reconocidos (ignorando `Shift`/`Bloq Mayús` solas), consulta dinámica del alto del monitor donde se ubica la ventana vía XRandR (`randr_get_monitors`) para monitores apilados o secundarios, impedido que túneles con ruta por defecto física sin bitrate caigan a otra placa más rápida (`resolve_primary_phy_for_tunnels`), bloqueado el paso de clic derecho y rueda a través del menú contextual abierto, evitado redibujar en `MotionNotify` en pausa cuando no hay crosshair (`--minimal` / Mini-Desklet), limpiado `freeze_state.hover_pos` al alternar Mini-Desklet, aplicado `cargo fmt` y ampliado `.github/workflows/ci.yml` con `cargo fmt --check`, `desktop-file-validate` y job de MSRV (Rust `1.88.0`), y actualizados `README.md`, `docs/NETWORK_MODEL.md`, `docs/MULTI_OS_NETWORK_MONITORS.md`, `docs/ARCHITECTURE.md` y `TODO.md`.
- **Pausa con consulta `ss` en curso:** Si se pausa mientras el cajón está en estado `Loading`, al llegar la respuesta se marca `procs_post_pause = true` (`[actuales, post-pausa]`).
- **Historial Half-Duplex al cambiar de vínculo:** La curva y leyenda `RX+TX` siguen mostrándose mientras existan muestras históricas de medio compartido dentro de la ventana de `300 s`, incluso tras cambiar a Ethernet Full-Duplex (mostrando `Actual: N/D`).
- **Estado inicial y validación CLI:** Las interfaces recién detectadas inician con `last_sample_valid = false` hasta completar su primer intervalo de medición; la CLI rechaza múltiples interfaces posicionales con mensaje de error en lugar de descartar la primera en silencio.
- **CI y documentación:** Aislado `test_iw_late_response_does_not_overwrite_newer_sample` respecto de las interfaces reales del host, eliminada la clave redundante `homepage` en `Cargo.toml`, y precisadas las notas técnicas en `ARCHITECTURE.md`, `NETWORK_MODEL.md` y `README.md`.

---

## [0.1.0] — 2026-12-25

### Agregado
- **Publicación inicial open-source:** Licencias duales `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`), flujo de integración continua en GitHub Actions (`.github/workflows/ci.yml`) y captura de pantalla de demostración (`assets/screenshot.png`).

### Corregido (Auditorías de concurrencia, tiempo real, UI y robustez)
- **Telemetría asíncrona aislada con timeouts absolutos y sin redibujados redundantes:** Las consultas `iw` se despachan en paralelo por cada interfaz Wi-Fi (correlacionadas con `requested_at` e `instance_id` por adaptador para descartar respuestas viejas tras reconexión, entrega inmediata y timeout de `2 s` c/u), mientras `ip`/`ss` corren en su hilo dedicado (timeout `2 s` por comando, con `proc_generation` para descartar respuestas obsoletas y sin relanzar consultas pendientes si el cajón ya se cerró), recepción centralizada en el bucle principal (sin carrera con `sample()`), y redibujado periódico a 1 Hz en vivo más redibujados asíncronos solo ante cambios visibles (top-4 filtrado del cajón, sin redibujar procesos en Mini-Desklet).
- **Correlación temporal de `iw` y virtuales:** Las consultas `iw` llevan `requested_at: BootInstant` e `instance_id` junto con `last_wifi_probe_ts`: las consultas más recientes actualizan el PHY vigente incluso si `iw` demora >1 s, mientras que la propagación histórica solo corrige virtuales cuya `inherited_speed_source` coincida con la placa Wi-Fi que respondió (actualizando `negotiated_bps`, `speed_known`, `uses_wifi_rules` y `uses_shared_medium` antes de recalcular `update_saturation()`, evitando alertas atrasadas y corrupción con múltiples placas Wi-Fi); `update_saturation()` y el badge de saturación evalúan la última muestra contra su propio `last.negotiated_bps` y sus reglas `last.uses_wifi_rules`/`last.uses_shared_medium` (requiriendo `last.speed_known` y `last_sample_valid`); las VLANs anidadas heredan el dúplex del ancestro físico independientemente de padres virtuales intermedios (ej. `wlp3s0` → `wlp3s0.10` → `wlp3s0.10.20`), las virtuales sin padre priorizan la ruta por defecto (`0.0.0.0/0` en `/proc/net/route` y `::/0` en `/proc/net/ipv6_route`, siguiendo cadenas de padres en bridge/bond/VLAN y descartando túneles TUN/WG), y tanto la curva como las estadísticas Half-Duplex filtran estrictamente por `sample.uses_shared_medium`.
- **Ventana temporal unificada de 300 s, reloj `CLOCK_BOOTTIME` y segmentación de huecos:** Gráfico normal, Mini-Desklet, Auto-Escala y estadísticas (`Máx`/`Prom`) usan la misma ventana real de `300 s` con precisión `f64` y recorte de intervalos en el borde izquierdo ($\frac{\sum v_i \Delta t_i}{\sum \Delta t_i}$, excluyendo uniformemente muestras con duración efectiva `<= 0`), timestamps basados en `CLOCK_BOOTTIME` (`BootInstant`), y separación automática de polilíneas cuando existen huecos de muestreo `> 3 s` (ej. tras suspensión).
- **Inspección histórica (*Time-Freeze*) precisa:**
  - `TrafficSample` guarda `timestamp`, `dt_secs`, `negotiated_bps`, `speed_known`, `uses_wifi_rules` y `uses_shared_medium` (evitando falsas alertas sobre muestras con velocidad desconocida y manteniendo fieles tanto el techo histórico Goodput 65% como `AutoScale`).
  - Los slots iniciales sin muestrear y los huecos internos (`> 2 s` de la muestra más cercana) muestran `"Sin datos en este instante"` en lugar de ceros o valores alejados.
  - Cuando el techo histórico (`sample_ceiling_bps`) difiere del techo actual del gráfico, el tooltip muestra explícitamente `Ref. en ese inst.`.
  - Pausar con `Espacio` también congela el cajón de procesos (si la pausa empieza en modo normal); cerrar y reabrir con `P` o volver de Mini-Desklet con `M`/`D` conserva el snapshot congelado si la pausa empezó con el cajón abierto, y si se abre post-pausa consulta sockets actuales (refrescando en reaperturas posteriores) con la etiqueta `[actuales, post-pausa]`.
- **Peak hold y saturación exactos:** La retención de pico de 3 s decae únicamente por el tiempo transcurrido *después* del vencimiento, y la alerta de saturación (`>=65%` Wi-Fi / `>=90%` Ethernet) se recalcula siempre tras refrescar `sysfs`/`iw` y **se suprime cuando la velocidad del enlace es desconocida** (fallback `100 Mbps`).
- **Resiliencia de muestreo, Wi-Fi AP/hotspot/`dormant`, VLANs, SSID UTF-8 y túneles TUN/TAP:** `last_sample_time` solo avanza si `/proc/net/dev` se leyó correctamente y `last_tick` resincroniza ante atrasos $\ge 1{,}5\text{ s}$ para evitar micro-muestras de ~50 ms; interfaces cableadas sin enlace (`duplex=unknown`) se marcan como `DuplexMode::Unknown` en lugar de `Full-Duplex`; detección Wi-Fi extendida con `/sys/class/net/<iface>/phy80211` (excluyendo VLANs como `wlp3s0.10` del heurístico `wl*`); ante `"Not connected"` de `iw`, se respeta `operstate` de `sysfs` para mantener visibles las interfaces Wi-Fi en modo AP/hotspot (`operstate=up`) sin parpadeo UP/DOWN, y el estado `dormant` se trata de forma consistente (`false`) entre `sysfs` e `iw`; los SSIDs escapados por `iw` (`\xHH`) se decodifican a UTF-8 (ñ, tildes, emojis); los dispositivos TUN/TAP (detectados vía `/sys/class/net/<iface>/tun_flags`) ignoran el `speed` sintético de 10 Gbps del kernel y heredan tanto la velocidad (exigiendo `speed_known` real, sin heredar el fallback inicial de 100 Mbps) como las reglas Wi-Fi (`65%` Goodput y saturación `>=65%` sobre `RX+TX`) del vínculo físico subyacente; si `iw` o `sysfs/speed` fallan, se limpia la telemetría anterior; `Not connected` se verifica solo en la primera línea.
- **Ventana X11, scroll vertical, layout y controles:**
  - Validación de límites antes de `clamp()`, altura acotada al alto de pantalla (`<= u16::MAX`), `WM_NORMAL_HINTS` dinámico (`420×251`/`420×349` en modo normal, `270×125` en Mini-Desklet), cálculo exacto de tarjetas visibles con cajón abierto (`(avail_cards_h + CARD_PAD) / (CARD_HEIGHT + CARD_PAD)`) y **desplazamiento vertical** (rueda del mouse, `↑`/`↓`, `RePág`/`AvPág`) con reserva de espacio sobre el cajón de procesos.
  - Incluso sin interfaces activas se siguen dibujando el cajón de procesos y el menú de escala si están abiertos (evitando popups invisibles); `ss`/`ip` dejan de consultarse en Mini-Desklet (incluyendo `--mini -p` y presionar `P` dentro de Mini-Desklet); en Mini-Desklet pausado se muestra el indicador `[||]` en la cabecera; los atajos de letras incluyen fallback latino en keymaps con grupos no latinos (cirílico, griego, etc.).
  - Barra superior y cabecera de tarjeta adaptativas (atajos y badge `[▾ 100%: ...]` en versión corta a 880 px, indicación explícita `(sin PHY, fallback)` en vista normal y `100%:~` en Mini-Desklet cuando se desconoce la velocidad real, `[|| CONGELADO]` siempre visible al frente y títulos truncados a 420 px), separación entre `0%` y `▾ Clic: Escala` en el eje Y, mayor margen inferior en la leyenda, volteo a la izquierda del tooltip de mira cerca del borde derecho, leyenda de estadísticas adaptativa (mostrando `N/D` en `Actual` y Mini-Desklet ante fallos de `/proc/net/dev` junto con `last_sample_valid` para apagar LEDs y alertas), cabecera Wi-Fi mostrando `TX/RX` cuando son asimétricos (y `max(TX, RX)` en Mini-Desklet), subdivisión horizontal en `present_buffer_chunked` para ventanas >16.384 px, detección y recuperación de `ifindex` para interfaces recreadas y recálculo inmediato de dependencias virtuales al desaparecer una interfaz.
  - Doble clic tras desaparecer una interfaz filtrada aísla directamente la tarjeta clickeada.
  - En modo Mini-Desklet, una interfaz inexistente muestra `<nombre> (no encontrada)` y sin interfaces activas muestra `"Sin interfaces activas"`.
  - Precisión unificada a 3 decimales (`normalize_manual_mbps`), entrada manual de hasta 12 caracteres en el menú, tolerancia `1e-4` en `approx_eq` y validación `0.1..=10_000_000 Mbps` en `--isp`.
- **Cajón de procesos (`ss`/`ip`) y tecla `A`:** Reporta explícitamente ausencia o fallo de `ss` e `ip` (sin pisar el estado de error con `"Consultando…"` en los reintentos periódicos), descarta respuestas obsoletas por número de generación al reabrir, conserva múltiples interfaces cuando comparten la misma IP (`BTreeMap<String, Vec<String>>`), excluye sockets de loopback (`lo`, `127.*`, `::1`), sincroniza el filtro por interfaz con las tarjetas efectivamente visibles tras el scroll vertical (tanto en el renderer como en la detección de cambios), Mini-Desklet respeta `scroll_offset`, la tecla `A` restablece también `show_inactive = false`, recorta sufijos `@parent` (ej. `vlan10@eth0`), y adapta el formato de filas (umbral ancho `82` chars y `PID {:>7}` para PIDs de hasta 7 dígitos) preservando `:puerto` en IPv4/IPv6 y `[ESTADO]` incluso a `420 px`.
- **Fuentes, teclado multi-layout XKB y limpieza:** La carga de fuente valida `FontVec::try_from_vec` en cada candidato (siguiendo con los fallbacks si un archivo está corrupto y avisando por `stderr`), `KeyboardMap` inicializa la extensión XKB (`xkb_use_extension(1, 0)` con feature `xkb` en `x11rb`), lee la tabla por grupo vía `xkb_get_map` (`MapPart::KEY_SYMS`) para soportar los 4 grupos de layout sin colisión con AltGr (respetando los bits 13–14 de `ev.state`), se suscribe a `XkbNewKeyboardNotify`/`XkbMapNotify` vía `xkb_select_events` para recargar cambios de mapa en vivo (ej. `setxkbmap`), ignora combinaciones con `Ctrl`/`Alt`/`Super` y admite `KP_Separator` (`0xffac`); se declaró `rust-version = "1.88"` en `Cargo.toml`, se eliminaron los campos sin uso `mcs_detail` y `samples_collected`, y `cargo clippy --all-targets` pasa con 0 avisos.

- **Suite de tests unitarios y de regresión (22 tests en `cargo test`):**
  - `collector.rs` (14 tests): `resolve_wifi_is_up` (incl. `dormant`), `classify_is_wifi` (exclusión de VLANs `wlp3s0.10`), herencia desde interfaz padre en VLANs (incl. cadenas anidadas `bond0` → `bond0.10`), herencia de `HalfDuplexWired`, historial Goodput con `uses_wifi_rules` por muestra, exclusión uniforme en borde de 300 s, generaciones en `reopen_top_processes()`, filtro de sockets de loopback, promedios ponderados y ventana de 300 s, `update_peak_hold`, saturación con `speed_known`, túneles sobre Wi-Fi (y no-herencia de velocidad desconocida al arrancar), persistencia de error en `request_top_processes`, `decode_iw_ssid` UTF-8, precisión/piso `1 Mbps` en `ScaleMode`, correlación temporal de `iw` tardío y `resolve_local_iface`.
  - `renderer.rs` (7 tests): `n = 1..=4` tarjetas sin superposición con el cajón abierto, popup y cajón con interfaces vacías, resistencia a tamaños extremos (`120×80` a `880×464`), `truncate_str` UTF-8 seguro, scroll vertical, indicador `[||]` y respeto de `scroll_offset` en Mini-Desklet, y `format_process_row` / `truncate_endpoint` (880 px, 420 px e IPv6).
  - `main.rs` (1 test): `KeyboardMap` con múltiples grupos (`us,fr`), NumLock, AZERTY, `KP_Separator` y fallback latino en layouts no latinos.

### Documentación
- Creados `CHANGELOG.md` (con el historial completo del proyecto) y `TODO.md` (hoja de ruta).
- Corregidos y sincronizados `README.md`, `--help`, `docs/ARCHITECTURE.md`, `docs/NETWORK_MODEL.md`, `docs/MULTI_OS_NETWORK_MONITORS.md` y `docs/BENCHMARKS_AND_COMPARISON.md` (Goodput estimado `65%` con piso `1 Mbps`, aproximación agregada `RX+TX`, `rx bitrate` legacy/datos, piso `100 Kbps`/`115 Kbps` en Auto-Escala, exclusiones de `--all`, `>=` en umbrales, `mkdir -p ~/.local/bin`, tamaño de binarios `~1,2 MB`, tiempo de cuadro completo `~7–12 ms`, `rateup >= 5 min`, BONE *BeOS Networking Environment*, scroll vertical, condiciones de referencia y escalado de framebuffers).

---

## 2026-12-09 — Precisión temporal, interfaces virtuales y pulido de UI (`2debe5b`..`56a7095`)

### Corregido
- **Interfaces virtuales con `sysfs`:** Detección vía ausencia de `/sys/class/net/<iface>/device` (no solo por prefijo de nombre), conservando el `speed` propio de `sysfs` cuando es válido (`> 0`, ej. bonds/VLANs) y heredando la velocidad del vínculo físico solo cuando falta (ej. `tailscale0`, `wg0`).
- **Eliminación de drift en muestreo a 1 Hz:** Avance con `last_tick += 1s` (con resync si se atrasa $\ge 3\text{ s}$, es decir $2\text{ s}$ tras avanzar $1\text{ s}$) para evitar acumulación de 10–40 ms por ciclo.
- **CLI y filtrado:** Interfaces en estado `DOWN` pasadas explícitamente por CLI se muestran igualmente en lugar de reportarse como "no encontradas"; atajos `1`–`4` fijan la interfaz por nombre.
- **Menú de escala y superposiciones logarítmicas:** Menú de escala compacto para entrar dentro de la altura de 1 sola tarjeta (`251 px`), filtrado completo de sockets antes de recortar la lista, mínimo `0.1 Mbps`, eje `-5m` exacto (`301` muestras) y prevención de solapamiento de etiquetas logarítmicas en estilo clásico y `wmnet`.
- **Limpieza:** Alineación de `--help`, corrección de `Categories=System;Monitor;` en `assets/pulse-net.desktop` y deduplicación del redimensionamiento automático.

### Documentación
- Sincronizadas métricas medidas de CPU/renderizado, 301 muestras y comportamientos de borde en `README.md`, `docs/ARCHITECTURE.md`, `docs/NETWORK_MODEL.md` y `docs/MULTI_OS_NETWORK_MONITORS.md`.

---

## 2026-12-08 — Rondas de auditoría de estabilidad, teclado y documentación (`a14bfb0`..`6a4311a`)

### Corregido
- **Primera auditoría (20 bugs):**
  - Snapshot real al pausar con `Espacio` (antes seguía dibujando en vivo).
  - Corte seguro UTF-8 en `truncate_str` (evitando panics con nombres de procesos no-ASCII).
  - Preservación de `saved_normal_size` y evitación de redimensionamientos erróneos en Mini-Desklet al usar `A`, `I`, `1`–`4` (Mini-Desklet no registra áreas de doble clic).
  - Cambio dinámico en vivo de *Always-on-Top* vía `ClientMessage` EWMH (`_NET_WM_STATE_ABOVE`).
  - Traducción de teclas por X11 KeySym independiente del layout + soporte de NumLock y dígitos AZERTY (`digit_or_dot`).
- **Segunda auditoría (renderizado, `wmnet` y `ss`):**
  - Estilo `wmnet` dividido limpiamente en dos mitades independientes sin solapamiento.
  - Cajón de procesos ordenado por `ESTAB` y cola activa (`Recv-Q + Send-Q`) y filtrado por interfaz vía `ip`.
  - Manejo correcto de interfaces Wi-Fi desconectadas (`DOWN`) y lectura inicial de `operstate`.
- **Tercera auditoría (Virtual duplex, hotplug y fuentes):**
  - Preservación de `DuplexMode::Virtual` sin pisarlo con `duplex=full` de `sysfs` (ej. `tailscale0`).
  - Cierre del popup de escala al entrar a Mini-Desklet y deshabilitación de `P`/`-p` en `--minimal`.
  - Redimensionamiento automático ante hotplug de interfaces, caché de `FontVec` y fallback de glifos.

### Documentación
- Corregidas imprecisiones históricas en `docs/MULTI_OS_NETWORK_MONITORS.md` (autoría de `wmnet` por Jesse B. Off, `PULSE.EXE` de OS/2 como monitor de CPU, atribución de umbrales y peak hold).
- Incorporado `assets/pulse-net.desktop` al repositorio y actualizado `--help`.

---

## 2026-11-15 a 2026-12-07 — Identidad Suite Pulse e integración de escritorio (`d34bb30`..`58730a8`)

### Agregado
- **Renombrado a `pulse-net` / `pnet` (Suite Pulse):** Migración técnica desde el nombre original `mrtg-rust`, manteniendo compatibilidad retroactiva mediante symlinks multi-call (`pulse-net-minimal`, `pnet-min`, `mrtg-rust`, `mrtg-minimal`).
- **Investigación multi-SO:** Agregado [`docs/MULTI_OS_NETWORK_MONITORS.md`](docs/MULTI_OS_NETWORK_MONITORS.md) documentando monitores de red de Solaris, BSD/X11, NeXTSTEP/macOS, OS/2 Warp, BeOS, IRIX y Windows NT–11 junto a las 12 ideas adoptadas.
- **Íconos e integración X11/Escritorio:** Diseño vectorial [`assets/pulse-net.svg`](assets/pulse-net.svg), PNG 128×128, datos ARGB32 embebidos en [`src/icon.rs`](src/icon.rs) (`_NET_WM_ICON`) y `WM_CLASS=pulse-net`.
- **Documentación:** Renovación integral de `README.md` con opciones CLI, compilación e instalación de escritorio.

---

## 2026-11-13 — Desarrollo inicial y unificación (`4e1d6da`..`d1bfbbd`)

### Agregado
- **Base minimalista (`4e1d6da`):** Monitor nativo de tráfico RX/TX en Rust con pipeline 2D puro en CPU (`tiny-skia` + `ab_glyph` + `x11rb`), transferencia franjeada `PutImage`, escala fija (`Unscaled`) al 100% del PHY negociado, modelo Half-Duplex (Wi-Fi CSMA/CA con curva `RX+TX`) vs. Full-Duplex, selector interactivo de escala en eje Y (presets ISP + entrada manual) y aislamiento de interfaz por doble clic achicando la ventana.
- **Características avanzadas (`d0fa405`, rama `candy`):** LEDs RX/TX parpadeantes, retención de pico (*Peak Hold*), gráfico simétrico opuesto (`wmnet`), pausa *Time-Freeze* con cursor crosshair, modo Mini-Desklet flotante, escala logarítmica ($\log_{10}$), alerta visual de saturación y cajón de procesos/sockets activos (`ss -tupn`).
- **Unificación en `main` (`a011095`):** Medición comparativa entre versiones minimal y completa, unificando ambas en una sola rama principal con soporte multi-call y flag `--minimal`.
