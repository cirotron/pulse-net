# Arquitectura Interna de `pulse-net` (`pnet`) — Suite Pulse

Este documento describe las decisiones de diseño e ingeniería tomadas en `pulse-net` para lograr un consumo de memoria y CPU un orden de magnitud menor que los monitores gráficos convencionales.

---

## 1. Por qué Evitamos Motores GPU 3D (`wgpu`, `OpenGL`, `Vulkan`)

La mayoría de los frameworks GUI modernos en Rust (`iced`, `egui`/`eframe`, `bevy`) inicializan un contexto de aceleración 3D (`Vulkan` o `OpenGL` mediante `Mesa`/`LLVMpipe`/drivers propietarios). Eso tiene dos costos ocultos importantes para un monitor de escritorio pequeño:

1. **Sobrecarga de memoria del driver gráfico:** Solo cargar las librerías compartidas de Vulkan/OpenGL, compilar los shaders del pipeline 2D y alojar el *swapchain* consume entre **50 MB y 110 MB de RAM RSS** antes de dibujar el primer píxel.
2. **Bucle de repintado continuo:** Muchos clientes gráficos redibujan a 60 Hz cuando hay animaciones o eventos del compositor.

### Nuestra Solución: Pipeline 2D Puro en CPU (`tiny-skia` + `ab_glyph` + `x11rb`)

```mermaid
flowchart LR
    A["/proc/net/dev (Kernel RAM)"] -->|Cada 1s| B["NetworkCollector (src/collector.rs)"]
    C["sysfs + iw nl80211"] -->|Cada 3s| B
    B -->|VecDeque 301 muestras| D["PulseNetRenderer (src/renderer.rs)"]
    D -->|tiny-skia + ab_glyph| E["Buffer BGRA en RAM"]
    E -->|PutImage por franjas| F["Ventana X11 / XWayland"]
```

* **`tiny-skia` (`no-default-features`, con `simd`):** Rasterizador vectorial 2D de alta velocidad con instrucciones SIMD en CPU (SSE2 por defecto en `x86_64`). Dibuja polígonos con antialiasing (el área verde de RX y el área ámbar Half-Duplex) y trazos punteados en **~8–9 milisegundos por cuadro** (≈8.6 ms medido a 1 Hz).
* **`ab_glyph`:** Rasterizador directo de glifos TrueType (`DejaVu Sans Mono`, `Liberation Mono` o la fuente resuelta vía `fc-match monospace`) sobre el buffer de píxeles sin depender de `Pango`, `Cairo` ni `HarfBuzz`.
* **`x11rb`:** Cliente puro en Rust del protocolo X11 sin librerías C intermedias.

---

## 2. Transferencia Franjeada (`present_buffer_chunked`)

En el protocolo X11, una solicitud `PutImage` tiene un límite máximo de longitud (`max-request-length`, típicamente 256 KB sin extensión BigRequests). Si una ventana se redimensiona a pantalla completa (por ejemplo `1920x1080`, que son ~8 MB por cuadro), un `PutImage` monolítico fallaría con error `BadLength`.

En [`src/main.rs`](../src/main.rs), la función `present_buffer_chunked` divide automáticamente el framebuffer en franjas horizontales de hasta 64 KB, garantizando compatibilidad con cualquier resolución o redimensionamiento.

---

## 3. Estructura de Módulos

| Archivo | Responsabilidad |
| :--- | :--- |
| [`Cargo.toml`](../Cargo.toml) | Configuración de dependencias mínimas, binarios `pulse-net` y `pnet`, y perfil `release` con `lto = true`, `strip = true` y `panic = "abort"`. |
| [`src/main.rs`](../src/main.rs) | Parseo de CLI, detección multi-call (`pulse-net`, `pnet`, `*-minimal`), creación de ventana X11, bucle de eventos (polling cada 30 ms, muestreo cada 1 s) y atajos de teclado por KeySym. |
| [`src/bin/pnet.rs`](../src/bin/pnet.rs) | Entrypoint directo para el alias de comando ultracorto `pnet`. |
| [`src/icon.rs`](../src/icon.rs) | Datos de ícono ARGB32 (32×32 y 48×48) embebidos para `_NET_WM_ICON`. |
| [`src/collector.rs`](../src/collector.rs) | Lectura directa de `/proc/net/dev` (1 Hz) y `sysfs`, más consultas periódicas vía `iw` (Wi-Fi), `ip` (mapeo IP→interfaz) y `ss` (cajón de sockets). |
| [`src/renderer.rs`](../src/renderer.rs) | Motor de dibujo `PulseNetRenderer` (`growright`, grilla porcentual fija, área RX verde, línea TX azul, estilo `wmnet`, curva Half-Duplex y tabla `Máx/Prom/Actual`). |
