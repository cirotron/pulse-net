# Modelo de Red: Escala Fija (`Unscaled`) y Half-Duplex vs. Full-Duplex

Este documento detalla cómo **`pulse-net`** (`pnet`, de la Suite Pulse) calcula el **100% de la escala fija** en función de la negociación física de cada interfaz y su modo de operación (**Half-Duplex** vs. **Full-Duplex**).

---

## 1. El Concepto de `MaxBytes` y `Unscaled`

En los sistemas tradicionales de monitoreo como MRTG, cada interfaz define dos directivas clave:
* `MaxBytes[iface]: N` — La capacidad máxima del vínculo expresada en Bytes por segundo ($\text{Bits/s} \div 8$).
* `Unscaled[iface]: dwmy` — Desactiva el auto-escalado vertical para que el tope superior del gráfico (`100%`) represente siempre el `100%` de `MaxBytes`.

### ¿Por qué es fundamental la escala fija?
En un gráfico con auto-escala dinámica, una transferencia de apenas `2 Mbps` ocupa toda la altura vertical de la ventana, haciendo parecer que la red está saturada al 100% cuando en realidad un enlace Wi-Fi de `520 Mbps` está al **0.38%** de su capacidad. Con escala fija (`Unscaled`), la altura visual del área verde (`RX`) y la línea azul (`TX`) refleja de un vistazo la **proporción real de uso del vínculo**.

---

## 2. Full-Duplex (Ethernet) vs. Half-Duplex (Wi-Fi 802.11)

### A. Enlaces Cableados Ethernet (`enp0s31f6`) — Full-Duplex
En Ethernet conmutado (`Full-Duplex` según `/sys/class/net/<iface>/duplex`):
* Existen pares/canales independientes para transmitir (`TX`) y recibir (`RX`) al mismo instante sin colisión.
* Si el enlace negocia **`100 Mbps Full-Duplex`** (o `1000 Mbps Full-Duplex`):
  * Capacidad máxima de **RX** $= 100\text{ Mbps}$ ($100\%$).
  * Capacidad máxima de **TX** $= 100\text{ Mbps}$ ($100\%$).
  * Ambas curvas pueden llegar simultáneamente al $100\%$ sin restarse tiempo de canal entre sí.

### B. Enlaces Inalámbricos Wi-Fi (`wlp3s0`) — Half-Duplex (CSMA/CA)
En Wi-Fi IEEE 802.11 (`802.11ac / Wi-Fi 5` o `802.11ax / Wi-Fi 6`), el medio físico es un único canal de radiofrecuencia compartido (por ejemplo, `5180 MHz`, ancho de `80 MHz`):
* La radio opera en **Half-Duplex (TDD / CSMA/CA)**: cuando la placa transmite (`TX`), no puede recibir (`RX`) en el mismo canal, y viceversa.
* Por lo tanto, el tiempo de aire (*airtime*) consumido es la **suma de ambas direcciones**:
  $$\text{Ocupación Total del Canal (\%)} = \frac{\text{RX}_{\text{bps}} + \text{TX}_{\text{bps}}}{\text{Capacidad}_{\text{bps}}} \times 100\%$$
* Por eso `pulse-net` incluye en las interfaces de medio compartido (Wi-Fi 802.11 y Ethernet cableada en Half-Duplex) una tercera métrica y curva punteada amarilla (`Canal RX+TX`) —visible en el estilo Clásico— que grafica la suma real de subida más bajada contra el 100% del vínculo.

---

## 3. Lectura del Bitrate PHY Negociado en Wi-Fi (`nl80211`)

En Linux, leer `/sys/class/net/<iface>/speed` en interfaces inalámbricas falla con `EINVAL` (`Invalid argument`), porque el bitrate físico (`PHY rate`) varía dinámicamente según la modulación (`MCS`), el ancho de canal (`20/40/80/160 MHz`), el intervalo de guarda (`GI`) y la cantidad de flujos espaciales MIMO (`NSS`).

`pulse-net` busca `iw` primero en el `PATH` (con fallback a `/usr/sbin/iw` y `/sbin/iw`), ejecuta `iw dev <iface> link` y extrae:
* `tx bitrate`: Refleja la negociación activa de tramas de datos (ej. `520.0 MBit/s VHT-MCS 5 80MHz short GI VHT-NSS 2` o `390.0 MBit/s VHT-MCS 4 80MHz short GI VHT-NSS 2`).
* `rx bitrate`: Cuando la interfaz no está recibiendo ráfagas A-MPDU de alta velocidad en ese instante, `nl80211` suele reportar el bitrate de la última trama de control/beacon recibida (que se transmite en `VHT-NSS 1` a menor velocidad). Por ello, la capacidad nominal del canal compartido se toma como $\max(\text{TX}_{\text{PHY}}, \text{RX}_{\text{PHY}})$.
* Si `iw` no está instalado o no devuelve líneas de bitrate, `pulse-net` asume **100 Mbps** por defecto (o conserva el último bitrate válido conocido).

---

## 4. Modos y Presets de Escala en `pulse-net` (Tecla `U` o Clic en Eje Y)

Con la tecla **`U`** (o con la rueda / clic derecho sobre el eje Y) se ciclan **10 presets de escala**, y haciendo clic izquierdo en el eje Y también se puede ingresar cualquier valor manual ($\ge 0.1\text{ Mbps}$) por teclado:

1. **`FIJA 100% PHY (Vínculo)` *(Por defecto)*:**
   * $\text{Techo } 100\% = \text{Bitrate PHY negociado}$ (ej. `520 Mbps` en Wi-Fi o `1000 Mbps` en Ethernet).
2. **`FIJA 100% Goodput (65% PHY)`:**
   * En 802.11, debido a los espacios inter-trama (`SIFS`/`DIFS`), preámbulos físicos, contención de canal y tramas `ACK` de capa MAC, el rendimiento útil máximo (*goodput* TCP/IP) ronda el **$65\%$ del bitrate PHY bruto** (por ejemplo, $\approx 338\text{ Mbps}$ sobre un PHY de $520\text{ Mbps}$). Este modo fija el $100\%$ del gráfico a ese techo alcanzable.
3. **7 Presets Fijos de Ancho de Banda ISP (`50`, `100`, `200`, `300`, `500`, `600` y `1000 Mbps`):**
   * Fijan el $100\%$ del eje Y al plan contratado al proveedor (también seleccionable al arrancar con `--isp <MBPS>` o escribiendo un número arbitrario en el menú del eje Y).
4. **`AUTO-ESCALA (Zoom)`:**
   * Ajusta el tope del eje Y al pico máximo de los últimos 5 minutos ($+15\%$ de margen) para inspeccionar tráfico pequeño con lupa.

> **Nota sobre la alerta de saturación:** La alerta visual (`>65%` en Wi-Fi o `>90%` en Ethernet) se evalúa siempre contra la **capacidad negociada (PHY)** del enlace físico, no contra la escala ISP seleccionada.

---

## 5. Interfaces Virtuales y Túneles (`sysfs`)

Toda interfaz no inalámbrica que no posee un dispositivo de hardware en `/sys/class/net/<iface>/device` (o que coincide con los prefijos `tailscale*`, `tun*`, `wg*`) se clasifica como **Túnel / Virtual**:
* Si `/sys/class/net/<iface>/speed` reporta una velocidad válida (`> 0`, como en bonds, VLANs o `veth` de contenedores), `pulse-net` utiliza esa velocidad propia.
* Si no reporta velocidad propia (por ejemplo `tailscale0` o túneles WireGuard, que devuelven `-1` o error), hereda automáticamente la velocidad del vínculo físico activo más rápido (o `100 Mbps` si no hay ninguno).
