# Pulse-Net (`pulse-net` / `pnet`) — Suite Pulse

Monitor gráfico nativo ultraliviano para Linux escrito en **Rust**, parte integral de la **Suite Pulse** (en homenaje al clásico *Pulse* de BeOS y OS/2 Warp, sumado a la ingeniería de Solaris, IRIX, NeXTSTEP y Windows NT; con estética visual clásica inspirada en **MRTG** de Tobi Oetiker).

`pulse-net` está diseñado para monitorear el tráfico **RX / TX** de cada interfaz de red con **escala fija (`Unscaled`) donde el 100% equivale a la capacidad negociada del vínculo o al ancho de banda contratado al ISP**, contemplando enlaces **Half-Duplex (Wi-Fi 802.11 CSMA/CA)** y **Full-Duplex (Ethernet)**.

El proyecto está unificado en una única rama de desarrollo principal (**`main`**) con soporte **multi-call y flag `--minimal`**:
* **Modo Completo (`pulse-net` o `pnet`):** Incluye todos los chiches visuales e interactivos inspirados en **Solaris, NeXTSTEP/macOS, OS/2 Warp, BeOS, IRIX, BSD/X11 y Windows NT-11**.
* **Modo Minimalista (`pulse-net --minimal`, `pnet --minimal` o invocando los alias `pulse-net-minimal`, `pnet-min`, `mrtg-minimal`):** Desactiva LEDs, picos y cajones, brindando una experiencia limpia, sobria y purista del monitor clásico original.

---

## Familia Suite Pulse

| Aplicación | Alias CLI | Métrica Supervisada |
| :--- | :---: | :--- |
| **`pulse-net`** | **`pnet`** | **Tráfico de interfaces de red (TX / RX / Goodput / Half & Full Duplex)** |
| [`pulse-cpu`](file:///home/ciro/.local/bin/pulse-cpu) | `pcpu` | Carga de CPU multi-core, frecuencia dinámica y temperatura del die |
| [`pulse-ram`](file:///home/ciro/.local/bin/pulse-ram) | `pram` | Memoria RAM física, buffers, cache de disco y espacio Swap |
| [`pulse-temp`](file:///home/ciro/.local/bin/pulse-temp) | `ptemp` | Sensores térmicos por núcleo, paquete y GPUs |

---

## Características de la Aplicación

1. **Gráfico Simétrico Opuesto (`wmnet` X11 style — Tecla `O`):**
   - En lugar de superponer RX y TX sobre el mismo suelo, RX (bajada) crece desde el techo de la ventana hacia abajo, y TX (subida) crece desde el suelo hacia arriba. Ambos se encuentran en el centro sin solaparse, permitiendo una lectura instantánea de asimetría o saturación.

2. **LEDs de Tráfico Parpadeantes (Windows 95/98 / OS/2 `Pulse`):**
   - Indicadores luminosos en la cabecera de cada tarjeta (`● RX` verde y `● TX` azul) con halo de brillo dinámico que titilan y cambian de intensidad según la tasa de paquetes y bytes del último segundo.

3. **Línea de Retención de Pico (*Peak Hold Line* de IRIX `pmchart`):**
   - Marcadores de retención que memorizan el nivel máximo alcanzado durante 3 segundos antes de descender suavemente, haciendo visibles ráfagas rápidas de tráfico.

4. **Alerta Visual de Saturación / Contención Wi-Fi (Solaris `nicstat` / IRIX):**
   - Detección automática cuando el tráfico supera el umbral crítico (>65% en Wi-Fi CSMA/CA o >90% en Ethernet). La tarjeta resalta con borde y badge ámbar/rojo de advertencia de contención en el medio físico.

5. **Modo "Mini-Desklet" Flotante (NeXTSTEP AppIcon / BeOS Replicant — Tecla `M` o `D`):**
   - La ventana se colapsa a una pequeña baldosa de 270x125 px, fija el estado *Always-on-Top* (`_NET_WM_STATE_ABOVE`) y presenta un sparkline de alta densidad con métricas instantáneas y LEDs, ideal para anclar en una esquina del monitor.

6. **Pausa y Exploración de Historial (*Time-Freeze & Crosshair* de IRIX PCP — Tecla `Espacio`):**
   - Pausa la animación gráfica. Al mover el mouse sobre el área de trazado, se despliega una línea vertical de mira (*crosshair*) con un tooltip que muestra la hora relativa (`-1m 24s`), la velocidad exacta en bits/s y el porcentaje de ocupación en ese segundo.

7. **Escala Logarítmica Opcional (BSD `bmon` / `systat` — Tecla `L`):**
   - Mapeo matemático $\log_{10}$ con marcas de red en 1 Kbps, 10 Kbps, 100 Kbps, 1 Mbps, 10 Mbps, 100 Mbps y 1 Gbps, permitiendo visualizar simultáneamente micro-tráfico (SSH, DNS, pings) junto a descargas masivas de 500 Mbps.

8. **Cajón de Procesos y Conexiones Top (Windows Resource Monitor `resmon` — Tecla `P`):**
   - Panel inferior desplegable que consulta las conexiones activas (`ss -tupn`) y lista los ejecutables, PIDs, puertos locales y destinos remotos que están transfiriendo datos en esa interfaz.

---

## Atajos de Teclado y Controles de Mouse

| Acción / Tecla | Función |
| :---: | :--- |
| **`Espacio`** | **Pausar / Descongelar el gráfico (*Time-Freeze*)** para explorar con el cursor de mira y tooltip |
| **`O`** | Alternar estilo de gráfico: **Clásico Pulse** $\leftrightarrow$ **Simétrico Opuesto (`wmnet`)** |
| **`L`** | Alternar tipo de escala del eje Y: **Lineal** $\leftrightarrow$ **Logarítmica ($\log_{10}$)** |
| **`M` / `D`** | Alternar modo **Mini-Desklet compacto** flotante (*Always-on-Top*) |
| **`P`** | Mostrar u ocultar el **cajón de procesos y sockets top** (`ss -tupn`) |
| **Doble Clic en un Gráfico** | Aislar **únicamente ese gráfico** achicando la ventana (o restaurar todas las interfaces) |
| **Clic Izquierdo en Eje Y** | Abrir el selector interactivo de escala del 100% |
| **Rueda del Mouse en Eje Y** | Subir / bajar instantáneamente entre escalas predefinidas |
| **Clic Derecho en Eje Y** | Ciclar rápidamente al siguiente preset de escala |
| **`U`** | Ciclar modos de escala del eje Y |
| **`H`** | Mostrar u ocultar la curva de ocupación total Half-Duplex ($\text{RX} + \text{TX}$) |
| **`T`** | Alternar tema: **Oscuro Moderno** $\leftrightarrow$ **Clásico Claro** |
| **`A`** | Mostrar todas las interfaces activas apiladas |
| **`I`** | Incluir u ocultar interfaces desconectadas (`DOWN`) |
| **`1` / `2` / `3` / `4`** | Ver únicamente la interfaz `#1` (`wlp3s0`), `#2`, `#3` o `#4` |
| **`Q` / `Esc`** | Cerrar el menú de escala si está abierto, o salir de la aplicación |

---

## Uso desde la Terminal

```bash
# Ejecutar en modo completo (con todos los chiches)
pulse-net
# o con el alias corto:
pnet

# Ejecutar en modo minimalista puro (sin chiches, estilo clásico)
pulse-net --minimal
pnet --minimal

# O directamente mediante el symlink multi-call incorporado:
pnet-min
# o:
pulse-net-minimal

# Iniciar en modo Mini-Desklet flotante
pnet --mini wlp3s0

# Iniciar con gráfico simétrico opuesto y escala logarítmica
pnet --opuesto --log wlp3s0

# Iniciar con el cajón de procesos abierto y escala fija ISP a 300 Mbps
pnet --isp 300 --proc wlp3s0
```

---

## Documentación Técnica Adicional

* [`docs/MULTI_OS_NETWORK_MONITORS.md`](file:///home/ciro/pulse-net/docs/MULTI_OS_NETWORK_MONITORS.md): **Monitores Gráficos de Red en Sistemas Operativos Clásicos y Modernos** (Solaris `kstat`/`nicstat`, BSD `wmnet`/`bmon`, NeXTSTEP/macOS AppIcons, OS/2 Warp `PULSE.EXE`, BeOS Replicants, SGI IRIX `pmchart`, Windows NT a 11 y las 12 ideas de ingeniería de `pulse-net`).
* [`docs/ARCHITECTURE.md`](file:///home/ciro/pulse-net/docs/ARCHITECTURE.md): Arquitectura interna del pipeline 2D puro en CPU (`tiny-skia` + `x11rb`) y transferencia franjeada X11.
* [`docs/NETWORK_MODEL.md`](file:///home/ciro/pulse-net/docs/NETWORK_MODEL.md): Modelo físico de red: Escala fija (`Unscaled`), Full-Duplex vs. Half-Duplex CSMA/CA y telemetría `nl80211`.
* [`docs/BENCHMARKS_AND_COMPARISON.md`](file:///home/ciro/pulse-net/docs/BENCHMARKS_AND_COMPARISON.md): Comparativa de consumo de memoria RAM y CPU frente a Sniffnet, Netdata, Grafana y scripts Python.
