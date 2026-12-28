# Modelo de Red: Escala Fija (`Unscaled`) y Half-Duplex vs. Full-Duplex

Este documento detalla cómo **`pulse-net`** (`pnet`, de la Suite Pulse) calcula el **100% de la escala fija** en función de la negociación física de cada interfaz y su modo de operación (**Half-Duplex** vs. **Full-Duplex**).

---

## 1. El Concepto de `MaxBytes` y `Unscaled`

En los sistemas tradicionales de monitoreo como MRTG, cada interfaz define dos directivas clave:
* `MaxBytes[iface]: N` — La capacidad máxima del vínculo expresada en Bytes por segundo ($\text{Bits/s} \div 8$).
* `Unscaled[iface]: dwmy` — Desactiva el auto-escalado vertical para que el tope superior del gráfico (`100%`) represente siempre el `100%` de `MaxBytes`.

### ¿Por qué es fundamental la escala fija?
En un gráfico con auto-escala dinámica, una transferencia de apenas `2 Mbps` ocupa casi toda la altura vertical de la ventana (alrededor del 87% con el margen de +15% de `pulse-net`), haciendo parecer que la red está cerca de saturarse cuando en realidad un enlace Wi-Fi de `520 Mbps` está al **0.38%** de su capacidad. Con escala fija (`Unscaled`), la altura visual del área verde (`RX`) y la línea azul (`TX`) refleja de un vistazo la **proporción real de uso del vínculo**.

---

## 2. Full-Duplex (Ethernet) vs. Half-Duplex (Wi-Fi 802.11)

### A. Enlaces Cableados Ethernet (`enp0s31f6`) — Full-Duplex
En Ethernet conmutado (`Full-Duplex` según `/sys/class/net/<iface>/duplex`):
* Existen pares/canales independientes para transmitir (`TX`) y recibir (`RX`) al mismo instante sin colisión.
* Si el enlace negocia **`100 Mbps Full-Duplex`** (o **`1000 Mbps Full-Duplex`**):
  * Capacidad máxima de **RX** $= 100\text{ Mbps}$ (o $1000\text{ Mbps}$, respectivamente; $100\%$).
  * Capacidad máxima de **TX** $= 100\text{ Mbps}$ (o $1000\text{ Mbps}$, respectivamente; $100\%$).
  * Ambas curvas pueden llegar simultáneamente al $100\%$ sin restarse tiempo de canal entre sí.

### B. Enlaces Inalámbricos Wi-Fi (`wlp3s0`) — Half-Duplex (CSMA/CA)
En Wi-Fi IEEE 802.11 (`802.11ac / Wi-Fi 5` o `802.11ax / Wi-Fi 6`), el medio físico es un único canal de radiofrecuencia compartido (por ejemplo, `5180 MHz`, ancho de `80 MHz`):
* La radio opera en **Half-Duplex (TDD / CSMA/CA)**: cuando la placa transmite (`TX`), no puede recibir (`RX`) en el mismo canal, y viceversa.
* Como aproximación de primer orden de la ocupación conjunta del canal (sin medir tiempo de aire real a nivel de radio: no contabiliza retransmisiones, *backoff*, tráfico de otras estaciones ni la ponderación asimétrica $\frac{\text{RX}}{\text{RX}_{\text{PHY}}} + \frac{\text{TX}}{\text{TX}_{\text{PHY}}}$ cuando las tasas RX/TX difieren), `pulse-net` calcula:
  $$\text{Ocupación Agregada Aproximada (\%)} = \frac{\text{RX}_{\text{bps}} + \text{TX}_{\text{bps}}}{\text{Capacidad}_{\text{bps}}} \times 100\%$$
* Por eso `pulse-net` incluye en las interfaces de medio compartido (Wi-Fi 802.11, túneles sobre Wi-Fi y Ethernet cableada en Half-Duplex) una tercera métrica y curva punteada amarilla (naranja en el tema claro) (`Canal RX+TX`) —visible en el estilo Clásico— que grafica la suma de subida más bajada contra el 100% del vínculo.

---

## 3. Lectura del Bitrate PHY Negociado en Wi-Fi (`nl80211`)

En Linux, leer `/sys/class/net/<iface>/speed` en interfaces inalámbricas falla con `EINVAL` (`Invalid argument`), porque el bitrate físico (`PHY rate`) varía dinámicamente según la modulación (`MCS`), el ancho de canal (`20/40/80/160 MHz`), el intervalo de guarda (`GI`) y la cantidad de flujos espaciales MIMO (`NSS`).

`pulse-net` busca `iw` primero en el `PATH` (con fallback a `/usr/sbin/iw` y `/sbin/iw`), ejecuta `iw dev <iface> link` en segundo plano y extrae:
* `tx bitrate`: Refleja la negociación activa de tramas de datos (ej. `520.0 MBit/s VHT-MCS 5 80MHz short GI VHT-NSS 2` o `390.0 MBit/s VHT-MCS 4 80MHz short GI VHT-NSS 2`).
* `rx bitrate`: Cuando la interfaz no está recibiendo ráfagas A-MPDU de alta velocidad en ese instante, `nl80211` puede reportar la tasa de la última trama recibida (incluyendo tasas básicas *legacy* de control/beacon o tasas de datos de menor MCS/NSS). Por ello, la capacidad nominal del canal compartido se toma como $\max(\text{TX}_{\text{PHY}}, \text{RX}_{\text{PHY}})$.
* Si `iw` no está instalado o falla, `pulse-net` limpia la telemetría Wi-Fi anterior y usa **100 Mbps** como fallback por defecto (desactivando la alerta de saturación); si `iw` responde conectado pero sin líneas de bitrate, conserva el SSID/señal reportados y descarta únicamente las velocidades PHY (volviendo al fallback de **100 Mbps**).

---

## 4. Modos y Presets de Escala en `pulse-net` (Tecla `U` o Clic en Eje Y)

Con la tecla **`U`** (o con la rueda / clic derecho sobre el eje Y) se ciclan **10 presets de escala**, y haciendo clic izquierdo en el eje Y también se puede ingresar cualquier valor manual ($0.1$ a $10\,000\,000\text{ Mbps}$) por teclado:

1. **`FIJA 100% PHY (Vínculo)` *(Por defecto)*:**
   * $\text{Techo } 100\% = \max(\text{Bitrate PHY negociado}, 1\text{ Mbps})$ (ej. `520 Mbps` en Wi-Fi o `1000 Mbps` en Ethernet).
2. **`FIJA 100% Goodput est. (65% PHY)`:**
   * En 802.11, debido a los espacios inter-trama (`SIFS`/`DIFS`), preámbulos físicos, contención de canal y tramas `ACK` de capa MAC, el rendimiento útil máximo (*goodput* TCP/IP) suele situarse por debajo del bitrate PHY bruto. Este modo aplica una **estimación fija del $65\%$ del PHY** con un piso mínimo de `1 Mbps` ($\max(0.65 \times \text{PHY}, 1\text{ Mbps})$, por ejemplo $\approx 338\text{ Mbps}$ sobre un PHY de $520\text{ Mbps}$, o `1 Mbps` si el PHY fuera `1 Mbps`); no mide el goodput efectivo real de la red, sino que ofrece un techo de referencia heurístico para Wi-Fi.
3. **7 Presets Fijos de Ancho de Banda ISP (`50`, `100`, `200`, `300`, `500`, `600` y `1000 Mbps`):**
   * Fijan el $100\%$ del eje Y al plan contratado al proveedor (también seleccionable al arrancar con `--isp <MBPS>` o escribiendo un número arbitrario en el menú del eje Y).
4. **`AUTO-ESCALA (Zoom)`:**
   * Ajusta el tope del eje Y al pico máximo de los últimos 5 minutos ($+15\%$ de margen), con un **piso mínimo de `100 Kbps`** (`115 Kbps` efectivos tras aplicar el margen del $+15\%$) para evitar saltos extremos con tráfico nulo o mínimo. En muestras de medio compartido (**Wi-Fi**, **Ethernet half-duplex** o túneles que heredan ese medio), el pico se calcula sobre la suma $\text{RX} + \text{TX}$ (incluso en estilo `wmnet`, donde esa curva agregada no se dibuja); en muestras Full-Duplex se toma $\max(\text{RX}, \text{TX})$.

> **Nota sobre la alerta de saturación:** La alerta visual (`>=65%` en Wi-Fi o `>=90%` en Ethernet) se evalúa siempre contra la **capacidad negociada (PHY)** del enlace físico, no contra la escala ISP seleccionada, y **no se dispara si la velocidad del enlace es desconocida** (cuando se usa el fallback de `100 Mbps`). Los promedios mostrados (`Prom`) se calculan ponderados por la duración real de cada intervalo ($\frac{\sum v_i \Delta t_i}{\sum \Delta t_i}$).

---

## 5. Interfaces Virtuales y Túneles (`sysfs`)

Una interfaz se clasifica como **Wi-Fi** si posee `/sys/class/net/<iface>/wireless` o `/sys/class/net/<iface>/phy80211`, o bien si tiene dispositivo físico (`/sys/class/net/<iface>/device`) y su nombre comienza con `wl` sin contener `.` ni `@` (de modo que las VLANs sobre Wi-Fi como `wlp3s0.10` no se confundan con la radio física).

Toda interfaz no inalámbrica que no posee un dispositivo de hardware en `/sys/class/net/<iface>/device` (o que cuenta con `/sys/class/net/<iface>/tun_flags`, o coincide con los prefijos `tailscale*`, `tun*`, `wg*`) se clasifica como **Túnel / Virtual** (las interfaces `lo`, `veth*`, `br-*` y `docker*` se excluyen siempre):
* En dispositivos **TUN/TAP** (detectados mediante `/sys/class/net/<iface>/tun_flags`), `pulse-net` ignora el valor sintético de `/sys/class/net/<iface>/speed` (por ejemplo, `tun0` en OpenVPN suele informar `10000 Mbps` o `10 Mbps`, mientras que `tailscale0` informa `-1`) y aplica una heurística para heredar la velocidad **y el modo dúplex**: prioriza la interfaz de la ruta por defecto (`0.0.0.0/0` en `/proc/net/route` o `::/0` en `/proc/net/ipv6_route`, siguiendo la cadena de padres en `sysfs` si la ruta sale por un bridge/bond/VLAN y descartando túneles, sin consultar rutas por política ni endpoints remotos). Si esa ruta por defecto apunta a una interfaz física activa cuya velocidad es desconocida (por ejemplo, Wi-Fi sin `iw` o todavía pendiente), `pulse-net` **no** cae a otra placa más rápida: deja el túnel en fallback desconocido de `100 Mbps` (sin alerta de saturación) y hereda únicamente el dúplex de esa ruta física. Solo si no hay ninguna ruta por defecto física utilizable (por ejemplo, una interfaz PPPoE `ppp0` sin relación padre-hijo en `sysfs`), cae a la interfaz física activa más rápida con velocidad conocida. Si el enlace elegido es Wi-Fi, el túnel hereda el techo Goodput estimado al `65%` y la saturación `>=65%` sobre `RX + TX`; si es Ethernet Half-Duplex, hereda la evaluación `RX + TX >= 90%` (si no hay ningún enlace físico con velocidad conocida, cae al fallback de `100 Mbps` sin alerta de saturación).
* En el resto de interfaces virtuales (como `bond*`, `br*` o `vlan*`), si `/sys/class/net/<iface>/speed` reporta una velocidad válida (`> 0`) **y ninguno de sus puertos/ancestros inferiores** (`lower_*` o `brif/*`, recorridos recursivamente hasta una profundidad máxima de 8 niveles) es un dispositivo TUN/TAP o `veth` (ej. `virbr0` con `vnet0`, `lxdbr0`/`podman0` con `veth*`, o una VLAN `br0.10` sobre un bridge con TAP, ya que el kernel propaga la velocidad sintética de `10000 Mbps`), `pulse-net` utiliza esa velocidad propia (conservando el dúplex heredado del ancestro físico si tiene cadena de padres); si no, cuando tiene interfaces inferiores verificadas (resueltas vía `/sys/class/net/<iface>/lower_*` hasta 8 niveles —soportando múltiples miembros en bridges y bonds eligiendo el enlace activo más rápido con velocidad conocida— o `rsplit_once('.')` comprobando que no sea TUN/TAP y que el padre exista, ej. `wlp3s0.10.20` → `wlp3s0.10` → `wlp3s0`, o `bond0.10` → `bond0`), hereda la velocidad del ancestro conocido más cercano y el dúplex del ancestro físico (quedando en fallback desconocido de `100 Mbps` sin alerta si ningún ancestro conoce su velocidad), y solo si no tiene padre aplica la misma heurística de ruta por defecto / vínculo físico más rápido. En interfaces Ethernet físicas, si `speed` deja de ser válido (p. ej. cable desconectado), el techo vuelve al fallback de `100 Mbps` (con alerta de saturación desactivada y etiqueta `(sin PHY, fallback)`).

---

## 6. Diferencias del Modelo en Windows (IP Helper API y WLAN API)

En Windows ([`src/collector_win.rs`](../src/collector_win.rs)) la adquisición utiliza APIs nativas del sistema sin subprocesos externos:
* **Contadores y velocidad física:** `GetIfTable2` (`MIB_IF_ROW2`) aporta contadores de 64 bits (`InOctets`/`OutOctets` y paquetes) y velocidad de enlace (`TransmitLinkSpeed` / `ReceiveLinkSpeed`). Como `MIB_IF_ROW2` no expone el modo dúplex cableado, los enlaces Ethernet físicos activos se clasifican como `Full-Duplex`.
* **Telemetría Wi-Fi:** `WlanQueryInterface` (`wlan_intf_opcode_current_connection`) en segundo plano consulta SSID, tasa PHY TX/RX (`ulTxRate` / `ulRxRate` en Kbps) y `wlanSignalQuality` (0–100%), a partir de la cual se estima la señal en dBm mediante `calidad / 2 - 100`. Si la radio está desconectada o la consulta falla, se limpia la telemetría previa y se vuelve al fallback de `100 Mbps` (`speed_known = false`).
* **Túneles y ruta por defecto:** Los adaptadores virtuales/túnel (Wintun/Tailscale/WireGuard/TAP) ignoran su velocidad sintética y heredan velocidad, modo dúplex y reglas Wi-Fi Goodput de la placa física con menor **métrica efectiva** (`MIB_IPFORWARD_ROW2.Metric + MIB_IPINTERFACE_ROW.Metric` vía `GetIpForwardTable2` + `GetIpInterfaceTable`), propagando también las correcciones históricas de WLAN a las muestras en `requested_at`.
* **Procesos y sockets:** `GetExtendedTcpTable` / `GetExtendedUdpTable` + `GetAdaptersAddresses` + `QueryFullProcessImageNameW` en hilo separado (sin métrica de cola `queue_bytes`, que IP Helper no expone).
