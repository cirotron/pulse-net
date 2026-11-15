# Comparativa de Recursos y Rendimiento (`pulse-net` vs. Alternativas)

Resumen comparativo entre **`pulse-net`** (`pnet`, miembro de la Suite Pulse) y el resto de las herramientas para monitorear el tráfico de red.

---

## Tabla Comparativa de Consumo en Ejecución

| Herramienta | Tecnología | Memoria RAM (RSS aprox.) | Uso de CPU (Promedio) | Muestreo | Escala Fija 100% Vínculo |
| :--- | :--- | :---: | :---: | :---: | :---: |
| **`pulse-net` (`pnet`)** | Rust + `tiny-skia` + `x11rb` (CPU 2D) | **~8 – 12 MB** | **< 0.05%** | **1 s** | **Sí (Nativa + Half-Duplex)** |
| [`wlan_link_monitor.py`](file:///home/ciro/wlan_link_monitor.py) | Python 3.14 + `PyQt5` (`QPainter`) | ~55 – 68 MB | ~0.2% | 0.5 s | Sí (Nativa + Half-Duplex) |
| **Sniffnet** | Rust + `iced` (GPU Vulkan/GL) + `libpcap` | ~95 – 140 MB | ~1.5% – 4.0% | 1 s (por paquete) | No (Solo Auto-Escala) |
| **MRTG Clásico (`rateup`)** | Perl + C (`rateup` PNG por cron) | ~0 MB en reposo (~15 MB al correr) | ~0.05% | 15 s – 5 min | Sí (`Unscaled: dwmy`) |
| **Prometheus + Grafana** | Go + TypeScript/React (Web) | ~220 – 350 MB | ~0.5% – 1.5% | 5 s | Sí (Configurada en panel) |
| **Netdata** | C + Agente de métricas completo | ~180 – 260 MB | ~1.0% – 2.5% | 1 s | No (Auto-Escala dinámica) |

---

## ¿Cuándo usar cada una?

1. **`pulse-net` / `pnet` (Ventana de escritorio diaria):**
   * Ideal para tener abierta permanentemente sin gastar RAM ni batería, viendo en tiempo real qué porcentaje real del vínculo (`wlp3s0`, `enp0s31f6`, `tailscale0`) se está utilizando.
2. **Portal MRTG Clásico + `vnStat` (`http://localhost:8088`):**
   * Ideal para consultar el historial acumulado de horas, días, semanas y meses en imágenes PNG estáticas.
3. **Sniffnet / OpenSnitch:**
   * Ideales cuando ves un pico en `pulse-net` y querés responder *"¿qué proceso o qué IP remota está generando este tráfico ahora mismo?"*.
4. **Grafana + Prometheus (`http://localhost:3000`) / Netdata (`http://localhost:19999`):**
   * Ideales cuando querés cruzar el tráfico de red con métricas del sistema o hacer zoom interactivo sobre una ventana de tiempo pasada.
