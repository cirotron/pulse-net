# Monitores Gráficos de Red en Sistemas Operativos Clásicos y Modernos (Solaris, BSD/X11, macOS/NeXTSTEP, OS/2 Warp, BeOS, IRIX, Windows NT a 11 y MRTG)

Este documento analiza la arquitectura interna de recolección de métricas de red, el cálculo de saturación física de enlaces y el diseño visual de los monitores de interfaces de red históricos y modernos en **Sun Solaris (`nicstat`/`kstat`)**, **BSD/X11 (`wmnet`/`iftop`)**, **NeXTSTEP y macOS (`AppIcon`/`Activity Monitor`/`if_data64`)**, **IBM OS/2 Warp (NDIS y el linaje visual de `PULSE.EXE`)**, **BeOS / Haiku (BONE / Replicants)**, **Silicon Graphics IRIX (`pmchart`/PCP)**, **Windows (de los íconos de bandeja de Windows 95/NT a `resmon` en Win7 y Task Manager en Win11)** y el estándar visual de **MRTG (Tobi Oetiker)**, documentando las **12 ideas de ingeniería** adoptadas en **Pulse-Net** (`pulse-net` / `pnet`), miembro de la **Suite Pulse**.

---

## Parte I: La Fundación Visual: MRTG (Tobi Oetiker) y BSD/X11 (`wmnet`, `iftop`)

### 1. El Estándar Histórico de MRTG (Multi Router Traffic Grapher, 1995)

Creado por **Tobias Oetiker** y Dave Rand en 1995 para supervisar enlaces de telecomunicaciones universitarios mediante SNMP, **MRTG** definió la gramática visual universal del monitoreo de tráfico de red:

```mermaid
flowchart LR
    A["Muestra t-1"] -->|growright: desplazamiento izquierda| B["Gráfico MRTG"]
    C["Tráfico Entrante (In / RX)"] -->|Área Verde Rellena #00cc00| B
    D["Tráfico Saliente (Out / TX)"] -->|Línea Azul #0000ff| B
    E["Directiva Unscaled: dwmy"] -->|Tope Fijo = MaxBytes| B
    B --> F["Tabla Resumen: Máx / Prom / Actual"]
```

#### 1.1. La Filosofía de la Escala Fija (`Unscaled` vs. Auto-escala)
MRTG introdujo la directiva crítica `Unscaled: dwmy` (day, week, month, year) basada en un principio de ingeniería fundamental:
* **El problema de la auto-escala dinámica:** Si un monitor auto-escala el eje vertical al valor más alto de la ventana visible, un tráfico insignificante de `1.5 Mbps` ocupa el 100% de la altura de la ventana. Para el operador humano, una gráfica completamente llena da la falsa alarma visual de congestión total, cuando en realidad sobre un enlace de `500 Mbps` se está usando apenas el `0.3%`.
* **La solución `Unscaled`:** El tope superior del gráfico ($100\%$) se fija permanentemente a la capacidad máxima física o contratada del enlace (`MaxBytes`). La altura visual de las curvas representa directamente la **proporción real de saturación del medio**.

#### 1.2. El Código de Colores Universal
* **Verde (`#00cc00` por defecto en MRTG; `#00eb0c` en ejemplos del manual) en Área Sólida:** Tráfico de entrada (*Inbound / RX*). Representa el consumo de bajada, típicamente la mayor carga en entornos de usuario final.
* **Azul (`#0000ff` por defecto en MRTG; `#1000ff` en ejemplos del manual) en Línea de Contorno (o silueta sólida):** Tráfico de salida (*Outbound / TX*). Permite ver con claridad la subida superpuesta sobre el área verde sin oscurecerla.
* **Tabla `Máx / Prom / Actual`:** Ubicada al pie del gráfico, desglosando métricas en bits por segundo o bytes por segundo para evaluar picos transitorios frente a la media sostenida.

---

### 2. BSD / X11: Gráfico Simétrico Opuesto (`wmnet`) y Escala Logarítmica (`iftop`)

#### 2.1. El Gráfico Simétrico Opuesto de `wmnet` (Window Maker DockApp)
Creado originalmente por **Jesse B. Off** (inspirado en la utilidad de LEDs de teclado `tleds`) para la bandeja de aplicaciones (*dock*) del gestor de ventanas Window Maker en Linux y BSD, **`wmnet`** resolvió el problema del solapamiento visual en una baldosa cuadrada diminuta ($56 \times 56$ píxeles):
* En lugar de graficar RX y TX partiendo del mismo suelo inferior ($Y = 0$), `wmnet` invirtió los ejes:
  * **RX (Bajada):** Crece desde el **techo** de la ventana hacia abajo.
  * **TX (Subida):** Crece desde el **suelo** de la ventana hacia arriba.
* **Ventaja diagnóstica:** Ambas curvas se encuentran en el centro horizontal sin solaparse jamás. En enlaces asimétricos modernos (como conexiones de fibra óptica o cablemódem donde la bajada supera por mucho a la subida, o en ráfagas Wi-Fi), el operador reconoce instantáneamente si la saturación es en la recepción, en la transmisión o bidireccional.

#### 2.2. Escala Logarítmica $\log_{10}$ (estilo `iftop`)
En el ecosistema Unix/Linux/BSD, herramientas como **`iftop`** (cuya barra superior de ancho de banda arranca en escala lineal y permite alternar a escala logarítmica con **`L` mayúscula** / `Shift+L`, reservando `l` minúscula para filtrar la pantalla) abordaron la enorme disparidad de órdenes de magnitud en el tráfico de paquetes:
* En una escala lineal convencional de $500\text{ Mbps}$, un flujo interactivo de SSH ($12\text{ Kbps}$), consultas DNS ($2\text{ Kbps}$) o paquetes de control TCP ACK ($40\text{ Kbps}$) ocupan una fracción de píxel, volviéndose completamente invisibles.
* En **`pulse-net`**, la escala logarítmica toma **1 Kbps** ($\log_{10}(1000) = 3$) como piso del gráfico y mapea el eje Y mediante:
  $$r(v) = \operatorname{clamp}_{[0,1]}\!\left(\frac{\log_{10}(v) - 3}{\log_{10}(\max(10^4, \text{MaxSpeed})) - 3}\right), \quad v > 1000\text{ bps}$$
  con marcas en potencias de 10 de **1 Kbps a 1 Gbps** en estilo clásico (y **10 Kbps, 1 Mbps y 100 Mbps** por mitad en estilo `wmnet` cuando hay suficiente margen vertical sin pisar la línea central del 100%, por lo que `100 Mbps` aparece por encima de ~1,48 Gbps en altura estándar), permitiendo vigilar simultáneamente micro-tráfico de baja latencia junto a descargas pesadas.

---

## Parte II: Sun Solaris: `kstat`, DLPI y la Revolución de `nicstat` (Brendan Gregg)

### 3. El Subsistema de Kernel `kstat` y la Capa DLPI en Solaris

En SunOS 5.x / Solaris 8, 9 y 10 (así como en OpenSolaris e Illumos), la supervisión de red no dependía de parsear texto de `/proc`. El kernel mantenía estructuras atómicas binarias en memoria mapeadas por la librería `libkstat`:

```c
kstat_ctl_t *kc = kstat_open();
// En Solaris 8-10 el módulo es el nombre del driver (en OpenSolaris / Solaris 11 GLDv3: "link")
kstat_t *ksp = kstat_lookup(kc, "e1000g", 0, "e1000g0");
kstat_read(kc, ksp, NULL);
```

Cada interfaz física (controladores `hme`, `qfe`, `bge`, `e1000g`, `ixgbe`) exponía una estructura `kstat_t` con marca de tiempo `ks_snaptime` de resolución en nanosegundos (`hrtime_t`) y acumuladores enteros de 64 y 32 bits:
* `rbytes64` y `obytes64`: Octetos recibidos y transmitidos, respectivamente.
* `ipackets64` y `opackets64`: Paquetes recibidos y transmitidos, respectivamente.
* `ierrors` y `oerrors`: Errores de checksum, desbordes de anillo FIFO y pérdidas físicas.
* `collisions`: Colisiones en medios compartidos Half-Duplex (CSMA/CD).
* `norcvbuf` y `noxmtbuf`: Agotamiento de buffers de descriptores DMA.
* `ifspeed`: Velocidad negociada del vínculo físico (en bits/segundo, exportada por el driver tras la auto-negociación Ethernet MII/PHY).

---

### 4. `nicstat`: La Definición Matemática de Utilización y Saturación de Red

Creado originalmente por **Brendan Gregg** en Sun Microsystems (circa 2005, primero en Perl y luego en C) y portado posteriormente a Linux por **Tim Cook**, **`nicstat`** resolvió el error conceptual común de asumir que la utilización de red se calcula igual en cualquier interfaz.

#### 4.1. El Modelo Físico Full-Duplex (Ethernet Conmutado)
En un enlace Ethernet conmutado en modo full-duplex (con pares dedicados TX/RX en 100BASE-TX, o los cuatro pares trenzados transmitiendo y recibiendo simultáneamente mediante cancelación de eco híbrida en 1000BASE-T Gigabit):
* Transmitir a $1000\text{ Mbps}$ no degrada en absoluto la capacidad de recibir a $1000\text{ Mbps}$ simultáneamente.
* Por lo tanto, la utilización máxima del canal físico no es la suma, sino el **mayor de los dos canales**:
  $$\text{Util}_{\text{FullDuplex}} (\%) = \frac{\max(\text{RX}_{\text{bps}}, \text{TX}_{\text{bps}})}{\text{LinkSpeed}_{\text{bps}}} \times 100$$

#### 4.2. El Modelo Físico Half-Duplex (Wi-Fi 802.11 y Ethernet Coaxial Clásico)
En radiofrecuencia inalámbrica (Wi-Fi 802.11a/b/g/n/ac/ax) o en Ethernet coaxial/hub clásico (10BASE2):
* El medio físico es un único canal compartido: cuando la placa transmite, no puede recibir en el mismo canal (Wi-Fi 802.11 coordina el acceso con **CSMA/CA**, mientras que Ethernet coaxial Half-Duplex usaba **CSMA/CD**).
* Como aproximación de primer orden de la ocupación conjunta del canal (sin medir tiempo de aire real ni retransmisiones/backoff), `pulse-net` suma ambas direcciones:
  $$\text{Util}_{\text{HalfDuplex}} (\%) \approx \frac{\text{RX}_{\text{bps}} + \text{TX}_{\text{bps}}}{\text{NominalBitrate}_{\text{bps}}} \times 100$$

#### 4.3. Saturación en `nicstat` (`Sat`) y Heurística de Goodput en Wi-Fi (~65% PHY)
En `nicstat` (y en el *USE Method* de Brendan Gregg), la columna de **saturación (`Sat`)** no se basa en un porcentaje fijo de ancho de banda sino en **contadores directos de congestión del driver y del medio** (como `nocanput`, `norcvbuf`, `defer`, colisiones o descartes de paquetes).

En **`pulse-net`**, como complemento visual en tiempo real sobre enlaces Wi-Fi IEEE 802.11, aplicamos además una **heurística práctica de *goodput* estimado (~65% del bitrate PHY)**: en 802.11 es físicamente imposible alcanzar el 100% del PHY nominal en tráfico TCP/IP debido a:
1. Tiempos de guarda y espaciado inter-trama (`SIFS`, `DIFS`, `EIFS`).
2. Ventanas de contención exponencial y ranuras de backoff (*Backoff Slots*).
3. Confirmaciones de nivel de enlace (tramas de control `ACK`).
4. Preámbulos de sincronización física de modulación PLCP.

Por esa razón de ingeniería 802.11 (y no por un umbral definido por `nicstat`), `pulse-net` dispara una alerta visual cuando $\text{RX} + \text{TX} \ge 65\%$ del PHY rate en Wi-Fi Half-Duplex (o cuando $\max(\text{RX}, \text{TX}) \ge 90\%$ del vínculo en Ethernet Full-Duplex, y $\text{RX} + \text{TX} \ge 90\%$ en Ethernet Half-Duplex).

---

## Parte III: NeXTSTEP y macOS: AppIcons y la API `if_data64`

### 5. El Concepto de AppIcon Activo en NeXTSTEP

En el sistema operativo **NeXTSTEP** (y emulado en el gestor de ventanas libre **Window Maker** del proyecto GNU):
* Toda aplicación en ejecución disponía de un icono de dock llamado **AppIcon** ($48 \times 48$ o $64 \times 64$ píxeles).
* La arquitectura de NeXTSTEP permitía que el propio proceso dibujara dinámicamente sobre la ventana de su AppIcon sin necesidad de mantener la ventana principal abierta en pantalla.
* En **`pulse-net`**, nuestro modo compacto **"Mini-Desklet"** ($270 \times 125$ px flotante con sparkline, LEDs y cifras actuales) se inspira directamente en esa filosofía de los AppIcons activos de NeXTSTEP y los dockapps de Window Maker.

---

### 6. Arquitectura de Red en macOS: `sysctl` (`NET_RT_IFLIST2`) y `Activity Monitor`

En Mac OS X / macOS, la recolección de estadísticas de bajo nivel no lee archivos de texto, sino la interfaz MIB del kernel BSD mediante `sysctl`:

```c
int mib[] = { CTL_NET, PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0 };
size_t len = 0;
sysctl(mib, 6, NULL, &len, NULL, 0);          // 1) Consulta el tamaño requerido
char *buf = malloc(len);
sysctl(mib, 6, buf, &len, NULL, 0);           // 2) Obtiene la lista de registros
for (char *p = buf; p < buf + len; ) {
    struct if_msghdr2 *ifm = (struct if_msghdr2 *)p;
    if (ifm->ifm_type == RTM_IFINFO2) {
        struct if_data64 *ifd = &ifm->ifm_data;
        uint64_t ibytes = ifd->ifi_ibytes;
        uint64_t obytes = ifd->ifi_obytes;
        uint64_t baudrate = ifd->ifi_baudrate;
    }
    p += ifm->ifm_msglen;
}
free(buf);
```

#### 6.1. Retención de Pico (*Peak Hold & Decay*) — Decisión de Diseño en `pulse-net`
Si bien `Activity Monitor` de macOS no implementa un *peak hold* de 3 segundos en su pestaña de red (se limita a refrescar el gráfico cada 1–5 s), los vúmetros clásicos de audio y monitores de barras estilo NeXTSTEP/OS X `CPU Monitor` popularizaron el marcador de **retención de pico con caída suave**:
* En **`pulse-net`** adoptamos esa técnica con un temporizador propio de **3 segundos**: cuando el promedio entre muestras (1 Hz) alcanza un pico, la línea marcadora sube al máximo, se retiene 3 segundos para no pasar desapercibida y luego decae suavemente (`* 0.90` por segundo) hasta acoplarse con la tasa actual.

---

## Parte IV: IBM OS/2 Warp: NDIS y el Linaje Visual de `PULSE.EXE`

### 7. La Arquitectura de Red en OS/2 Warp (Warp 3, Warp 4 y Warp Server)

En OS/2 Warp, la arquitectura de red combinaba el stack TCP/IP de 32 bits de IBM con controladores **NDIS** (*Network Driver Interface Specification*, estándar co-desarrollado por **3Com y Microsoft** en 1989 y adoptado también por IBM en OS/2):
* Los controladores NDIS MAC mantenían estadísticas operativas en memoria accesibles mediante llamadas de control de E/S (`DosDevIOCtl`) o la interfaz de sockets TCP/IP de OS/2 (`SIOSTATIF` con `struct ifmib`).
* En cuanto al nombre de nuestra familia (**Suite Pulse**), rinde homenaje al clásico **`PULSE.EXE`** de OS/2 (`\OS2\APPS\PULSE.EXE`, junto con `Pulse` de BeOS): **`PULSE.EXE` era exclusivamente un monitor gráfico de uso de CPU** en Presentation Manager, valorado por su huella mínima y actualización en tiempo real.
* Los **LEDs de tráfico RX/TX** incorporados en `pulse-net` no provienen de `PULSE.EXE`, sino de los indicadores físicos de actividad de las placas de red/módems y de los íconos parpadeantes de bandeja de Windows 95/98 (y utilidades X11 como `tleds`/`wmnet`).

---

## Parte V: BeOS y Haiku: BONE, `BNetworkRoster` y Replicants de Escritorio

### 8. La Arquitectura Orientada a Medios de BeOS / Haiku y sus Replicants

**BeOS** (creado por Jean-Louis Gassée en Be Inc.) y su sucesor de código abierto **Haiku** fueron diseñados para multiprocesamiento simétrico y baja latencia:
* En BeOS, el stack de red evolucionó hacia **BONE** (*BeOS Networking Environment*); posteriormente **Haiku** incorporó la API de alto nivel `BNetworkRoster` en su *NetworkKit* (`libbnetapi.so`) para enumerar y consultar interfaces de red.
* **Replicants (`BShelf` / `BView` / `BArchivable`):** Una característica emblemática de la GUI de BeOS y Haiku es que cualquier componente visual derivado de `BView` que implemente la interfaz **`BArchivable`** (`Archive()` / `Instantiate()`) puede arrastrarse desde su ventana directamente sobre el escritorio (*Tracker*) o la barra de tareas (*Deskbar*).
* Esto permitía dejar un monitor flotando de forma autónoma sobre el escritorio como un widget permanente sin marco de ventana tradicional.

---

## Parte VI: Silicon Graphics IRIX: Performance Co-Pilot (PCP) y `pmchart`

### 9. La Ingeniería de Telemetría de SGI: Performance Co-Pilot (PCP)

En las estaciones de trabajo visuales de **Silicon Graphics (SGI)** bajo **IRIX 6.x**, el monitoreo de recursos del sistema se diseñó para infraestructuras de simulación gráfica, renderizado cinematográfico y supercómputo mediante el framework **PCP (Performance Co-Pilot)**:
* El demonio colector central **`pmcd`** (*Performance Metrics Collector Daemon*) coordinaba a los distintos agentes de dominio **`pmda`** (*Performance Metrics Domain Agents*), que exponían métricas de red como:
  * `network.interface.in.bytes`
  * `network.interface.out.bytes`
  * `network.interface.total.packets`
  * `network.interface.collisions`

```mermaid
flowchart TD
    A["Kernel IRIX / Linux /proc"] --> B["pmcd + pmdairix / pmdalinux (PCP)"]
    B --> C["pmchart (Visualizador)"]
    C --> D["Pausa / Inspección Histórica"]
    D --> E["Cursor Crosshair + Tooltip"]
```

#### 9.1. Congelamiento Temporal (*Time-Freeze*) e Inspección con Cursor Crosshair
Inspirándonos en el flujo de inspección histórica de herramientas de telemetría como **`pmchart`** (que permite pausar/recorrer archivos de métricas y leer valores puntuales):
1. **Pausa Instantánea mediante Snapshot (*Time-Freeze*):** En `pulse-net`, presionar la barra espaciadora toma una instantánea (*snapshot*) del buffer circular de las últimas 301 muestras (y del estado del cajón de procesos) y congela la pantalla mientras el colector sigue muestreando en segundo plano.
2. **Mira de Precisión (*Crosshair Inspection Tooltip*):** Al mover el puntero del mouse sobre el área de trazado congelada (posicionado en tiempo real sobre una ventana de 300 s), una línea vertical de mira sigue el cursor proyectando un cuadro flotante (*tooltip*) con:
   * Tiempo real transcurrido respecto de la última muestra (`Ahora` o `Hace Ns`), o aviso si ese instante todavía no tiene datos registrados.
   * Tasa exacta de descarga (`RX`) y subida (`TX`) en bits por segundo formateados.
   * Porcentaje de ocupación calculado contra el techo/PHY guardado en esa muestra (en modos PHY/Goodput) o contra la escala fija/auto-escala activa; si el techo histórico difiere del techo actual del gráfico, el tooltip muestra explícitamente `Ref. en ese inst.`.

---

## Parte VII: La Evolución en Windows (de Windows 95/98/NT a Windows 11)

### 10. De los Monitores Parpadeantes de Bandeja al Resource Monitor de Windows 7

#### 10.1. Windows 95 / 98 / NT / 2000 / XP: Ícono de Bandeja e IP Helper (`iphlpapi.dll`)
Desde los días de acceso telefónico y LAN en Windows 95/98/2000/XP, el área de notificación de la barra de tareas (*System Tray*) incorporó el clásico ícono de dos pequeños monitores que parpadeaban al enviar y recibir paquetes (ofreciendo un indicador visual periférico equivalente a los LEDs físicos de un módem o placa de red).
* A partir de **Windows 98** y **Windows NT 4.0 SP4**, Microsoft expuso la API de **modo usuario** **`IP Helper` (`iphlpapi.dll`)**, que consultaba la tabla `MIB_IFTABLE`:
  * `GetIfTable()` / `GetIfEntry()` devolvían la estructura `MIB_IFROW`:
    * `dwInOctets` y `dwOutOctets`
    * `dwInUcastPkts` y `dwOutUcastPkts`
    * `dwSpeed` (velocidad en bits/s reportada por el driver NDIS)

#### 10.2. Windows 7: El Cajón de Procesos y Conexiones Top (`resmon.exe`)
En Windows Vista y consolidado en Windows 7, Microsoft introdujo el **Monitor de recursos (`resmon.exe`)**. Su gran aporte conceptual fue terminar con el aislamiento entre métricas de tarjeta y métricas de procesos:
* Cuando un usuario detecta que la red está al 100% de saturación, la pregunta inmediata es: *"¿Quién está transfiriendo datos?"*.
* `resmon` implementó una vista en acordeón desplegable que correlacionaba los contadores de las tarjetas físicas con las tablas de sockets (`GetExtendedTcpTable` / `GetExtendedUdpTable`) y eventos ETW:
  * Lista los ejecutables (`firefox.exe`, `curl`, `rsync`), su `PID`, puertos locales y remotos, y los bytes por segundo transmitidos y recibidos por cada socket individual en tiempo real.

#### 10.3. Windows 8, 10 y 11: Task Manager (`taskmgr.exe`)
En las versiones modernas de Windows:
* Cada tarjeta de red dispone de un panel con nombre de interfaz, tecnología de enlace (`802.11ac`, `Ethernet 1 Gbps`), dirección IPv4/IPv6 activa, SSID de la red Wi-Fi y gráficos independientes de Enviar y Recibir.
* Permite copiar de un clic los parámetros de configuración y adapta dinámicamente los rótulos a unidades automáticas (Kbps, Mbps, Gbps).

---

## Parte VIII: Síntesis de Ingeniería: Las 12 Ideas en `pulse-net` (`pnet`)

En el diseño y desarrollo de **`pulse-net`** (`pnet`), sintetizamos estas soluciones históricas en un motor gráfico de ultra-bajo consumo escrito en **Rust**:

```mermaid
flowchart TD
    subgraph "Recolección (src/collector.rs)"
        A["/proc/net/dev + sysfs (hilo principal: 1 s / 3 s)"] --> C["NetworkCollector"]
        B["iw (consultas paralelas por placa, timeout 2 s c/u)"] --> C
        D["Sockets TCP/UDP (ip + ss en hilo async separado, timeout 2 s, solo con P)"] --> C
    end
    subgraph "Modelo Físico y Matemático"
        C --> E["Full-Duplex vs. Half-Duplex CSMA/CA (Solaris nicstat)"]
        C --> F["Escala Fija Unscaled (MRTG) + Log10 (iftop)"]
    end
    subgraph "Motor de Renderizado CPU 2D (src/renderer.rs)"
        E --> G["PulseNetRenderer (tiny-skia + ab_glyph)"]
        F --> G
        G --> H["Lienzo X11 (PutImage por franjas con x11rb)"]
    end
```

### Tabla de las 12 Ideas Incorporadas en `pulse-net`

| # | Concepto Original | Origen Histórico / Referencia | Implementación en `pulse-net` (`pnet`) | Control / Atajo |
| :---: | :--- | :--- | :--- | :---: |
| **1** | **Escala Fija al 100% del Vínculo (`Unscaled`)** | **MRTG (Tobi Oetiker, 1995)** | El tope vertical representa permanentemente la capacidad física negociada del enlace o el ancho contratado al ISP. RX se dibuja como un área sólida verde esmeralda y TX como una línea azul de contorno con tabla `Máx/Prom/Actual`. | Tecla **`U`** (Modos de Escala) |
| **2** | **Gráfico Simétrico Opuesto (`wmnet` style)** | **Jesse B. Off, `wmnet` (X11 / Window Maker)** | RX (bajada) ocupa la mitad superior desde el techo hacia el centro y TX (subida) ocupa la mitad inferior desde el suelo hacia el centro, sin superponerse jamás. Permite lectura inmediata de asimetrías de enlace. | Tecla **`O`** (Alternar Opuesto) |
| **3** | **LEDs de Tráfico Parpadeantes** | **Windows 95/98 (bandeja de red) & `tleds` / hardware NIC** | Indicadores cuadrados luminosos en la cabecera (`■ RX` verde y `■ TX` azul) que se encienden con halo de resplandor cuando hay actividad de paquetes o tráfico en el último segundo. | Visible en cabecera de interfaz |
| **4** | **Línea de Retención de Pico (*Peak Hold Line*)** | **Vúmetros clásicos & NeXTSTEP/OS X `CPU Monitor` (3 s propios)** | Marcador horizontal sobre la cresta de la curva que retiene durante 3 segundos el pico máximo de velocidad promedio entre muestras (1 Hz) antes de descender suavemente. | Automático en modo completo |
| **5** | **Alerta Visual de Saturación / Contención Wi-Fi** | **Modelo de utilización de `nicstat` + heurística 802.11 (~65% PHY)** | Supervisa el umbral de alerta contra la capacidad negociada (PHY): `>=65%` en Half-Duplex Wi-Fi CSMA/CA o `>=90%` en Ethernet (independiente de la escala ISP). Ante carga alta, resalta el borde de la tarjeta con una advertencia ámbar/roja. | Automático en alta carga |
| **6** | **Modo "Mini-Desklet" Flotante (*Always-on-Top*)** | **NeXTSTEP AppIcon & BeOS Replicant** | Colapsa la ventana a una baldosa ultracompacta ($270 \times 125$ px) con bandera de ventana flotante (`_NET_WM_STATE_ABOVE`), mostrando un sparkline de alta densidad de la primera interfaz visible para anclar en una esquina. | Tecla **`M`** o **`D`** |
| **7** | **Pausa Temporal (*Time-Freeze*) y Cursor Crosshair** | **Inspirado en SGI IRIX PCP (`pmchart`)** | Congela el osciloscopio mediante un snapshot permitiendo deslizar una línea vertical de mira (en modo completo) sobre la ventana de tiempo real de 300 s (hasta 301 muestras con timestamp), mostrando tiempo transcurrido (`Ahora` / `Hace Ns`), velocidad formateada y porcentaje de uso. | Tecla **`Espacio`** |
| **8** | **Escala Logarítmica $\log_{10}$ para Rango Dinámico** | **`iftop` (barra logarítmica)** | Mapeo logarítmico del eje Y (piso 1 Kbps) con guías de 1 Kbps a 1 Gbps en estilo clásico (y `10 Kbps`, `1 Mbps` y `100 Mbps` por mitad en estilo `wmnet` cuando hay margen vertical sin pisar el 100%), haciendo visibles pings y paquetes SSH junto a descargas masivas. | Tecla **`L`** (Logarítmica) |
| **9** | **Cajón Desplegable de Procesos y Conexiones Activas** | **Windows Resource Monitor (`resmon.exe`, Win7)** | Panel inferior desplegable que consulta sockets activos vía `ss -tupn` (mapeados por interfaz vía `ip`), ordenándolos por `ESTAB` y cola activa (`Recv-Q + Send-Q`) y filtrándolos por interfaz al aislar una placa. | Tecla **`P`** (Procesos) |
| **10** | **Modelo Físico Half-Duplex vs. Full-Duplex** | **Solaris DLPI & `nicstat`** | En interfaces de medio compartido (Wi-Fi 802.11, túneles sobre Wi-Fi y Ethernet half-duplex) grafica en el estilo Clásico la tercera curva punteada amarilla (naranja en tema claro) de ocupación agregada ($\text{RX} + \text{TX}$), mientras que en Ethernet Full-Duplex grafica canales independientes sin penalización. | Tecla **`H`** (Curva Half-Duplex) |
| **11** | **Selector Interactivo de Escala Fija / ISP** | **MRTG `MaxBytes` interactivo** | Clic izquierdo o rueda del mouse sobre el eje Y para alternar entre el 100% de la capacidad física negociada (PHY), techo Goodput estimado (65%), los 7 presets ISP (`50`, `100`, `200`, `300`, `500`, `600`, `1000 Mbps`), Auto-Escala o valor manual ($0.1$ a $10\,000\,000\text{ Mbps}$) por teclado. | Clic / Rueda en el Eje Y |
| **12** | **Aislamiento de Interfaz por Doble Clic** | **SGI `gr_osview` & NeXTSTEP Windowing** | Doble clic sobre el gráfico de cualquier interfaz aísla esa placa achicando automáticamente la ventana X11 al alto exacto de una tarjeta, o restaura la vista completa (incluidas las inactivas si están habilitadas con `I`). | **Doble Clic** en el gráfico |

---

## Parte IX: Arquitectura de Eficiencia Extrema: Por qué CPU 2D y no GPU

Al igual que en **`pulse-cpu`**, `pulse-net` descarta deliberadamente los frameworks GUI basados en GPU 3D (`egui`, `iced`, `wgpu`, `Qt/OpenGL`):
1. **Consumo de Memoria:** Un monitor 3D con Vulkan/OpenGL asigna entre 50 MB y 110 MB de memoria RAM sólo para inicializar los drivers de Mesa/LLVMpipe y el pipeline de shaders. `pulse-net` opera en **~8 a 12 MB de memoria RAM RSS** en tamaño estándar.
2. **Consumo de CPU:** El bucle de eventos sondea eventos X11 con `thread::sleep(30 ms)` (~33 Hz para mantener respuesta inmediata al mouse y teclado) y solo muestrea `/proc/net/dev` y redibuja el lienzo **1 vez por segundo** (más redibujados bajo demanda ante interacción del usuario o cuando una consulta asíncrona de `iw`/`ss` trae cambios visibles), consumiendo alrededor de **~1–3% de CPU** (≈2.2% típico con el cajón de procesos cerrado).
3. **Renderizado SIMD en CPU:** El renderizado completo del cuadro —áreas y líneas con `tiny-skia` SIMD (SSE2 por defecto en `x86_64`, o AVX2/NEON con `-C target-cpu=...` / ARM64), rasterizado de texto con `ab_glyph` y conversión BGRA— toma **~7–12 ms por cuadro** en ventana estándar (`880×251 px`, escalando con la resolución y el hardware, con cerca de la mitad en texto), transfiriéndose a X11 mediante `PutImage` por franjas (`present_buffer_chunked`) con `x11rb`.
