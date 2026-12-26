# Comparativa de Recursos y Rendimiento (`pulse-net` vs. Alternativas)

Resumen comparativo entre **`pulse-net`** (`pnet`, miembro de la Suite Pulse) y otras herramientas habituales en Linux para monitorear el tráfico de red.

---

## Tabla Comparativa de Consumo en Ejecución

| Herramienta | Tecnología | Memoria RAM (RSS aprox.) | Uso de CPU (Promedio) | Muestreo | Escala Fija 100% Vínculo |
| :--- | :--- | :---: | :---: | :---: | :---: |
| **`pulse-net` (`pnet`)** | Rust + `tiny-skia` + `x11rb` (CPU 2D) | **~8 – 12 MB** | **~1 – 3% (≈2.2%)** | **1 s** | **Sí (Nativa + Half-Duplex)** |
| **Monitor Python + PyQt5** | Python 3 + `PyQt5` (`QPainter`) | ~55 – 68 MB | ~0.2% | 0.5 s | Depende de implementación |
| **Sniffnet** | Rust + `iced` (GPU Vulkan/GL) + `libpcap` | ~95 – 140 MB | ~1.5% – 4.0% | 1 s (por paquete) | No (Solo Auto-Escala) |
| **MRTG Clásico (`rateup`)** | Perl + C (`rateup` PNG por cron) | ~0 MB en reposo (~15 MB al correr) | ~0.05% | $\ge 5$ min (sub-minuto requiere `rrdtool`) | Sí (`Unscaled: dwmy`) |
| **Prometheus + Grafana** | Go + TypeScript/React (Web) | ~220 – 350 MB | ~0.5% – 1.5% | 5 s | Sí (Configurada en panel) |
| **Netdata** | C + Agente de métricas completo | ~180 – 260 MB | ~1.0% – 2.5% | 1 s | No (Auto-Escala dinámica) |

> **Condiciones de referencia y alcance:** Los rangos de esta tabla son **valores orientativos de escritorio Linux x86_64** para una ventana de tamaño estándar (`~880×251–464 px`, 1 a 2 interfaces activas, cajón de procesos cerrado, muestreo a `1 Hz`). No constituyen un benchmark formal multiplataforma: el consumo real varía según el CPU, la versión de cada herramienta, el servidor gráfico (X11/XWayland) y el tamaño de ventana. En particular, `pulse-net` mantiene dos buffers de píxeles en RAM (`Pixmap` RGBA + buffer BGRA para `PutImage`), por lo que la huella de memoria escala con la resolución de la ventana (por ejemplo, `~2.4 MiB` en `880×350`, pero `~15.8 MiB` solo de framebuffers si se maximiza a `1920×1080`).

---

## ¿Cuándo usar cada una?

1. **`pulse-net` / `pnet` (Ventana de escritorio diaria):**
   * Ideal para tener abierta permanentemente con una huella de RAM muy baja (`~8–12 MB` en tamaño estándar) y carga moderada de CPU, viendo en tiempo real qué porcentaje del vínculo físico o contratado al ISP se está utilizando.
2. **MRTG Clásico + `vnStat`:**
   * Ideales para consultar el historial acumulado de horas, días, semanas y meses en imágenes PNG estáticas o reportes persistentes.
3. **Sniffnet / OpenSnitch:**
   * Ideales cuando ves un pico en `pulse-net` y querés inspeccionar en detalle qué conexión, protocolo o proceso genera ese tráfico.
4. **Grafana + Prometheus / Netdata:**
   * Ideales cuando necesitás correlacionar el tráfico de red con métricas del sistema a lo largo de días o en múltiples servidores.
