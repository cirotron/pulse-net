<p align="center">
  <img src="assets/pulse-net.svg" alt="Pulse-Net" width="72" height="72" />
</p>

<p align="center">
  <a href="https://github.com/cirotron/pulse-net/actions/workflows/ci.yml"><img src="https://github.com/cirotron/pulse-net/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0" /></a>
  <img src="https://img.shields.io/badge/rust-1.88%2B-orange.svg" alt="Rust 1.88+" />
</p>

# Pulse-Net (`pulse-net` / `pnet`) — Suite Pulse

<p align="center">
  <img src="assets/screenshot.png" alt="Captura de pantalla de Pulse-Net mostrando tráfico Wi-Fi Half-Duplex y Ethernet Gigabit" width="880" />
</p>

Monitor gráfico nativo ultraliviano para **Linux (X11)** y **Windows (Win32)** escrito en **Rust**, parte integral de la **Suite Pulse** (en homenaje al clásico *Pulse* de BeOS y OS/2 Warp, sumado a la ingeniería de Solaris, IRIX, NeXTSTEP y Windows NT; con estética visual clásica inspirada en **MRTG** de Tobi Oetiker).

`pulse-net` está diseñado para monitorear el tráfico **RX / TX** de cada interfaz de red con **escala fija (`Unscaled`) donde el 100% equivale a la capacidad negociada del vínculo o al ancho de banda contratado al ISP**, contemplando enlaces **Half-Duplex (Wi-Fi 802.11 CSMA/CA)** y **Full-Duplex (Ethernet)**.

Gracias a su pipeline 2D puro en CPU (`tiny-skia` + `ab_glyph` + `x11rb` en Linux o Win32 `StretchDIBits` en Windows, sin dependencias de Vulkan ni OpenGL), en Linux opera con una huella aproximada de **8–12 MB de RAM RSS** y **~1–3% de CPU** (≈2.2% típico; ver [comparativa completa en Linux](docs/BENCHMARKS_AND_COMPARISON.md)).

El proyecto está unificado en una única rama de desarrollo principal (**`main`**) con soporte **multi-call y flag `--minimal`**:
* **Modo Completo (`pulse-net` o `pnet`):** Incluye todos los chiches visuales e interactivos inspirados en **Solaris, NeXTSTEP/macOS, OS/2 Warp, BeOS, IRIX, BSD/X11 y Windows NT-11**.
* **Modo Minimalista (`pulse-net --minimal`, `pnet --minimal` o invocando `pulse-net-minimal` / `pnet-min`):** Desactiva LEDs, peak hold, alerta visual de saturación, cursor de mira (crosshair) y cajón de procesos, brindando una experiencia limpia, sobria y purista del monitor clásico original.

> **Compatibilidad retroactiva:** Los alias legados `mrtg-rust` y `mrtg-minimal` siguen siendo reconocidos mediante symlinks multi-call.

---

## Familia Suite Pulse

| Aplicación | Alias CLI | Métrica Supervisada |
| :--- | :---: | :--- |
| **`pulse-net`** | **`pnet`** | **Tráfico de interfaces de red (TX / RX / Goodput / Half & Full Duplex)** |
| `pulse-cpu` | `pcpu` | Carga de CPU multi-core, frecuencia dinámica y temperatura del die |
| `pulse-ram` | `pram` | Memoria RAM física, buffers, cache de disco y espacio Swap |
| `pulse-temp` | `ptemp` | Sensores térmicos por núcleo, paquete y GPUs |

---

## Características de la Aplicación

1. **Escala Fija (`Unscaled`) y Selector Interactivo de Ancho de Banda (Eje Y):**
   - El techo del 100% refleja la capacidad negociada del enlace (PHY negociado o Goodput estimado al 65% en Wi-Fi, con fallback a `100 Mbps` si falta telemetría del driver/`iw` —`65 Mbps` efectivos en Wi-Fi con modo Goodput—) o el ancho contratado al ISP. Al hacer clic en el eje Y se despliega un selector con presets (50 a 1000 Mbps) y **entrada manual de Mbps ($0.1$ a $10\,000\,000$) por teclado** confirmada con `Enter`.

2. **Aislamiento de Interfaz por Doble Clic:**
   - Hacer doble clic sobre cualquier gráfico oculta el resto y redimensiona automáticamente la ventana al alto exacto de esa tarjeta (sin estirar el gráfico). Un segundo doble clic restaura la vista completa (incluidas las inactivas si estaban habilitadas con `I`).

3. **Gráfico Simétrico Opuesto (`wmnet` X11 style — Tecla `O`):**
   - En lugar de superponer RX y TX sobre el mismo suelo, RX (bajada) ocupa la mitad superior desde el techo hacia el centro, y TX (subida) ocupa la mitad inferior desde el suelo hacia el centro sin solaparse jamás, permitiendo una lectura instantánea de asimetría o saturación.

4. **LEDs de Tráfico Parpadeantes (estilo Windows 95/98 / `tleds`):**
   - Indicadores cuadrados luminosos en la cabecera de cada tarjeta (`■ RX` verde y `■ TX` azul) con halo de resplandor que se encienden ante actividad de paquetes o tráfico en el último segundo.

5. **Línea de Retención de Pico (*Peak Hold Line*):**
   - Marcadores de retención inspirados en vúmetros clásicos que memorizan durante 3 segundos el pico máximo de velocidad promedio entre muestras (1 Hz) antes de descender suavemente.

6. **Alerta Visual de Saturación / Contención Wi-Fi (modelo `nicstat` + heurística 802.11):**
   - Detección automática cuando el tráfico alcanza o supera el umbral de alerta contra la **capacidad negociada (PHY)** conocida del enlace (`>=65%` del PHY en Wi-Fi CSMA/CA o `>=90%` en Ethernet, independientemente de la escala ISP elegida; desactivada si la velocidad del enlace es desconocida). La tarjeta resalta con borde y badge ámbar/rojo de advertencia.

7. **Modo "Mini-Desklet" Flotante (NeXTSTEP AppIcon / BeOS Replicant — Tecla `M` o `D`):**
   - La ventana se colapsa a una pequeña baldosa de 270×125 px, fija el estado *Always-on-Top* (`_NET_WM_STATE_ABOVE`) y presenta un sparkline de alta densidad de la **primera interfaz visible** según el filtro activo, ideal para anclar en una esquina del monitor.

8. **Pausa y Exploración de Historial (*Time-Freeze & Crosshair* de IRIX PCP — Tecla `Espacio`):**
   - Congela el gráfico y el cajón de procesos mediante un snapshot (si abrís el cajón estando ya en pausa, o si estaba en estado `Loading` al pausar, al completarse se muestra con la etiqueta `[actuales, post-pausa]`). Al mover el mouse sobre el área de trazado (en modo completo), se despliega una línea vertical de mira (*crosshair*) con un tooltip que muestra el tiempo transcurrido respecto del instante de referencia congelado (`window_now` / última muestra, `Hace 84s`), la velocidad formateada (`bps`/`Kbps`/`Mbps`/`Gbps`) y el porcentaje de ocupación (contra el techo PHY/Goodput de ese instante en esos modos, o contra la escala fija/auto-escala activa).

9. **Escala Logarítmica Opcional (estilo `iftop` — Tecla `L`):**
   - Mapeo matemático $\log_{10}$ (piso 1 Kbps) con marcas de red de 1 Kbps a 1 Gbps en estilo clásico (y en estilo `wmnet`, `10 Kbps`, `1 Mbps` y `100 Mbps` por mitad cuando hay margen vertical suficiente sin pisar la línea central del 100%, por lo que `100 Mbps` aparece por encima de ~1,48 Gbps en altura estándar), permitiendo visualizar simultáneamente micro-tráfico (SSH, DNS, pings) junto a descargas masivas.

10. **Cajón de Procesos y Conexiones Activas (Windows Resource Monitor `resmon` — Tecla `P`):**
    - Panel inferior desplegable que consulta sockets activos en segundo plano (`ss -tupn` + `ip` en Linux; `GetExtendedTcpTable`/`GetExtendedUdpTable` + `GetAdaptersAddresses` en Windows), asociados heurísticamente a cada interfaz por dirección IP local, ordenándolos por `ESTAB` (y en Linux además por cola activa `Recv-Q + Send-Q`; en Windows la tabla IP Helper no expone bytes en cola) y filtrándolos por interfaz cuando hay una sola tarjeta visible (marcando con `~` las conexiones cuya IP local está asignada a varias interfaces). Sin privilegios elevados, el SO oculta el nombre/PID de procesos protegidos o de otros usuarios (mostrados como `desconocido`).

11. **Capturas PNG Nativas y Menú Contextual (Tecla `S` / `F12` o Clic Derecho):**
    - Guarda una captura limpia de la ventana en formato `.png` directamente desde el framebuffer en memoria (`tiny-skia`, sin subprocesos externos) en `$XDG_PICTURES_DIR` en Linux (o la ruta `XDG_PICTURES_DIR` de `$XDG_CONFIG_HOME/user-dirs.dirs` / `~/.config/user-dirs.dirs`, luego `~/Imágenes`, `~/Pictures`, `$HOME` o `.`) y en `%USERPROFILE%\Pictures` en Windows (luego `Imágenes`, `Desktop`, `%USERPROFILE%` o `.`), con nombre `pulse-net_YYYY-MM-DD_HH-MM-SS.png`, aviso temporal en ventana y ruta impresa por `stdout`. El menú contextual con clic derecho ofrece acceso rápido a la captura y a los modos principales.

---

## Atajos de Teclado y Controles de Mouse

| Acción / Tecla | Función |
| :---: | :--- |
| **`Espacio`** | **Pausar / Descongelar el gráfico (*Time-Freeze*)** para explorar con el cursor de mira (modo completo) |
| **`O`** | Alternar estilo de gráfico: **Clásico Pulse** $\leftrightarrow$ **Simétrico Opuesto (`wmnet`)** |
| **`L`** | Alternar tipo de escala del eje Y: **Lineal** $\leftrightarrow$ **Logarítmica ($\log_{10}$)** |
| **`M` / `D`** | Alternar modo **Mini-Desklet compacto** flotante (*Always-on-Top*, primera interfaz visible) |
| **`P`** | Mostrar u ocultar el **cajón de procesos y sockets activos** (`ss -tupn` en Linux / IP Helper API en Windows, deshabilitado en `--minimal`) |
| **Doble Clic en un Gráfico** | Aislar **únicamente ese gráfico** achicando la ventana (o restaurar todas las interfaces) |
| **Clic Izquierdo en Eje Y** | Abrir el selector interactivo de escala del 100% (admite escritura manual de $0.1$ a $10\,000\,000$ Mbps, redondeada a 3 decimales, + `Enter`) |
| **Rueda del Mouse en Eje Y** | Subir / bajar instantáneamente entre escalas predefinidas |
| **Clic Derecho en Eje Y / Selector** | Ciclar rápidamente al siguiente preset de escala (también funciona haciendo clic derecho sobre el selector de escala abierto) |
| **Clic Derecho en la Ventana** | Abrir menú contextual rápido (**Guardar captura `.png`**, pausar, estilo, escala, tema, Mini-Desklet, procesos; en Mini-Desklet muestra solo captura, pausar y salir de Mini-Desklet; fuera del eje Y y del selector, cierra el selector de escala si estaba abierto) |
| **`S` / `F12`** | Guardar captura limpia de la ventana en `.png` (en `$XDG_PICTURES_DIR` / `user-dirs.dirs` / `~/Imágenes` / `~/Pictures` en Linux, o `%USERPROFILE%\Pictures` / `Desktop` en Windows; funciona también en pausa y Mini-Desklet) |
| **`U`** | Ciclar modos de escala del eje Y |
| **`H`** | Mostrar u ocultar la curva de ocupación total Half-Duplex ($\text{RX} + \text{TX}$, solo estilo Clásico; Wi-Fi, túneles sobre Wi-Fi y Ethernet half-duplex) |
| **`T`** | Alternar tema: **Oscuro Moderno** $\leftrightarrow$ **Clásico Claro** |
| **`A`** | Mostrar todas las interfaces activas apiladas (y volver a ocultar las inactivas `DOWN`) |
| **`I`** | Incluir u ocultar interfaces desconectadas (`DOWN`) |
| **`1` / `2` / `3` / `4`** | Ver únicamente la interfaz `#1`, `#2`, `#3` o `#4` (activas físicas alfabéticamente primero, luego activas virtuales, y al final las inactivas si están visibles con `I`; en el teclado numérico requiere `NumLock` encendido) |
| **Rueda / `↑` `↓` / `RePág` `AvPág`** | Desplazar verticalmente las tarjetas cuando hay más interfaces que el alto de pantalla (incluye `↑`/`↓`/`RePág`/`AvPág` del teclado numérico con `NumLock` apagado) |
| **`Q` / `Esc`** | Cerrar el menú de escala o menú contextual si están abiertos, o salir de la aplicación |

---

## Uso desde la Terminal

```text
pulse-net [OPCIONES] [INTERFAZ]
pnet [OPCIONES] [INTERFAZ]
```

| Opción / Argumento | Descripción |
| :--- | :--- |
| `[INTERFAZ]` | Opcional: iniciar mostrando únicamente esa interfaz (ej. `wlp3s0`, `enp0s31f6`, `Wi-Fi`; las interfaces excluidas —en Linux `lo`, `veth*`, `br-*`, `docker*`; en Windows loopback y filtros/pseudo-adaptadores— figurarán como «no disponible» aunque existan) |
| `--minimal` | Iniciar en modo minimalista puro (sin LEDs, peak hold, cajón de procesos, alerta de saturación ni crosshair) |
| `-a`, `--all` | Mostrar todas las interfaces detectadas, incluyendo inactivas `DOWN` (excluyendo loopback y pseudo-interfaces del sistema) |
| `-i`, `--isp <MBPS>` | Fijar el 100% de la escala al ancho de banda ISP en Mbps (ej. `--isp 300`) |
| `-c`, `--classic`, `--light` | Iniciar con el tema claro clásico |
| `-g`, `--goodput` | Fijar el 100% al Goodput estimado CSMA/CA (65% PHY en Wi-Fi) |
| `-z`, `--autoscale` | Iniciar en modo Auto-Escala dinámica |
| `-o`, `--opuesto`, `--wmnet` | Iniciar con gráfico simétrico opuesto |
| `-l`, `--log` | Iniciar con escala logarítmica ($\log_{10}$) |
| `-m`, `--mini`, `--desklet` | Iniciar en modo Mini-Desklet compacto flotante |
| `-p`, `--proc` | Iniciar con el cajón de procesos y sockets top abierto |
| `-h`, `--help` | Mostrar la ayuda completa en terminal |

### Ejemplos

```bash
# Ejecutar en modo completo (con todos los chiches)
pulse-net
# o con el alias corto:
pnet

# Ejecutar en modo minimalista puro (sin chiches, estilo clásico)
pnet --minimal
# o directamente mediante los symlinks multi-call:
pnet-min
pulse-net-minimal

# Iniciar en modo Mini-Desklet flotante sobre una interfaz específica
pnet --mini wlp3s0

# Iniciar con gráfico simétrico opuesto y escala logarítmica
pnet --opuesto --log wlp3s0

# Iniciar con el cajón de procesos abierto y escala fija ISP a 300 Mbps
pnet --isp 300 --proc wlp3s0

# Iniciar en tema claro mostrando también interfaces inactivas
pnet --classic --all
```

---

## Requisitos, Compilación e Integración de Escritorio

### Requisitos
* **Sistema:**
  * **Linux:** servidor X11 o XWayland.
  * **Windows:** Windows 10/11 (x86_64) con Win32, IP Helper API y WLAN API nativas (sin dependencias externas).
* **Compilación:** Rust `1.88` o superior (`rust-version = "1.88"`). En Windows se requiere el toolchain MSVC (`x86_64-pc-windows-msvc` + Visual Studio Build Tools) o MinGW-w64 (`x86_64-pc-windows-gnu`).
* **Fuente TrueType monoespaciada:**
  * En Linux: `DejaVu Sans Mono`, `Liberation Mono` o cualquier fuente devuelta por `fc-match monospace`.
  * En Windows: `Consolas`, `Lucida Console` o `Courier New` (incluidas de serie en `%WINDIR%\Fonts`).
  * Si no se encuentra ninguna fuente válida, la ventana abre pero sin texto.
* **Opcionales en tiempo de ejecución (Linux):**
  * `iw` (para consultar el bitrate PHY negociado en interfaces Wi-Fi vía `nl80211`).
  * `ip` y `ss` del paquete `iproute2` (para el cajón de procesos y sockets activos con la tecla `P`, filtrado por interfaz).

### Compilación e Instalación
```bash
cargo build --release
```

Esto genera dos binarios nativos optimizados (`lto`, `strip`, `panic = "abort"`, ~1–1,4 MB cada uno) en `target/release/`:
* **Linux:** `target/release/pulse-net` y `target/release/pnet`
* **Windows:** `target/release/pulse-net.exe` y `target/release/pnet.exe` (con ícono embebido y subsistema GUI sin consola trasera)

En Linux, para instalarlos en `~/.local/bin/` junto con los alias minimalistas (y opcionalmente los legados `mrtg-rust` / `mrtg-minimal`; asegurate de que `~/.local/bin` esté en el `PATH` de tu sesión gráfica para que el lanzador `.desktop` arranque correctamente):
```bash
mkdir -p ~/.local/bin
install -m 755 target/release/pulse-net target/release/pnet ~/.local/bin/
ln -sf ~/.local/bin/pulse-net ~/.local/bin/pulse-net-minimal
ln -sf ~/.local/bin/pulse-net ~/.local/bin/pnet-min
# Alias legados opcionales:
ln -sf ~/.local/bin/pulse-net ~/.local/bin/mrtg-rust
ln -sf ~/.local/bin/pulse-net ~/.local/bin/mrtg-minimal
```

### Íconos e Integración de Escritorio
* **Activos incluidos en el repositorio:** Ícono vectorial en [`assets/pulse-net.svg`](assets/pulse-net.svg), versión raster 128×128 en [`assets/pulse-net.png`](assets/pulse-net.png), ícono multi-tamaño para Windows en [`assets/pulse-net.ico`](assets/pulse-net.ico) y lanzador de escritorio Linux en [`assets/pulse-net.desktop`](assets/pulse-net.desktop).
* **Instalación en el escritorio del usuario:**
  ```bash
  install -Dm 644 assets/pulse-net.svg ~/.local/share/icons/hicolor/scalable/apps/pulse-net.svg
  install -Dm 644 assets/pulse-net.png ~/.local/share/icons/hicolor/128x128/apps/pulse-net.png
  install -Dm 644 assets/pulse-net.desktop ~/.local/share/applications/pulse-net.desktop
  gtk-update-icon-cache -f ~/.local/share/icons/hicolor/ 2>/dev/null || true
  ```
* **Integración nativa X11:** El binario embebe los píxeles ARGB32 (32×32 y 48×48) en [`src/icon.rs`](src/icon.rs) y declara `_NET_WM_ICON` y `WM_CLASS=pulse-net`, para que los gestores de ventanas compatibles (como GNOME Shell, el Dock y Alt-Tab) muestren el ícono nativo y lo emparejen con `pulse-net.desktop` una vez instalado, incluso cuando se lanza desde terminal.

---

## Documentación Técnica Adicional

* [`CHANGELOG.md`](CHANGELOG.md): Registro cronológico de cambios, correcciones y mejoras de `pulse-net`.
* [`TODO.md`](TODO.md): Lista de tareas pendientes, optimizaciones y hoja de ruta del proyecto.
* [`docs/MULTI_OS_NETWORK_MONITORS.md`](docs/MULTI_OS_NETWORK_MONITORS.md): **Monitores Gráficos de Red en Sistemas Operativos Clásicos y Modernos** (Solaris `kstat`/`nicstat`, BSD/X11 `wmnet`/`iftop`, NeXTSTEP/macOS AppIcons, OS/2 Warp `PULSE.EXE`, BeOS Replicants, SGI IRIX `pmchart`, Windows NT a 11 y las 12 ideas de ingeniería de `pulse-net`).
* [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): Arquitectura interna del pipeline 2D puro en CPU (`tiny-skia` + `x11rb`) y transferencia franjeada X11.
* [`docs/NETWORK_MODEL.md`](docs/NETWORK_MODEL.md): Modelo físico de red: Escala fija (`Unscaled`), Full-Duplex vs. Half-Duplex CSMA/CA y telemetría `nl80211`.
* [`docs/BENCHMARKS_AND_COMPARISON.md`](docs/BENCHMARKS_AND_COMPARISON.md): Comparativa de consumo de memoria RAM y CPU frente a Sniffnet, Netdata, Grafana y scripts Python.

---

## Licencia

Licenciado bajo cualquiera de las siguientes opciones, a tu elección:

* **Licencia MIT** ([`LICENSE-MIT`](LICENSE-MIT))
* **Licencia Apache, Versión 2.0** ([`LICENSE-APACHE`](LICENSE-APACHE))
