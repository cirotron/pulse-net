# MRTG-Rust (`mrtg-rust`)

Monitor gráfico nativo ultraliviano para Linux escrito en **Rust**, inspirado en el clásico **MRTG (Multi Router Traffic Grapher)** de Tobi Oetiker, diseñado para mostrar el tráfico **RX / TX** de cada interfaz de red con **escala fija (`Unscaled`) donde el 100% equivale a la capacidad negociada del vínculo o al ancho de banda contratado al ISP**, contemplando enlaces **Half-Duplex (Wi-Fi 802.11 CSMA/CA)** y **Full-Duplex (Ethernet)**.

---

## Características Principales

* **Selector de Escala Interactivo en el Eje Y (Clic / Rueda del Mouse):**
  * Haciendo **clic izquierdo sobre la zona de escala del eje Y** (a la izquierda del gráfico) o sobre la etiqueta superior `[▾ 100% Escala = ...]` se abre un menú interactivo para fijar el 100% del gráfico en:
    * **100% Vínculo PHY (Auto-negociado)**
    * **65% Goodput Wi-Fi CSMA/CA**
    * **Ancho de banda ISP predefinido:** `50 Mbps`, `100 Mbps`, `200 Mbps`, `300 Mbps`, `500 Mbps`, `600 Mbps`, `1000 Mbps (1 Gbps)`
    * **Valor Manual en Mbps:** Mientras el menú está abierto, podés tipear cualquier número (por ejemplo `150` o `750`) y presionar `Enter`.
    * **Auto-Escala (Zoom dinámico)**
  * También podés girar la **rueda del mouse** o hacer **clic derecho** directamente sobre la zona del eje Y para subir/bajar de escala al instante sin abrir el menú.
* **Modelo Real de Half-Duplex vs. Full-Duplex:**
  * **Wi-Fi (`Half-Duplex 802.11 CSMA/CA`):** Como RX y TX comparten el mismo canal de radiofrecuencia, el gráfico dibuja tanto **RX (Área Verde)** y **TX (Línea Azul)** como la curva apilada de **Ocupación Total del Canal ($\text{RX} + \text{TX}$)**.
  * **Ethernet (`Full-Duplex`):** Evalúa el 100% de RX y el 100% de TX como canales independientes simultáneos.
* **Consumo Mínimo de Recursos (Zero-GPU 2D):**
  * Renderizado vectorial 2D en CPU (`tiny-skia` + `ab_glyph`) enviado directamente al servidor gráfico vía X11 `ZPixmap` (`x11rb`) sin inicializar pipelines 3D (OpenGL/Vulkan).
  * **~8–12 MB de RAM RSS** y **< 0.05% de CPU** (actualiza únicamente 1 vez por segundo).

---

## Uso y Opciones de Línea de Comandos

```bash
# Abrir mostrando todas las interfaces activas (wlp3s0, tailscale0, etc.)
mrtg-rust

# Abrir mostrando solo wlp3s0 con escala fija al plan del ISP (ej. 300 Mbps)
mrtg-rust --isp 300 wlp3s0

# Mostrar todas las interfaces (incluyendo desconectadas como enp0s31f6)
mrtg-rust --all

# Iniciar con el tema claro clásico de MRTG (fondo blanco/gris, verde #00cc00, azul #0000ff)
mrtg-rust --classic wlp3s0

# Iniciar fijando el 100% de la escala al Goodput efectivo Wi-Fi (65% del bitrate PHY)
mrtg-rust --goodput wlp3s0
```

---

## Controles de Mouse y Teclado en la Ventana

| Acción / Tecla | Función |
| :---: | :--- |
| **Doble Clic en un Gráfico** | Muestra **únicamente ese gráfico** y **achica la ventana** manteniendo el alto fijo del gráfico sin estirarlo. Otro doble clic vuelve a mostrar todas las interfaces. |
| **Clic Izquierdo en Eje Y** | Abre el selector de escala (`100% PHY`, `65% Goodput`, `ISP 50/100/200/300/500/600/1000 Mbps`, `Auto-Escala` o escribir número + `Enter`) |
| **Rueda del Mouse en Eje Y** | Sube / baja instantáneamente entre las escalas disponibles |
| **Clic Derecho en Eje Y** | Avanza al siguiente preset de escala |
| **`U`** | Ciclar entre los modos de escala del eje Y |
| **`H`** | Mostrar u ocultar el área/curva amarilla de **Ocupación Total Half-Duplex ($\text{RX} + \text{TX}$)** |
| **`T`** | Alternar entre **Tema Oscuro Moderno** y **Tema Claro Clásico MRTG** |
| **`A`** | Ver todas las interfaces activas apiladas en la misma ventana (ajustando el alto de la ventana) |
| **`I`** | Mostrar u ocultar interfaces en estado `DOWN` (desconectadas) |
| **`1` / `2` / `3`** | Enfocar únicamente la interfaz `#1` (`wlp3s0`), `#2` o `#3` (achicando la ventana) |
| **`Q` / `Esc`** | Cerrar el menú de escala (si está abierto) o salir de la aplicación |

---

## Documentación Auxiliar

* [Arquitectura Interna y Optimización de Recursos (`docs/ARCHITECTURE.md`)](file:///home/ciro/mrtg-rust/docs/ARCHITECTURE.md)
* [Modelo de Red: Escala Fija, Half-Duplex Wi-Fi vs. Full-Duplex (`docs/NETWORK_MODEL.md`)](file:///home/ciro/mrtg-rust/docs/NETWORK_MODEL.md)
* [Comparativa de Rendimiento y Consumo (`docs/BENCHMARKS_AND_COMPARISON.md`)](file:///home/ciro/mrtg-rust/docs/BENCHMARKS_AND_COMPARISON.md)
