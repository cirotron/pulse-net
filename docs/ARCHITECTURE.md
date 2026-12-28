# Arquitectura Interna de `pulse-net` (`pnet`) — Suite Pulse

Este documento describe las decisiones de diseño e ingeniería tomadas en `pulse-net` para lograr un consumo de **memoria RAM mucho menor** que los monitores gráficos basados en GPU 3D o web (hasta un orden de magnitud menos frente a herramientas como Sniffnet, Netdata o Grafana, manteniendo un uso moderado de CPU).

---

## 1. Por qué Evitamos Motores GPU 3D (`wgpu`, `OpenGL`, `Vulkan`)

La mayoría de los frameworks GUI modernos en Rust (`iced`, `egui`/`eframe`, `bevy`) inicializan un contexto de aceleración 3D (`Vulkan` o `OpenGL` mediante `Mesa`/`LLVMpipe`/drivers propietarios). Eso tiene dos costos ocultos importantes para un monitor de escritorio pequeño:

1. **Sobrecarga de memoria del driver gráfico:** Solo cargar las librerías compartidas de Vulkan/OpenGL, compilar los shaders del pipeline 2D y alojar el *swapchain* consume entre **50 MB y 110 MB de RAM RSS** antes de dibujar el primer píxel.
2. **Bucle de repintado continuo:** Muchos clientes gráficos redibujan a 60 Hz cuando hay animaciones o eventos del compositor.

### Nuestra Solución: Pipeline 2D Puro en CPU (`tiny-skia` + `ab_glyph` + `x11rb`)

```mermaid
flowchart LR
    A["/proc/net/dev + sysfs (hilo principal)"] -->|1s / 3s| B["NetworkCollector (src/collector.rs)"]
    C["iw (consultas paralelas por placa, timeout 2s c/u)"] -->|Cada 3s| B
    P["ip + ss (hilo async, timeout 2s por comando, solo P)"] -->|Cada 2s| B
    B -->|VecDeque 301 muestras con timestamp| D["PulseNetRenderer (src/renderer.rs)"]
    D -->|tiny-skia + ab_glyph| E["Buffer BGRA en RAM"]
    E -->|PutImage por franjas| F["Ventana X11 / XWayland"]
```

* **`tiny-skia` (`no-default-features`, con `simd` y `png-format`):** Rasterizador vectorial 2D de alta velocidad con instrucciones SIMD en CPU (SSE2 por defecto en `x86_64`) y codificación PNG nativa para capturas de ventana. Dibuja polígonos con antialiasing (el área verde de RX y el área ámbar Half-Duplex) y trazos punteados; el cuadro completo —geometría + texto con `ab_glyph` + conversión BGRA— toma **~7–12 ms por cuadro** en ventana estándar (`880×251 px`, variando según hardware y complejidad de las curvas, y escalando con la resolución; ~25 ms a `1920×1020`, con cerca de la mitad del tiempo en rasterizado de texto).
* **`ab_glyph`:** Rasterizador directo de glifos TrueType (`DejaVu Sans Mono`, `Liberation Mono` o la fuente resuelta vía `fc-match monospace`) sobre el buffer de píxeles sin depender de `Pango`, `Cairo` ni `HarfBuzz`.
* **`x11rb`:** Cliente puro en Rust del protocolo X11 sin librerías C intermedias.
* **`libc`:** Definiciones ABI portables para `clock_gettime(CLOCK_BOOTTIME)`, `time` y `localtime_r` (seguro en Linux de 32 bits con `time64`).

---

## 2. Transferencia Franjeada (`present_buffer_chunked`)

En el protocolo X11 core, una solicitud `PutImage` está acotada por `max-request-length` (típicamente 256 KB sin la extensión `BIG-REQUESTS`; aunque `x11rb` negocia `BIG-REQUESTS` si el servidor la soporta, exceder el límite máximo del servidor provoca un fallo local `MaximumRequestLengthExceeded`).

En [`src/main.rs`](../src/main.rs), la función `present_buffer_chunked` divide automáticamente el framebuffer BGRA (4 bytes/píxel en servidores X11 TrueColor de profundidad 24/32 bits) en bloques fijos de hasta `64 KiB` —sin consultar el `max-request-length` negociado con el servidor X11, manteniéndose por debajo del límite habitual de `256 KiB` sin `BIG-REQUESTS`— (y subdivide en bloques horizontales si el ancho supera `16.384 px`, hasta el límite de `32.767 px` por eje que impone `INT16` en el protocolo X11 `PutImage`), evitando picos de buffer al redimensionar la ventana. Además, la ventana acota su altura automática al alto del monitor XRandR actual (`<= u16::MAX`, reajustándose también si se mueve a un monitor más bajo, sin impedir redimensionados manuales dentro de ese tope) y actualiza dinámicamente `WM_NORMAL_HINTS` (`420×251 px` en modo normal, `420×349 px` con cajón de procesos y `270×125 px` en Mini-Desklet).

---

## 3. Estructura de Módulos

| Archivo | Responsabilidad |
| :--- | :--- |
| [`Cargo.toml`](../Cargo.toml) | Configuración de dependencias por plataforma (`x11rb`+`libc` en Linux, `windows-sys`+`winresource` en Windows), binarios `pulse-net` y `pnet`, y perfil `release` con `lto = true`, `strip = true` y `panic = "abort"`. |
| [`build.rs`](../build.rs) | Script de compilación para Windows: configura `/SUBSYSTEM:WINDOWS` (o `-mwindows` en GNU) e incrusta `assets/pulse-net.ico` en los ejecutables `.exe` vía `winresource`. |
| [`src/main.rs`](../src/main.rs) | Parseo de CLI, detección multi-call (`pulse-net`, `pnet`, `pnet-min`, `*-minimal`, con o sin `.exe`), bucle X11 en Linux (`WM_NORMAL_HINTS` dinámico, `_NET_WM_ICON`, `WM_CLASS`, atajos multi-layout XKB), despacho a `win_app::run` en Windows y guardado asíncrono de capturas PNG (`OpenOptions::create_new`). |
| [`src/win_app.rs`](../src/win_app.rs) | Frontend nativo Win32 en Windows (`RefCell<WinAppState>` con `try_borrow_mut` para evitar préstamos mutables simultáneos y acciones Win32 diferidas para reducir la reentrada en `wnd_proc`, `StretchDIBits` directo sobre BGRA, `WM_TIMER` 50 ms, Mini-Desklet *Always-on-Top* arrastrable, ícono `LoadImageW` y entrada de teclado/mouse). |
| [`src/bin/pnet.rs`](../src/bin/pnet.rs) | Entrypoint directo para el alias de comando ultracorto `pnet`. |
| [`src/icon.rs`](../src/icon.rs) | Datos de ícono ARGB32 (32×32 y 48×48) embebidos para `_NET_WM_ICON` en X11 (y respaldo en Windows). |
| [`src/collector.rs`](../src/collector.rs) | Modelo de datos compartido (`InterfaceData`, `TrafficSample`, `BootInstant`, `ScaleMode`) y colector Linux (`/proc/net/dev` 1 Hz, `sysfs`, consultas `iw` independientes por placa con timeout `2 s` e hilo `ip`/`ss`). |
| [`src/collector_win.rs`](../src/collector_win.rs) | Colector nativo Windows: `GetIfTable2` (contadores 64 bits y velocidad física), `WlanQueryInterface` en hilo separado, `GetIpForwardTable2` + `GetIpInterfaceTable` (métrica efectiva de ruta) y `GetExtendedTcpTable`/`GetExtendedUdpTable` + `GetAdaptersAddresses` para procesos. |
| [`src/renderer.rs`](../src/renderer.rs) | Motor de dibujo multiplataforma `MrtgRenderer` (`growright` sobre eje X de tiempo real de 300 s, grilla porcentual fija, área RX verde, línea TX azul, estilo `wmnet`, curva Half-Duplex, crosshair histórico, tabla `Máx/Prom/Actual`, menú contextual de clic derecho y notificaciones temporales *toast*). |
