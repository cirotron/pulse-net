#[cfg(not(windows))]
use std::collections::BTreeSet;
use std::collections::{BTreeMap, VecDeque};
#[cfg(not(windows))]
use std::fs;
#[cfg(not(windows))]
use std::io::{ErrorKind, Read};
#[cfg(not(windows))]
use std::path::Path;
#[cfg(not(windows))]
use std::process::{Command, Stdio};
#[cfg(not(windows))]
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(not(windows))]
use std::thread;
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;

#[cfg(windows)]
pub use crate::collector_win::NetworkCollector;

pub const HISTORY_LEN: usize = 301;
pub const HISTORY_WINDOW_SECS: f64 = (HISTORY_LEN - 1) as f64;
pub const MAX_ISP_MBPS: f64 = 10_000_000.0;

/// Reloj monotónico basado en `CLOCK_BOOTTIME` en Linux: continúa avanzando
/// durante la suspensión del sistema, de modo que la ventana de 5 minutos y
/// "Hace Ns" reflejan el tiempo real transcurrido tras despertar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BootInstant(Duration);

impl BootInstant {
    pub fn now() -> Self {
        #[cfg(target_os = "linux")]
        {
            let mut ts = std::mem::MaybeUninit::<libc::timespec>::zeroed();
            let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, ts.as_mut_ptr()) };
            if rc == 0 {
                let ts = unsafe { ts.assume_init() };
                if ts.tv_sec >= 0 && ts.tv_nsec >= 0 {
                    return Self(Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32));
                }
            }
        }
        #[cfg(windows)]
        {
            let ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
            Self(Duration::from_millis(ms))
        }
        #[cfg(not(windows))]
        {
            use std::sync::OnceLock;
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            let epoch = *EPOCH.get_or_init(Instant::now);
            Self(epoch.elapsed())
        }
    }

    pub fn duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl std::ops::Add<Duration> for BootInstant {
    type Output = Self;
    fn add(self, rhs: Duration) -> Self {
        Self(self.0.saturating_add(rhs))
    }
}

impl std::ops::AddAssign<Duration> for BootInstant {
    fn add_assign(&mut self, rhs: Duration) {
        self.0 = self.0.saturating_add(rhs);
    }
}

impl std::ops::Sub<Duration> for BootInstant {
    type Output = Self;
    fn sub(self, rhs: Duration) -> Self {
        Self(self.0.saturating_sub(rhs))
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessQueryStatus {
    Loading,
    Ready,
    SsMissing,
    SsFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleType {
    Linear,
    Logarithmic,
}

impl ScaleType {
    pub fn toggle(self) -> Self {
        match self {
            ScaleType::Linear => ScaleType::Logarithmic,
            ScaleType::Logarithmic => ScaleType::Linear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ScaleType::Linear => "Lineal",
            ScaleType::Logarithmic => "Logarítmica (log₁₀)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessNetInfo {
    pub proto: String,
    pub pid: Option<u32>,
    pub comm: String,
    pub local: String,
    pub peer: String,
    pub state: String,
    pub ifaces: Vec<String>,
    pub queue_bytes: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplexMode {
    HalfDuplexWifi,
    HalfDuplexWired,
    FullDuplex,
    Unknown,
    Virtual,
}

impl DuplexMode {
    pub fn is_shared_medium(self) -> bool {
        matches!(
            self,
            DuplexMode::HalfDuplexWifi | DuplexMode::HalfDuplexWired
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            DuplexMode::HalfDuplexWifi => "Half-Duplex (802.11 CSMA/CA)",
            DuplexMode::HalfDuplexWired => "Half-Duplex",
            DuplexMode::FullDuplex => "Full-Duplex",
            DuplexMode::Unknown => "Duplex desconocido",
            DuplexMode::Virtual => "Túnel / Virtual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScaleMode {
    /// Escala fija Unscaled: 100% = Capacidad PHY negociada en la interfaz
    UnscaledPhy100,
    /// Escala fija Goodput estimado: 100% = 65% del PHY en Wi-Fi (heurística CSMA/CA), 100% en Ethernet
    UnscaledGoodput65,
    /// Escala fija al ancho de banda contratado al ISP (o valor fijo manual en Mbps)
    FixedMbps(f64),
    /// Auto-escala dinámica según el tráfico máximo reciente
    AutoScale,
}

impl ScaleMode {
    pub const PRESETS: &'static [ScaleMode] = &[
        ScaleMode::UnscaledPhy100,
        ScaleMode::UnscaledGoodput65,
        ScaleMode::FixedMbps(50.0),
        ScaleMode::FixedMbps(100.0),
        ScaleMode::FixedMbps(200.0),
        ScaleMode::FixedMbps(300.0),
        ScaleMode::FixedMbps(500.0),
        ScaleMode::FixedMbps(600.0),
        ScaleMode::FixedMbps(1000.0),
        ScaleMode::AutoScale,
    ];

    pub fn next(self) -> Self {
        if let Some(idx) = Self::PRESETS.iter().position(|&m| m.approx_eq(self)) {
            return Self::PRESETS[(idx + 1) % Self::PRESETS.len()];
        }
        if let ScaleMode::FixedMbps(val) = self {
            for &preset in Self::PRESETS {
                if let ScaleMode::FixedMbps(p) = preset {
                    if p > val {
                        return preset;
                    }
                }
            }
            return ScaleMode::AutoScale;
        }
        Self::PRESETS[0]
    }

    pub fn prev(self) -> Self {
        if let Some(idx) = Self::PRESETS.iter().position(|&m| m.approx_eq(self)) {
            return if idx == 0 {
                Self::PRESETS[Self::PRESETS.len() - 1]
            } else {
                Self::PRESETS[idx - 1]
            };
        }
        if let ScaleMode::FixedMbps(val) = self {
            for &preset in Self::PRESETS.iter().rev() {
                if let ScaleMode::FixedMbps(p) = preset {
                    if p < val {
                        return preset;
                    }
                }
            }
            return ScaleMode::UnscaledGoodput65;
        }
        Self::PRESETS[Self::PRESETS.len() - 1]
    }

    pub fn approx_eq(self, other: Self) -> bool {
        match (self, other) {
            (ScaleMode::UnscaledPhy100, ScaleMode::UnscaledPhy100) => true,
            (ScaleMode::UnscaledGoodput65, ScaleMode::UnscaledGoodput65) => true,
            (ScaleMode::AutoScale, ScaleMode::AutoScale) => true,
            (ScaleMode::FixedMbps(a), ScaleMode::FixedMbps(b)) => (a - b).abs() < 1e-4,
            _ => false,
        }
    }

    pub fn label(self) -> String {
        match self {
            ScaleMode::UnscaledPhy100 => "FIJA 100% PHY (Vínculo)".to_string(),
            ScaleMode::UnscaledGoodput65 => "FIJA 100% Goodput est. (65% PHY)".to_string(),
            ScaleMode::FixedMbps(mbps) => {
                format!("FIJA ISP / Manual ({} Mbps)", format_mbps_exact(mbps))
            }
            ScaleMode::AutoScale => "AUTO-ESCALA (Zoom)".to_string(),
        }
    }

    pub fn short_preset_label(self) -> String {
        match self {
            ScaleMode::UnscaledPhy100 => "100% Vínculo PHY (Auto-negociado)".to_string(),
            ScaleMode::UnscaledGoodput65 => "65% Goodput est. Wi-Fi CSMA/CA".to_string(),
            ScaleMode::FixedMbps(mbps) => {
                if (mbps - 1000.0).abs() < 1e-4 {
                    "ISP 1000 Mbps (1 Gbps)".to_string()
                } else {
                    format!("ISP {} Mbps", format_mbps_exact(mbps))
                }
            }
            ScaleMode::AutoScale => "Auto-Escala (Zoom dinámico)".to_string(),
        }
    }
}

/// Normaliza un valor manual de Mbps al rango válido y precisión común de 3 decimales
pub fn normalize_manual_mbps(mbps: f64) -> f64 {
    (mbps.clamp(0.1, MAX_ISP_MBPS) * 1000.0).round() / 1000.0
}

fn format_mbps_exact(mbps: f64) -> String {
    let norm = normalize_manual_mbps(mbps);
    if (norm - norm.round()).abs() < 1e-6 {
        format!("{:.0}", norm.round())
    } else {
        let s = format!("{:.3}", norm);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Origen de la velocidad negociada almacenada en una muestra histórica,
/// distinguiendo muestras con velocidad propia/física de muestras heredadas o pendientes de herencia.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SampleSpeedOrigin {
    #[default]
    OwnOrPhysical,
    Inherited(String),
    PendingInherited(Option<String>),
}

#[derive(Debug, Clone)]
pub struct TrafficSample {
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub negotiated_bps: f64,
    pub speed_known: bool,
    pub uses_wifi_rules: bool,
    pub uses_shared_medium: bool,
    #[allow(dead_code)]
    pub speed_origin: SampleSpeedOrigin,
    pub dt_secs: f64,
    pub timestamp: Option<BootInstant>,
}

#[derive(Debug, Clone)]
pub struct InterfaceData {
    pub name: String,
    pub instance_id: u64,
    pub ifindex: Option<u32>,
    pub is_up: bool,
    pub is_wifi: bool,
    pub duplex: DuplexMode,
    pub negotiated_bps: f64,
    pub tx_phy_mbps: f64,
    pub rx_phy_mbps: f64,
    pub ssid: String,
    pub signal_dbm: Option<i32>,
    pub last_rx_bytes: u64,
    pub last_tx_bytes: u64,
    pub last_rx_packets: u64,
    pub last_tx_packets: u64,
    pub rx_packets_delta: u64,
    pub tx_packets_delta: u64,
    pub rx_peak_hold_bps: f64,
    pub tx_peak_hold_bps: f64,
    pub rx_peak_hold_until: Option<BootInstant>,
    pub tx_peak_hold_until: Option<BootInstant>,
    pub is_saturated: bool,
    pub last_sample_valid: bool,
    pub has_own_speed: bool,
    pub speed_known: bool,
    pub inherited_duplex: Option<DuplexMode>,
    pub inherited_speed_source: Option<String>,
    pub last_wifi_probe_ts: Option<BootInstant>,
    pub last_counter_ts: Option<BootInstant>,
    pub window_now: Option<BootInstant>,
    pub history: VecDeque<TrafficSample>,
}

impl InterfaceData {
    pub fn new(
        name: String,
        rx_bytes: u64,
        tx_bytes: u64,
        rx_packets: u64,
        tx_packets: u64,
    ) -> Self {
        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back(TrafficSample {
                rx_bps: 0.0,
                tx_bps: 0.0,
                negotiated_bps: 100_000_000.0,
                speed_known: false,
                uses_wifi_rules: false,
                uses_shared_medium: false,
                speed_origin: SampleSpeedOrigin::OwnOrPhysical,
                dt_secs: 0.0,
                timestamp: None,
            });
        }
        #[cfg(not(windows))]
        let (is_wifi, duplex, is_up, ifindex) = {
            let has_wireless = Path::new(&format!("/sys/class/net/{}/wireless", name)).exists();
            let has_phy80211 = Path::new(&format!("/sys/class/net/{}/phy80211", name)).exists();
            let has_hw_device = Path::new(&format!("/sys/class/net/{}/device", name)).exists();
            let is_wifi = classify_is_wifi(&name, has_wireless, has_phy80211, has_hw_device);
            let is_tun = is_tun_device(&name);
            let duplex = if is_wifi {
                DuplexMode::HalfDuplexWifi
            } else if is_tun
                || !has_hw_device
                || name.starts_with("tailscale")
                || name.starts_with("tun")
                || name.starts_with("wg")
            {
                DuplexMode::Virtual
            } else {
                let dup_str = fs::read_to_string(format!("/sys/class/net/{}/duplex", name))
                    .unwrap_or_default();
                match dup_str.trim() {
                    "half" => DuplexMode::HalfDuplexWired,
                    "full" => DuplexMode::FullDuplex,
                    _ => DuplexMode::Unknown,
                }
            };

            let oper = fs::read_to_string(format!("/sys/class/net/{}/operstate", name))
                .unwrap_or_default();
            let oper_trim = oper.trim();
            let is_up = oper_trim == "up" || oper_trim == "unknown";

            let ifindex = read_iface_ifindex(&name);
            (is_wifi, duplex, is_up, ifindex)
        };
        #[cfg(windows)]
        let (is_wifi, duplex, is_up, ifindex) = (false, DuplexMode::Unknown, false, None);

        Self {
            name,
            instance_id: 0,
            ifindex,
            is_up,
            is_wifi,
            duplex,
            negotiated_bps: 100_000_000.0,
            tx_phy_mbps: 0.0,
            rx_phy_mbps: 0.0,
            ssid: String::new(),
            signal_dbm: None,
            last_rx_bytes: rx_bytes,
            last_tx_bytes: tx_bytes,
            last_rx_packets: rx_packets,
            last_tx_packets: tx_packets,
            rx_packets_delta: 0,
            tx_packets_delta: 0,
            rx_peak_hold_bps: 0.0,
            tx_peak_hold_bps: 0.0,
            rx_peak_hold_until: None,
            tx_peak_hold_until: None,
            is_saturated: false,
            last_sample_valid: false,
            has_own_speed: false,
            speed_known: false,
            inherited_duplex: None,
            inherited_speed_source: None,
            last_wifi_probe_ts: None,
            last_counter_ts: None,
            window_now: None,
            history,
        }
    }

    /// Indica si la interfaz debe aplicar heurísticas Wi-Fi (65% Goodput / saturación CSMA/CA),
    /// ya sea por ser inalámbrica o por ser una interfaz virtual que hereda de un vínculo Wi-Fi.
    pub fn uses_wifi_rules(&self) -> bool {
        self.is_wifi || self.inherited_duplex == Some(DuplexMode::HalfDuplexWifi)
    }

    /// Indica si el medio físico subyacente es compartido (Wi-Fi, Ethernet Half-Duplex o virtual heredado).
    pub fn uses_shared_medium(&self) -> bool {
        self.duplex.is_shared_medium()
            || self
                .inherited_duplex
                .map(DuplexMode::is_shared_medium)
                .unwrap_or(false)
    }

    /// Devuelve el techo del 100% del eje Y en bits/s según el modo de escala elegido
    pub fn effective_ceiling_bps(&self, mode: ScaleMode) -> f64 {
        match mode {
            ScaleMode::UnscaledPhy100 => self.negotiated_bps.max(1_000_000.0),
            ScaleMode::UnscaledGoodput65 => {
                if self.uses_wifi_rules() {
                    (self.negotiated_bps * 0.65).max(1_000_000.0)
                } else {
                    self.negotiated_bps.max(1_000_000.0)
                }
            }
            ScaleMode::FixedMbps(mbps) => mbps.clamp(0.1, MAX_ISP_MBPS) * 1_000_000.0,
            ScaleMode::AutoScale => {
                let mut peak = 100_000.0_f64; // mínimo 100 Kbps en auto-escala (115 Kbps tras *1.15)
                if let Some(ref_ts) = self.window_ref_ts() {
                    for s in &self.history {
                        if effective_dt_in_window(ref_ts, s).is_some() {
                            let v = if s.uses_shared_medium {
                                s.rx_bps + s.tx_bps
                            } else {
                                s.rx_bps.max(s.tx_bps)
                            };
                            if v > peak {
                                peak = v;
                            }
                        }
                    }
                }
                peak * 1.15
            }
        }
    }

    /// Devuelve el techo correspondiente al instante en que se tomó una muestra histórica
    pub fn sample_ceiling_bps(&self, mode: ScaleMode, sample: &TrafficSample) -> f64 {
        match mode {
            ScaleMode::UnscaledPhy100 => sample.negotiated_bps.max(1_000_000.0),
            ScaleMode::UnscaledGoodput65 => {
                if sample.uses_wifi_rules {
                    (sample.negotiated_bps * 0.65).max(1_000_000.0)
                } else {
                    sample.negotiated_bps.max(1_000_000.0)
                }
            }
            ScaleMode::FixedMbps(mbps) => mbps.clamp(0.1, MAX_ISP_MBPS) * 1_000_000.0,
            ScaleMode::AutoScale => self.effective_ceiling_bps(mode),
        }
    }

    /// Recalcula la alerta de saturación evaluando la última muestra contra su `last.negotiated_bps`
    /// y sus reglas de medio/Wi-Fi (solo si la última lectura fue válida y la velocidad era conocida).
    pub fn update_saturation(&mut self) {
        if !self.is_up || !self.speed_known || !self.last_sample_valid {
            self.is_saturated = false;
            return;
        }
        let Some(last) = self
            .history
            .back()
            .filter(|s| s.timestamp.is_some() && s.speed_known)
        else {
            self.is_saturated = false;
            return;
        };
        let tot_rate = if last.uses_shared_medium {
            last.rx_bps + last.tx_bps
        } else {
            last.rx_bps.max(last.tx_bps)
        };
        let sat_thresh = if last.uses_wifi_rules { 0.65 } else { 0.90 };
        let ref_bps = if last.negotiated_bps > 0.0 {
            last.negotiated_bps
        } else {
            self.negotiated_bps
        };
        self.is_saturated = tot_rate >= (ref_bps * sat_thresh);
    }

    /// Marca temporal de referencia para la ventana de 300 s (avanza aunque falle `/proc/net/dev`).
    pub fn window_ref_ts(&self) -> Option<BootInstant> {
        let last_sample = self.history.back().and_then(|s| s.timestamp);
        match (self.window_now, last_sample) {
            (Some(w), Some(s)) => Some(w.max(s)),
            (Some(w), None) => Some(w),
            (None, s) => s,
        }
    }

    pub fn stats_rx(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut weighted_sum = 0.0_f64;
        let mut total_dt = 0.0_f64;
        if let Some(ref_ts) = self.window_ref_ts() {
            for s in &self.history {
                if let Some(clipped_dt) = effective_dt_in_window(ref_ts, s) {
                    if s.rx_bps > max_v {
                        max_v = s.rx_bps;
                    }
                    weighted_sum += s.rx_bps * clipped_dt;
                    total_dt += clipped_dt;
                }
            }
        }
        let avg_v = if total_dt > 0.0 {
            weighted_sum / total_dt
        } else {
            0.0
        };
        let cur_v = self.history.back().map(|s| s.rx_bps).unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }

    pub fn stats_tx(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut weighted_sum = 0.0_f64;
        let mut total_dt = 0.0_f64;
        if let Some(ref_ts) = self.window_ref_ts() {
            for s in &self.history {
                if let Some(clipped_dt) = effective_dt_in_window(ref_ts, s) {
                    if s.tx_bps > max_v {
                        max_v = s.tx_bps;
                    }
                    weighted_sum += s.tx_bps * clipped_dt;
                    total_dt += clipped_dt;
                }
            }
        }
        let avg_v = if total_dt > 0.0 {
            weighted_sum / total_dt
        } else {
            0.0
        };
        let cur_v = self.history.back().map(|s| s.tx_bps).unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }

    pub fn stats_total_half_duplex(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut weighted_sum = 0.0_f64;
        let mut total_dt = 0.0_f64;
        if let Some(ref_ts) = self.window_ref_ts() {
            for s in &self.history {
                if !s.uses_shared_medium {
                    continue;
                }
                if let Some(clipped_dt) = effective_dt_in_window(ref_ts, s) {
                    let tot = s.rx_bps + s.tx_bps;
                    if tot > max_v {
                        max_v = tot;
                    }
                    weighted_sum += tot * clipped_dt;
                    total_dt += clipped_dt;
                }
            }
        }
        let avg_v = if total_dt > 0.0 {
            weighted_sum / total_dt
        } else {
            0.0
        };
        let cur_v = self
            .history
            .back()
            .filter(|s| s.uses_shared_medium)
            .map(|s| s.rx_bps + s.tx_bps)
            .unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }

    /// Indica si existe alguna muestra Half-Duplex / Wi-Fi dentro de la ventana de 300 s.
    pub fn has_shared_medium_in_window(&self) -> bool {
        let Some(ref_ts) = self.window_ref_ts() else {
            return false;
        };
        self.history
            .iter()
            .any(|s| s.uses_shared_medium && effective_dt_in_window(ref_ts, s).is_some())
    }
}

/// Devuelve la duración efectiva positiva de una muestra dentro de la ventana de 300 s,
/// recortando intervalos que cruzan el borde izquierdo y excluyendo muestras con duración 0.
fn effective_dt_in_window(ref_ts: BootInstant, sample: &TrafficSample) -> Option<f64> {
    let ts = sample.timestamp?;
    if sample.dt_secs <= 0.0 {
        return None;
    }
    let age = ref_ts.saturating_duration_since(ts).as_secs_f64();
    let remaining = HISTORY_WINDOW_SECS - age;
    if remaining <= 0.0 {
        return None;
    }
    Some(sample.dt_secs.min(remaining))
}

#[cfg(not(windows))]
const PROBE_CMD_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(not(windows))]
struct WifiProbeResult {
    iface: String,
    instance_id: u64,
    requested_at: BootInstant,
    output: Option<String>,
}

#[cfg(not(windows))]
struct ProcProbeResult {
    generation: u64,
    ip_map_ok: bool,
    status: ProcessQueryStatus,
    processes: Vec<ProcessNetInfo>,
}

#[cfg(not(windows))]
pub struct NetworkCollector {
    pub interfaces: BTreeMap<String, InterfaceData>,
    pub top_processes: Vec<ProcessNetInfo>,
    pub process_status: ProcessQueryStatus,
    pub ip_map_available: bool,
    pub show_top_processes: bool,
    last_sample_time: BootInstant,
    tick_counter: u64,
    wifi_res_tx: Sender<WifiProbeResult>,
    wifi_rx: Receiver<WifiProbeResult>,
    wifi_probes_in_flight: BTreeSet<String>,
    next_instance_id: u64,
    proc_tx: Sender<u64>,
    proc_rx: Receiver<ProcProbeResult>,
    proc_probe_in_flight: bool,
    proc_generation: u64,
    proc_pending_rescan: bool,
}

#[cfg(not(windows))]
impl NetworkCollector {
    pub fn new() -> Self {
        let (wifi_res_tx, wifi_res_rx) = mpsc::channel::<WifiProbeResult>();

        let (proc_req_tx, proc_req_rx) = mpsc::channel::<u64>();
        let (proc_res_tx, proc_res_rx) = mpsc::channel::<ProcProbeResult>();

        // Hilo dedicado exclusivamente a consultas de sockets/procesos (ip + ss) con timeout
        thread::spawn(move || {
            while let Ok(generation) = proc_req_rx.recv() {
                let (ip_map_ok, ip_map) = query_ip_map();
                let (status, processes) = query_ss_processes(&ip_map);
                if proc_res_tx
                    .send(ProcProbeResult {
                        generation,
                        ip_map_ok,
                        status,
                        processes,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let mut collector = Self {
            interfaces: BTreeMap::new(),
            top_processes: Vec::new(),
            process_status: ProcessQueryStatus::Loading,
            ip_map_available: true,
            show_top_processes: false,
            last_sample_time: BootInstant::now(),
            tick_counter: 0,
            wifi_res_tx,
            wifi_rx: wifi_res_rx,
            wifi_probes_in_flight: BTreeSet::new(),
            next_instance_id: 1,
            proc_tx: proc_req_tx,
            proc_rx: proc_res_rx,
            proc_probe_in_flight: false,
            proc_generation: 0,
            proc_pending_rescan: false,
        };
        collector.sample(false);
        collector
    }

    /// Aplica resultados completados por los hilos en segundo plano sin bloquear la UI.
    /// Devuelve `(updated_visible, updated_processes)`.
    pub fn poll_async_results(
        &mut self,
        drawer_visible: bool,
        active_proc_filter: Option<&str>,
    ) -> (bool, bool) {
        let mut updated = false;
        let mut updated_procs = false;

        while let Ok(res) = self.wifi_rx.try_recv() {
            self.wifi_probes_in_flight.remove(&res.iface);
            if self.apply_wifi_link_results(
                res.requested_at,
                vec![(res.iface, Some(res.instance_id), res.output)],
            ) {
                updated = true;
            }
        }

        while let Ok(res) = self.proc_rx.try_recv() {
            self.proc_probe_in_flight = false;
            if res.generation != self.proc_generation {
                // Descartar respuesta obsoleta anterior a una reapertura y relanzar solo si el cajón sigue visible
                if self.proc_pending_rescan {
                    self.proc_pending_rescan = false;
                    if drawer_visible {
                        self.request_top_processes();
                    }
                }
                continue;
            }
            let new_procs = if res.status == ProcessQueryStatus::Ready {
                res.processes
            } else {
                Vec::new()
            };

            let visible_changed = if drawer_visible {
                let prev_top = visible_top_processes(&self.top_processes, active_proc_filter);
                let next_top = visible_top_processes(&new_procs, active_proc_filter);
                self.ip_map_available != res.ip_map_ok
                    || self.process_status != res.status
                    || prev_top != next_top
            } else {
                false
            };

            self.ip_map_available = res.ip_map_ok;
            self.process_status = res.status;
            self.top_processes = new_procs;
            if visible_changed {
                updated = true;
            }
            updated_procs = true;

            if self.proc_pending_rescan {
                self.proc_pending_rescan = false;
                if drawer_visible {
                    self.request_top_processes();
                }
            }
        }

        (updated, updated_procs)
    }

    pub fn request_top_processes(&mut self) {
        if !self.proc_probe_in_flight && self.proc_tx.send(self.proc_generation).is_ok() {
            self.proc_probe_in_flight = true;
            self.proc_pending_rescan = false;
        }
    }

    /// Limpia resultados anteriores al reabrir el cajón e invalida cualquier consulta previa en curso
    pub fn reopen_top_processes(&mut self) {
        self.proc_generation = self.proc_generation.wrapping_add(1);
        self.top_processes.clear();
        self.process_status = ProcessQueryStatus::Loading;
        if self.proc_probe_in_flight {
            self.proc_pending_rescan = true;
        } else {
            self.request_top_processes();
        }
    }

    pub fn sample(&mut self, drawer_visible: bool) {
        let now = BootInstant::now();
        let dt = now.duration_since(self.last_sample_time).as_secs_f64();
        let is_initial = self.interfaces.is_empty();
        if !is_initial && dt < 0.05 {
            return;
        }

        let mut inserted_new = false;
        let mut removed_any = false;
        let mut proc_read_ok = false;

        // Leer /proc/net/dev como bytes y parsear línea a línea (aisla nombres de interfaz no UTF-8
        // y rechaza lecturas vacías o truncadas sin las dos cabeceras esperadas)
        if let Ok(raw_bytes) = fs::read("/proc/net/dev") {
            if let Some((ins, rem)) = self.ingest_proc_net_dev_bytes(&raw_bytes, now, dt) {
                proc_read_ok = true;
                self.last_sample_time = now;
                inserted_new = ins;
                removed_any = rem;
            }
        }
        if !proc_read_ok {
            // Fallo leyendo /proc/net/dev o contenido incompleto: conservar interfaces/historial,
            // marcar lectura inválida, apagar LEDs/alertas y decaer Peak Hold
            for iface in self.interfaces.values_mut() {
                let peak_dt = iface
                    .window_now
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                    .unwrap_or(1.0)
                    .max(0.05);
                iface.last_sample_valid = false;
                iface.rx_packets_delta = 0;
                iface.tx_packets_delta = 0;
                iface.is_saturated = false;
                update_peak_hold(
                    &mut iface.rx_peak_hold_bps,
                    &mut iface.rx_peak_hold_until,
                    0.0,
                    now,
                    peak_dt,
                );
                update_peak_hold(
                    &mut iface.tx_peak_hold_bps,
                    &mut iface.tx_peak_hold_until,
                    0.0,
                    now,
                    peak_dt,
                );
            }
        }
        // Avanzar el reloj de referencia de la ventana de 300 s incluso si /proc/net/dev falló
        for iface in self.interfaces.values_mut() {
            iface.window_now = Some(now);
        }

        self.tick_counter += 1;
        if inserted_new || removed_any || self.tick_counter % 3 == 1 {
            self.refresh_link_negotiation_sysfs(now);
            self.dispatch_wifi_probe(now);
        }

        // Recalcular saturación solo cuando la lectura de tráfico fue válida
        if proc_read_ok {
            for iface in self.interfaces.values_mut() {
                iface.update_saturation();
            }
        }

        if drawer_visible && self.tick_counter.is_multiple_of(2) {
            self.request_top_processes();
        }
    }

    fn ingest_proc_net_dev_bytes(
        &mut self,
        raw_bytes: &[u8],
        now: BootInstant,
        fallback_dt: f64,
    ) -> Option<(bool, bool)> {
        let entries = parse_proc_net_dev_bytes(raw_bytes)?;
        let mut inserted_new = false;
        let mut seen = BTreeSet::new();
        for (iface_str, counters_opt) in entries {
            let iface = iface_str.as_str();
            seen.insert(iface_str.clone());
            let Some((rx_bytes, rx_packets, tx_bytes, tx_packets)) = counters_opt else {
                // Interfaz presente pero con contadores inválidos: conservar historial,
                // últimos contadores válidos e `instance_id`, marcando esta lectura inválida.
                if let Some(entry) = self.interfaces.get_mut(iface) {
                    let peak_dt = entry
                        .window_now
                        .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                        .unwrap_or(fallback_dt)
                        .max(0.05);
                    entry.last_sample_valid = false;
                    entry.rx_packets_delta = 0;
                    entry.tx_packets_delta = 0;
                    entry.is_saturated = false;
                    update_peak_hold(
                        &mut entry.rx_peak_hold_bps,
                        &mut entry.rx_peak_hold_until,
                        0.0,
                        now,
                        peak_dt,
                    );
                    update_peak_hold(
                        &mut entry.tx_peak_hold_bps,
                        &mut entry.tx_peak_hold_until,
                        0.0,
                        now,
                        peak_dt,
                    );
                }
                continue;
            };

            let cur_ifindex = read_iface_ifindex(iface);
            let recreated = self.interfaces.get(iface).is_some_and(|e| {
                e.ifindex.is_some() && cur_ifindex.is_some() && e.ifindex != cur_ifindex
            });

            if !recreated {
                if let Some(entry) = self.interfaces.get_mut(iface) {
                    if entry.ifindex.is_none() && cur_ifindex.is_some() {
                        entry.ifindex = cur_ifindex;
                    }
                    let iface_dt = entry
                        .last_counter_ts
                        .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                        .unwrap_or(fallback_dt)
                        .max(0.05);
                    entry.last_sample_valid = true;
                    let d_rx = rx_bytes.saturating_sub(entry.last_rx_bytes);
                    let d_tx = tx_bytes.saturating_sub(entry.last_tx_bytes);
                    let d_rx_pkt = rx_packets.saturating_sub(entry.last_rx_packets);
                    let d_tx_pkt = tx_packets.saturating_sub(entry.last_tx_packets);
                    let rx_bps = (d_rx as f64 * 8.0) / iface_dt;
                    let tx_bps = (d_tx as f64 * 8.0) / iface_dt;

                    entry.rx_packets_delta = d_rx_pkt;
                    entry.tx_packets_delta = d_tx_pkt;

                    // Retención de pico basada en tiempo real (3s de retención + decaimiento solo por el tiempo vencido).
                    // Usar el delta desde `window_now` evita decaer dos veces si hubo fallos previos de `/proc/net/dev`.
                    let peak_dt = entry
                        .window_now
                        .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                        .unwrap_or(iface_dt)
                        .max(0.05);
                    update_peak_hold(
                        &mut entry.rx_peak_hold_bps,
                        &mut entry.rx_peak_hold_until,
                        rx_bps,
                        now,
                        peak_dt,
                    );
                    update_peak_hold(
                        &mut entry.tx_peak_hold_bps,
                        &mut entry.tx_peak_hold_until,
                        tx_bps,
                        now,
                        peak_dt,
                    );

                    if entry.history.len() >= HISTORY_LEN {
                        entry.history.pop_front();
                    }
                    let uses_wifi = entry.uses_wifi_rules();
                    let uses_shared = entry.uses_shared_medium();
                    let speed_origin =
                        if entry.duplex == DuplexMode::Virtual && !entry.has_own_speed {
                            if entry.speed_known {
                                match &entry.inherited_speed_source {
                                    Some(src) => SampleSpeedOrigin::Inherited(src.clone()),
                                    None => SampleSpeedOrigin::PendingInherited(None),
                                }
                            } else {
                                SampleSpeedOrigin::PendingInherited(
                                    entry.inherited_speed_source.clone(),
                                )
                            }
                        } else {
                            SampleSpeedOrigin::OwnOrPhysical
                        };
                    entry.history.push_back(TrafficSample {
                        rx_bps,
                        tx_bps,
                        negotiated_bps: entry.negotiated_bps,
                        speed_known: entry.speed_known,
                        uses_wifi_rules: uses_wifi,
                        uses_shared_medium: uses_shared,
                        speed_origin,
                        dt_secs: iface_dt,
                        timestamp: Some(now),
                    });

                    entry.last_rx_bytes = rx_bytes;
                    entry.last_tx_bytes = tx_bytes;
                    entry.last_rx_packets = rx_packets;
                    entry.last_tx_packets = tx_packets;
                    entry.last_counter_ts = Some(now);
                    continue;
                }
            }

            let mut new_iface = InterfaceData::new(
                iface.to_string(),
                rx_bytes,
                tx_bytes,
                rx_packets,
                tx_packets,
            );
            new_iface.last_counter_ts = Some(now);
            new_iface.instance_id = self.next_instance_id;
            self.next_instance_id = self.next_instance_id.wrapping_add(1);
            self.interfaces.insert(iface.to_string(), new_iface);
            inserted_new = true;
        }
        let prev_len = self.interfaces.len();
        self.interfaces.retain(|name, _| seen.contains(name));
        let removed_any = self.interfaces.len() < prev_len;
        Some((inserted_new, removed_any))
    }

    fn dispatch_wifi_probe(&mut self, requested_at: BootInstant) {
        let wifi_ifaces: Vec<(String, u64)> = self
            .interfaces
            .values()
            .filter(|i| i.is_wifi && !self.wifi_probes_in_flight.contains(&i.name))
            .map(|i| (i.name.clone(), i.instance_id))
            .collect();
        for (name, instance_id) in wifi_ifaces {
            self.wifi_probes_in_flight.insert(name.clone());
            let tx = self.wifi_res_tx.clone();
            thread::spawn(move || {
                let output = run_iw_link(&name);
                let _ = tx.send(WifiProbeResult {
                    iface: name,
                    instance_id,
                    requested_at,
                    output,
                });
            });
        }
    }

    fn refresh_link_negotiation_sysfs(&mut self, sample_ts: BootInstant) {
        for iface in self.interfaces.values_mut() {
            let oper = fs::read_to_string(format!("/sys/class/net/{}/operstate", iface.name))
                .unwrap_or_default();
            let oper_trim = oper.trim();
            let sysfs_up = oper_trim == "up" || oper_trim == "unknown";

            if iface.is_wifi {
                iface.duplex = DuplexMode::HalfDuplexWifi;
                iface.is_up = resolve_wifi_is_up(&oper, None);
            } else {
                iface.is_up = sysfs_up;
                iface.has_own_speed = false;
                if !has_synthetic_speed_in_hierarchy(Path::new("/sys/class/net"), &iface.name) {
                    let speed_str =
                        fs::read_to_string(format!("/sys/class/net/{}/speed", iface.name))
                            .unwrap_or_default();
                    if let Ok(spd_mbps) = speed_str.trim().parse::<f64>() {
                        if spd_mbps > 0.0 && spd_mbps <= MAX_ISP_MBPS {
                            iface.negotiated_bps = spd_mbps * 1_000_000.0;
                            iface.tx_phy_mbps = spd_mbps;
                            iface.rx_phy_mbps = spd_mbps;
                            iface.has_own_speed = true;
                            iface.speed_known = true;
                        }
                    }
                }
                if !iface.has_own_speed && iface.duplex != DuplexMode::Virtual {
                    // Driver dejó de reportar velocidad válida: limpiar valor anterior y volver al fallback 100M
                    iface.negotiated_bps = 100_000_000.0;
                    iface.tx_phy_mbps = 0.0;
                    iface.rx_phy_mbps = 0.0;
                    iface.speed_known = false;
                }
                if iface.duplex != DuplexMode::Virtual {
                    let dup_str =
                        fs::read_to_string(format!("/sys/class/net/{}/duplex", iface.name))
                            .unwrap_or_default();
                    match dup_str.trim() {
                        "half" => iface.duplex = DuplexMode::HalfDuplexWired,
                        "full" => iface.duplex = DuplexMode::FullDuplex,
                        _ => iface.duplex = DuplexMode::Unknown,
                    }
                }
                if iface.duplex != DuplexMode::Virtual || iface.has_own_speed {
                    let uses_wifi = iface.uses_wifi_rules();
                    let uses_shared = iface.uses_shared_medium();
                    if let Some(last) = iface.history.back_mut() {
                        if last.timestamp == Some(sample_ts) {
                            last.negotiated_bps = iface.negotiated_bps;
                            last.speed_known = iface.speed_known;
                            last.uses_wifi_rules = uses_wifi;
                            last.uses_shared_medium = uses_shared;
                        }
                    }
                }
            }
        }

        self.apply_virtual_inherited_speeds(Some(sample_ts));
    }

    fn apply_wifi_link_results(
        &mut self,
        requested_at: BootInstant,
        results: Vec<(String, Option<u64>, Option<String>)>,
    ) -> bool {
        let mut changed = false;
        let mut any_newer_probe = false;
        let mut historical_wifi_updates: BTreeMap<String, (f64, bool)> = BTreeMap::new();

        for (name, expected_instance_id, output) in results {
            let Some(iface) = self.interfaces.get_mut(&name) else {
                continue;
            };
            if !iface.is_wifi {
                continue;
            }
            if let Some(exp_id) = expected_instance_id {
                if iface.instance_id != exp_id {
                    // Interfaz desconectada y reconectada con el mismo nombre: descartar respuesta vieja
                    continue;
                }
            }

            let is_newer_probe = iface
                .last_wifi_probe_ts
                .map(|prev| requested_at >= prev)
                .unwrap_or(true);

            let prev_up = iface.is_up;
            let prev_ssid = iface.ssid.clone();
            let prev_sig = iface.signal_dbm;
            let prev_tx = iface.tx_phy_mbps;
            let prev_rx = iface.rx_phy_mbps;
            let prev_neg = iface.negotiated_bps;
            let prev_sat = iface.is_saturated;

            let (new_up, new_ssid, new_signal, new_tx, new_rx, new_neg_bps, new_speed_known) =
                match output {
                    Some(text) => {
                        let first_line = text.lines().next().map(str::trim).unwrap_or("");
                        if first_line.starts_with("Not connected") {
                            let oper = fs::read_to_string(format!(
                                "/sys/class/net/{}/operstate",
                                iface.name
                            ))
                            .unwrap_or_default();
                            let up = resolve_wifi_is_up(&oper, Some(&text));
                            let ssid = if up {
                                "AP / Sin enlace STA".to_string()
                            } else {
                                "Desconectado".to_string()
                            };
                            (up, ssid, None, 0.0, 0.0, 100_000_000.0, false)
                        } else if text.trim().is_empty() {
                            (
                                iface.is_up,
                                String::new(),
                                None,
                                0.0,
                                0.0,
                                100_000_000.0,
                                false,
                            )
                        } else {
                            let oper = fs::read_to_string(format!(
                                "/sys/class/net/{}/operstate",
                                iface.name
                            ))
                            .unwrap_or_default();
                            let up = resolve_wifi_is_up(&oper, Some(&text));
                            let mut parsed_ssid = String::new();
                            let mut parsed_sig = None;
                            let mut tx_mbps = 0.0_f64;
                            let mut rx_mbps = 0.0_f64;

                            for line in text.lines() {
                                let l = line.trim();
                                if let Some(rest) = l.strip_prefix("SSID:") {
                                    parsed_ssid = decode_iw_ssid(rest.trim());
                                } else if let Some(rest) = l.strip_prefix("signal:") {
                                    let num_str = rest.split_whitespace().next().unwrap_or("");
                                    parsed_sig = num_str.parse::<i32>().ok();
                                } else if let Some(rest) = l.strip_prefix("tx bitrate:") {
                                    let parts: Vec<&str> = rest.split_whitespace().collect();
                                    if let Some(first) = parts.first() {
                                        tx_mbps = first.parse::<f64>().unwrap_or(0.0);
                                    }
                                } else if let Some(rest) = l.strip_prefix("rx bitrate:") {
                                    let parts: Vec<&str> = rest.split_whitespace().collect();
                                    if let Some(first) = parts.first() {
                                        rx_mbps = first.parse::<f64>().unwrap_or(0.0);
                                    }
                                }
                            }

                            let negotiated_mbps = tx_mbps.max(rx_mbps);
                            if negotiated_mbps > 0.0 {
                                let tx = if tx_mbps > 0.0 {
                                    tx_mbps
                                } else {
                                    negotiated_mbps
                                };
                                let rx = if rx_mbps > 0.0 {
                                    rx_mbps
                                } else {
                                    negotiated_mbps
                                };
                                (
                                    up,
                                    parsed_ssid,
                                    parsed_sig,
                                    tx,
                                    rx,
                                    negotiated_mbps * 1_000_000.0,
                                    true,
                                )
                            } else {
                                (up, parsed_ssid, parsed_sig, 0.0, 0.0, 100_000_000.0, false)
                            }
                        }
                    }
                    None => (
                        iface.is_up,
                        String::new(),
                        None,
                        0.0,
                        0.0,
                        100_000_000.0,
                        false,
                    ),
                };

            // Siempre corregir la muestra histórica de la placa física si existe en `requested_at`
            if let Some(sample) = iface
                .history
                .iter_mut()
                .rev()
                .find(|s| s.timestamp == Some(requested_at))
            {
                sample.negotiated_bps = new_neg_bps;
                sample.speed_known = new_speed_known;
            }
            // Registrar el resultado para virtuales dependientes incluso si la placa física
            // no registró muestra en `requested_at` (ej. contadores malformados en ese tick)
            historical_wifi_updates.insert(iface.name.clone(), (new_neg_bps, new_speed_known));

            // Actualizar el estado vigente siempre que esta consulta sea la más reciente recibida
            // (evita quedar congelado en fallback 100M si `iw` demora sistemáticamente >1 s)
            if is_newer_probe {
                iface.last_wifi_probe_ts = Some(requested_at);
                iface.is_up = new_up;
                iface.ssid = new_ssid;
                iface.signal_dbm = new_signal;
                iface.tx_phy_mbps = new_tx;
                iface.rx_phy_mbps = new_rx;
                iface.negotiated_bps = new_neg_bps;
                iface.speed_known = new_speed_known;
                any_newer_probe = true;

                if iface.is_up != prev_up
                    || iface.ssid != prev_ssid
                    || iface.signal_dbm != prev_sig
                    || (iface.tx_phy_mbps - prev_tx).abs() > 1e-6
                    || (iface.rx_phy_mbps - prev_rx).abs() > 1e-6
                    || (iface.negotiated_bps - prev_neg).abs() > 1.0
                    || iface.is_saturated != prev_sat
                {
                    changed = true;
                }
            }
        }

        if !historical_wifi_updates.is_empty() {
            // Propagar corrección histórica respetando explícitamente `sample.speed_origin`:
            // - `OwnOrPhysical`: nunca se sobrescribe aunque cambie la topología mientras `iw` corre.
            // - `Inherited(src)`: se corrige si `src` coincide con la placa Wi-Fi que respondió.
            // - `PendingInherited(Some(expected))`: se corrige solo si coincide con la placa esperada.
            // - `PendingInherited(None)`: sin ancestro identificable al muestrear; se conserva desconocida.
            for iface in self.interfaces.values_mut() {
                if iface.duplex == DuplexMode::Virtual {
                    if let Some(sample) = iface
                        .history
                        .iter_mut()
                        .rev()
                        .find(|s| s.timestamp == Some(requested_at))
                    {
                        let target_src: Option<&str> = match &sample.speed_origin {
                            SampleSpeedOrigin::OwnOrPhysical => None,
                            SampleSpeedOrigin::Inherited(src) => Some(src.as_str()),
                            SampleSpeedOrigin::PendingInherited(Some(expected)) => {
                                Some(expected.as_str())
                            }
                            SampleSpeedOrigin::PendingInherited(None) => None,
                        };
                        let matched = target_src.and_then(|src| {
                            historical_wifi_updates
                                .get(src)
                                .copied()
                                .map(|(bps, known)| (src.to_string(), bps, known))
                        });
                        if let Some((src, bps, known)) = matched {
                            sample.negotiated_bps = bps;
                            sample.speed_known = known;
                            sample.uses_wifi_rules = true;
                            sample.uses_shared_medium = true;
                            sample.speed_origin = SampleSpeedOrigin::Inherited(src);
                        }
                    }
                }
            }
        }
        if any_newer_probe {
            // Actualizar estado vigente de virtuales sin pisar muestras históricas de otras placas
            self.apply_virtual_inherited_speeds(None);
        }
        if !historical_wifi_updates.is_empty() || any_newer_probe {
            // Para virtuales que recién descubrieron su vínculo Wi-Fi en esta respuesta (tenían `PendingInherited`),
            // propagar la corrección histórica si su fuente actual coincide con la placa que respondió.
            for iface in self.interfaces.values_mut() {
                if iface.duplex == DuplexMode::Virtual && !iface.has_own_speed {
                    if let Some(src) = iface.inherited_speed_source.clone() {
                        if let Some(&(bps, known)) = historical_wifi_updates.get(&src) {
                            let uses_wifi = iface.uses_wifi_rules();
                            let uses_shared = iface.uses_shared_medium();
                            if let Some(sample) = iface
                                .history
                                .iter_mut()
                                .rev()
                                .find(|s| s.timestamp == Some(requested_at))
                            {
                                let can_apply = match &sample.speed_origin {
                                    SampleSpeedOrigin::PendingInherited(None) => false,
                                    SampleSpeedOrigin::PendingInherited(Some(expected)) => {
                                        expected == &src
                                    }
                                    _ => false,
                                };
                                if can_apply {
                                    sample.negotiated_bps = bps;
                                    sample.speed_known = known;
                                    sample.uses_wifi_rules = uses_wifi;
                                    sample.uses_shared_medium = uses_shared;
                                    sample.speed_origin = SampleSpeedOrigin::Inherited(src);
                                }
                            }
                        }
                    }
                }
            }
            // Recalcular saturación DESPUÉS de propagar la corrección histórica a las virtuales
            for iface in self.interfaces.values_mut() {
                let prev_sat = iface.is_saturated;
                iface.update_saturation();
                if iface.is_saturated != prev_sat {
                    changed = true;
                }
            }
        }
        changed
    }

    fn apply_virtual_inherited_speeds(&mut self, matching_ts: Option<BootInstant>) {
        // Mapa de todas las interfaces activas con velocidad propia conocida (físicas y virtuales como bond0)
        let mut known_by_name: BTreeMap<String, (f64, DuplexMode)> = BTreeMap::new();
        let mut duplex_by_name: BTreeMap<String, DuplexMode> = BTreeMap::new();
        let mut fastest_phy: Option<(String, f64, DuplexMode)> = None;
        for iface in self.interfaces.values() {
            if !iface.is_up {
                continue;
            }
            if iface.duplex != DuplexMode::Virtual {
                duplex_by_name.insert(iface.name.clone(), iface.duplex);
            }
            let valid_own = if iface.is_wifi {
                iface.speed_known && (iface.tx_phy_mbps > 0.0 || iface.rx_phy_mbps > 0.0)
            } else {
                iface.has_own_speed && iface.speed_known
            };
            if valid_own {
                known_by_name.insert(iface.name.clone(), (iface.negotiated_bps, iface.duplex));
                if iface.duplex != DuplexMode::Virtual {
                    fastest_phy = Some(match fastest_phy {
                        Some((best_name, best_bps, best_dup))
                            if best_bps >= iface.negotiated_bps =>
                        {
                            (best_name, best_bps, best_dup)
                        }
                        _ => (iface.name.clone(), iface.negotiated_bps, iface.duplex),
                    });
                }
            }
        }

        // Precalcular mapa de padres (soporta múltiples `lower_*` en bridges y bonds)
        // expandiendo también nodos intermedios excluidos de la UI (ej. `br-lan`, `docker0`)
        // presentes en `default_routes` o como padres de VLANs visibles.
        let default_routes = default_route_physical_ifaces();
        let known_names: BTreeSet<String> = self.interfaces.keys().cloned().collect();
        let mut seeds: Vec<String> = self.interfaces.keys().cloned().collect();
        for r in &default_routes {
            if !known_names.contains(r) {
                seeds.push(r.clone());
            }
        }
        let parent_map =
            build_parent_map_in_sysfs(Path::new("/sys/class/net"), &seeds, &known_names);

        // Priorizar la interfaz de la ruta por defecto (/proc/net/route y /proc/net/ipv6_route),
        // siguiendo la cadena de padres (incluyendo bridges/bonds excluidos como `br-*` con múltiples `lower_*`)
        // y descartando túneles TUN/WG. Si la ruta por defecto es física pero aún sin velocidad conocida,
        // deja la velocidad desconocida y hereda solo su dúplex (sin caer a otra placa más rápida).
        let (primary_phy, primary_duplex) = resolve_primary_phy_for_tunnels(
            &default_routes,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
            fastest_phy,
        );

        // Para interfaces virtuales:
        // - Sin speed propio: hereda velocidad y dúplex de su ancestro (o de primary_phy/primary_duplex si es túnel sin padre).
        // - Con speed propio (ej. VLAN sobre Half-Duplex/Wi-Fi): conserva su velocidad propia,
        //   pero hereda el modo dúplex del ancestro físico si posee cadena de padres.
        for iface in self.interfaces.values_mut() {
            if iface.duplex == DuplexMode::Virtual {
                let has_parents = parent_map.contains_key(&iface.name);
                let (ancestor_speed, ancestor_duplex) = if has_parents {
                    resolve_ancestors_from_parents(
                        &iface.name,
                        false,
                        &parent_map,
                        &known_by_name,
                        &duplex_by_name,
                    )
                } else {
                    (None, None)
                };

                if !iface.has_own_speed {
                    let chosen: Option<(String, f64, DuplexMode)> = if has_parents {
                        ancestor_speed
                    } else {
                        primary_phy.clone()
                    };
                    let fallback_dup = if has_parents {
                        ancestor_duplex
                    } else {
                        primary_duplex
                    };
                    let inherited_known = chosen.is_some();
                    let (inherited_src, inherited_bps, inherited_dup) = match chosen {
                        Some((src, bps, dup)) => {
                            let eff_dup = fallback_dup.or(if dup != DuplexMode::Virtual {
                                Some(dup)
                            } else {
                                None
                            });
                            (Some(src), bps, eff_dup)
                        }
                        None => {
                            // Conservar la identidad del ancestro FÍSICO esperado (no solo el padre inmediato)
                            // para `PendingInherited` (ej. `wlan.10.20 -> wlan` o `tun0` vía `br0 -> wlan`).
                            let expected_src = if has_parents {
                                find_physical_ancestor_name(
                                    &iface.name,
                                    false,
                                    &parent_map,
                                    &known_by_name,
                                    &duplex_by_name,
                                )
                            } else {
                                default_routes
                                    .iter()
                                    .filter(|n| {
                                        !is_tun_device(n)
                                            && !n.starts_with("tailscale")
                                            && !n.starts_with("tun")
                                            && !n.starts_with("wg")
                                    })
                                    .find_map(|route| {
                                        find_physical_ancestor_name(
                                            route,
                                            true,
                                            &parent_map,
                                            &known_by_name,
                                            &duplex_by_name,
                                        )
                                    })
                            };
                            (expected_src, 100_000_000.0, fallback_dup)
                        }
                    };

                    iface.negotiated_bps = inherited_bps;
                    iface.tx_phy_mbps = if inherited_known {
                        inherited_bps / 1_000_000.0
                    } else {
                        0.0
                    };
                    iface.rx_phy_mbps = if inherited_known {
                        inherited_bps / 1_000_000.0
                    } else {
                        0.0
                    };
                    iface.speed_known = inherited_known;
                    iface.inherited_duplex = inherited_dup;
                    iface.inherited_speed_source = inherited_src;
                } else {
                    iface.inherited_duplex = ancestor_duplex;
                    iface.inherited_speed_source = None;
                }

                let uses_wifi = iface.uses_wifi_rules();
                let uses_shared = iface.uses_shared_medium();
                if let Some(req_ts) = matching_ts {
                    if let Some(sample) = iface
                        .history
                        .iter_mut()
                        .rev()
                        .find(|s| s.timestamp == Some(req_ts))
                    {
                        sample.negotiated_bps = iface.negotiated_bps;
                        sample.speed_known = iface.speed_known;
                        sample.uses_wifi_rules = uses_wifi;
                        sample.uses_shared_medium = uses_shared;
                        sample.speed_origin = if iface.has_own_speed {
                            SampleSpeedOrigin::OwnOrPhysical
                        } else if iface.speed_known {
                            match &iface.inherited_speed_source {
                                Some(src) => SampleSpeedOrigin::Inherited(src.clone()),
                                None => SampleSpeedOrigin::PendingInherited(None),
                            }
                        } else {
                            SampleSpeedOrigin::PendingInherited(
                                iface.inherited_speed_source.clone(),
                            )
                        };
                    }
                }
            }
        }
    }
}

/// Lee `/proc/net/route` (IPv4) y `/proc/net/ipv6_route` (IPv6) sin subprocesos y devuelve
/// las interfaces con ruta por defecto (`0.0.0.0/0` y `::/0`) activas (`RTF_UP`), priorizando
/// IPv4 por menor métrica seguido de IPv6 por menor métrica (para que una ruta IPv4 en un túnel
/// virtual no impida resolver una ruta IPv6 física válida).
#[cfg(not(windows))]
fn default_route_physical_ifaces() -> Vec<String> {
    let mut v4_routes: Vec<(u32, String)> = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/net/route") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            // Destino 00000000 Y máscara 00000000 (evita falsos positivos con rutas 0.0.0.0/1 de VPNs)
            if cols.len() >= 8 && cols[1] == "00000000" && cols[7] == "00000000" {
                let flags = u32::from_str_radix(cols[3], 16).unwrap_or(0);
                if flags & 0x1 != 0 {
                    let metric = cols[6].parse::<u32>().unwrap_or(u32::MAX);
                    v4_routes.push((metric, cols[0].to_string()));
                }
            }
        }
    }
    v4_routes.sort_by_key(|(m, _)| *m);

    let mut v6_routes: Vec<(u32, String)> = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/net/ipv6_route") {
        for line in text.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 10 && cols[0] == "00000000000000000000000000000000" && cols[1] == "00"
            {
                let flags = u32::from_str_radix(cols[8], 16).unwrap_or(0);
                if flags & 0x1 != 0 {
                    let metric = u32::from_str_radix(cols[5], 16).unwrap_or(u32::MAX);
                    v6_routes.push((metric, cols[9].to_string()));
                }
            }
        }
    }
    v6_routes.sort_by_key(|(m, _)| *m);

    let mut out = Vec::with_capacity(v4_routes.len() + v6_routes.len());
    for (_, name) in v4_routes.into_iter().chain(v6_routes) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Resuelve las interfaces inferiores (padres) vía `<sysfs_root>/<iface>/lower_*`
/// (soportando múltiples miembros en bridges y bonds) o, como respaldo, por `rsplit_once('.')`
/// solo si no es TUN/TAP y el padre existe en `known_ifaces` o `sysfs_root`.
#[cfg(not(windows))]
pub(crate) fn resolve_parent_ifaces_in_sysfs(
    sysfs_root: &Path,
    name: &str,
    known_ifaces: Option<&BTreeSet<String>>,
) -> Vec<String> {
    if sysfs_root.join(name).join("tun_flags").exists() {
        return Vec::new();
    }
    let iface_dir = sysfs_root.join(name);
    if let Ok(entries) = fs::read_dir(&iface_dir) {
        let mut lowers = Vec::new();
        for entry in entries.flatten() {
            if let Some(fname) = entry.file_name().to_str() {
                if let Some(parent) = fname.strip_prefix("lower_") {
                    lowers.push(parent.to_string());
                }
            }
        }
        if !lowers.is_empty() {
            lowers.sort();
            return lowers;
        }
    }
    if let Ok(entries) = fs::read_dir(iface_dir.join("brif")) {
        let mut ports = Vec::new();
        for entry in entries.flatten() {
            if let Some(fname) = entry.file_name().to_str() {
                ports.push(fname.to_string());
            }
        }
        if !ports.is_empty() {
            ports.sort();
            return ports;
        }
    }
    if let Some((prefix, suffix)) = name.rsplit_once('.') {
        if !prefix.is_empty() && !suffix.is_empty() {
            let parent_exists = match known_ifaces {
                Some(set) => set.contains(prefix) || sysfs_root.join(prefix).exists(),
                None => true,
            };
            if parent_exists {
                return vec![prefix.to_string()];
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
#[cfg(not(windows))]
pub(crate) fn resolve_parent_ifaces(
    name: &str,
    known_ifaces: Option<&BTreeSet<String>>,
) -> Vec<String> {
    resolve_parent_ifaces_in_sysfs(Path::new("/sys/class/net"), name, known_ifaces)
}

/// Construye el mapa de padres expandiendo recursivamente desde `seeds` (interfaces visibles + rutas por defecto),
/// permitiendo atravesar interfaces excluidas de la UI (como `br-*` o `docker*`) hasta profundidad 8.
#[cfg(not(windows))]
pub(crate) fn build_parent_map_in_sysfs(
    sysfs_root: &Path,
    seeds: &[String],
    known_ifaces: &BTreeSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let mut parent_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut frontier: Vec<String> = Vec::new();
    for s in seeds {
        if visited.insert(s.clone()) {
            frontier.push(s.clone());
        }
    }
    for _ in 0..8 {
        if frontier.is_empty() {
            break;
        }
        let mut next_frontier: Vec<String> = Vec::new();
        for cur in &frontier {
            let parents = resolve_parent_ifaces_in_sysfs(sysfs_root, cur, Some(known_ifaces));
            if !parents.is_empty() {
                for p in &parents {
                    if visited.insert(p.clone()) {
                        next_frontier.push(p.clone());
                    }
                }
                parent_map.insert(cur.clone(), parents);
            }
        }
        frontier = next_frontier;
    }
    parent_map
}

/// Recorre la jerarquía de interfaces inferiores (`parent_map`, por niveles hasta profundidad 8)
/// y devuelve `(mejor_velocidad_conocida, duplex_fisico)` eligiendo el miembro activo más rápido
/// cuando un bridge o bond tiene múltiples `lower_*` y resolviendo el dúplex desde la misma rama ganadora.
#[cfg(not(windows))]
pub(crate) fn resolve_ancestors_from_parents(
    start: &str,
    include_start: bool,
    parent_map: &BTreeMap<String, Vec<String>>,
    known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
    duplex_by_name: &BTreeMap<String, DuplexMode>,
) -> (Option<(String, f64, DuplexMode)>, Option<DuplexMode>) {
    fn find_physical_duplex(
        root: &str,
        include_root: bool,
        parent_map: &BTreeMap<String, Vec<String>>,
        known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
        duplex_by_name: &BTreeMap<String, DuplexMode>,
    ) -> Option<DuplexMode> {
        fn recurse(
            node: &str,
            include_node: bool,
            depth: usize,
            path_visited: &mut BTreeSet<String>,
            parent_map: &BTreeMap<String, Vec<String>>,
            known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
            duplex_by_name: &BTreeMap<String, DuplexMode>,
        ) -> Option<(f64, DuplexMode)> {
            if depth > 8 {
                return None;
            }
            if include_node {
                if let Some(&dup) = duplex_by_name.get(node) {
                    let score = known_by_name.get(node).map(|(b, _)| *b).unwrap_or(0.0);
                    return Some((score, dup));
                }
            }
            let parents = parent_map.get(node)?;
            let mut best: Option<(f64, DuplexMode)> = None;
            for p in parents {
                if path_visited.insert(p.clone()) {
                    if let Some(cand) = recurse(
                        p,
                        true,
                        depth + 1,
                        path_visited,
                        parent_map,
                        known_by_name,
                        duplex_by_name,
                    ) {
                        let take = match best {
                            Some((cur_score, _)) => cand.0 > cur_score,
                            None => true,
                        };
                        if take {
                            best = Some(cand);
                        }
                    }
                    path_visited.remove(p);
                }
            }
            best
        }

        let mut path_visited: BTreeSet<String> = BTreeSet::new();
        path_visited.insert(root.to_string());
        recurse(
            root,
            include_root,
            0,
            &mut path_visited,
            parent_map,
            known_by_name,
            duplex_by_name,
        )
        .map(|(_, d)| d)
    }

    fn resolve_speed_by_branch(
        node: &str,
        include_node: bool,
        depth: usize,
        path_visited: &mut BTreeSet<String>,
        parent_map: &BTreeMap<String, Vec<String>>,
        known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
    ) -> Option<(String, f64, DuplexMode)> {
        if depth > 8 {
            return None;
        }
        if include_node {
            if let Some(&(bps, dup)) = known_by_name.get(node) {
                // Cada rama se detiene en su ancestro conocido más cercano (ej. bond0 2G sobre eth0/eth1)
                return Some((node.to_string(), bps, dup));
            }
        }
        let parents = parent_map.get(node)?;
        let mut best: Option<(String, f64, DuplexMode)> = None;
        for p in parents {
            if path_visited.insert(p.clone()) {
                if let Some(cand) = resolve_speed_by_branch(
                    p,
                    true,
                    depth + 1,
                    path_visited,
                    parent_map,
                    known_by_name,
                ) {
                    let take = match &best {
                        Some((_, cur_bps, _)) => cand.1 > *cur_bps,
                        None => true,
                    };
                    if take {
                        best = Some(cand);
                    }
                }
                path_visited.remove(p);
            }
        }
        best
    }

    let mut path_visited: BTreeSet<String> = BTreeSet::new();
    path_visited.insert(start.to_string());
    let best_speed = resolve_speed_by_branch(
        start,
        include_start,
        0,
        &mut path_visited,
        parent_map,
        known_by_name,
    );

    // Resolver el dúplex físico exclusivamente desde la rama del nodo ganador de velocidad
    // (si esa rama no tiene ancestro físico resoluble, se deja en None para no mezclar con otra placa).
    // Solo se busca desde `start` cuando ninguna rama tiene velocidad conocida todavía.
    let phys_duplex = match &best_speed {
        Some((src, _, _)) => {
            find_physical_duplex(src, true, parent_map, known_by_name, duplex_by_name)
        }
        None => find_physical_duplex(
            start,
            include_start,
            parent_map,
            known_by_name,
            duplex_by_name,
        ),
    };

    (best_speed, phys_duplex)
}

/// Resuelve el nombre del ancestro físico real (presente en `duplex_by_name`) recorriendo todas las ramas
/// de `parent_map` hasta profundidad 8 (ej. `wlan.10.20 -> wlan.10 -> wlan`, o `br0 -> wlan`).
#[cfg(not(windows))]
pub(crate) fn find_physical_ancestor_name(
    root: &str,
    include_root: bool,
    parent_map: &BTreeMap<String, Vec<String>>,
    known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
    duplex_by_name: &BTreeMap<String, DuplexMode>,
) -> Option<String> {
    fn recurse(
        node: &str,
        include_node: bool,
        depth: usize,
        path_visited: &mut BTreeSet<String>,
        parent_map: &BTreeMap<String, Vec<String>>,
        known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
        duplex_by_name: &BTreeMap<String, DuplexMode>,
    ) -> Option<(f64, String)> {
        if depth > 8 {
            return None;
        }
        if include_node && duplex_by_name.contains_key(node) {
            let score = known_by_name.get(node).map(|(b, _)| *b).unwrap_or(0.0);
            return Some((score, node.to_string()));
        }
        let parents = parent_map.get(node)?;
        let mut best: Option<(f64, String)> = None;
        for p in parents {
            if path_visited.insert(p.clone()) {
                if let Some(cand) = recurse(
                    p,
                    true,
                    depth + 1,
                    path_visited,
                    parent_map,
                    known_by_name,
                    duplex_by_name,
                ) {
                    let take = match &best {
                        Some((cur_score, _)) => cand.0 > *cur_score,
                        None => true,
                    };
                    if take {
                        best = Some(cand);
                    }
                }
                path_visited.remove(p);
            }
        }
        best
    }

    let mut path_visited: BTreeSet<String> = BTreeSet::new();
    path_visited.insert(root.to_string());
    recurse(
        root,
        include_root,
        0,
        &mut path_visited,
        parent_map,
        known_by_name,
        duplex_by_name,
    )
    .map(|(_, name)| name)
}

/// Resuelve `(velocidad_conocida, duplex_fisico)` para túneles sin padre a partir de las rutas por defecto
/// y, si no existe ninguna ruta física utilizable, cae a `fastest_phy`.
/// Si la ruta por defecto apunta a una interfaz física activa sin velocidad conocida, deja la velocidad
/// como `None` (fallback desconocido) y hereda únicamente su dúplex, sin caer a otra placa más rápida.
#[cfg(not(windows))]
pub(crate) fn resolve_primary_phy_for_tunnels(
    default_routes: &[String],
    parent_map: &BTreeMap<String, Vec<String>>,
    known_by_name: &BTreeMap<String, (f64, DuplexMode)>,
    duplex_by_name: &BTreeMap<String, DuplexMode>,
    fastest_phy: Option<(String, f64, DuplexMode)>,
) -> (Option<(String, f64, DuplexMode)>, Option<DuplexMode>) {
    for name in default_routes {
        if is_tun_device(name)
            || name.starts_with("tailscale")
            || name.starts_with("tun")
            || name.starts_with("wg")
        {
            continue;
        }
        let (speed_hit, phys_dup) =
            resolve_ancestors_from_parents(name, true, parent_map, known_by_name, duplex_by_name);
        if let Some((src, bps, dup)) = speed_hit {
            let eff_dup = phys_dup.or(if dup != DuplexMode::Virtual {
                Some(dup)
            } else {
                None
            });
            return (Some((src, bps, eff_dup.unwrap_or(dup))), eff_dup);
        }
        if phys_dup.is_some() {
            return (None, phys_dup);
        }
    }
    let fallback_dup = fastest_phy
        .as_ref()
        .map(|(_, _, d)| *d)
        .filter(|d| *d != DuplexMode::Virtual);
    (fastest_phy, fallback_dup)
}

/// Parsea el contenido en bytes de `/proc/net/dev` línea a línea, descartando de forma aislada
/// cualquier línea con nombre de interfaz no UTF-8 válido sin invalidar el resto de las interfaces.
/// Para interfaces presentes con contadores malformados devuelve `None` para conservar su historial.
#[cfg(not(windows))]
pub(crate) type ProcNetDevCounters = (u64, u64, u64, u64);

#[cfg(not(windows))]
pub(crate) fn parse_proc_net_dev_bytes(
    raw: &[u8],
) -> Option<Vec<(String, Option<ProcNetDevCounters>)>> {
    if !raw.ends_with(b"\n") {
        return None;
    }
    let mut lines = raw.split(|&b| b == b'\n');
    let hdr1 = std::str::from_utf8(lines.next()?).ok()?;
    let hdr2 = std::str::from_utf8(lines.next()?).ok()?;
    if !hdr1.contains('|') || !hdr2.contains('|') {
        return None;
    }
    let mut out = Vec::new();
    let mut saw_any_iface_line = false;
    for line_bytes in lines {
        let Ok(line) = std::str::from_utf8(line_bytes) else {
            continue;
        };
        let Some((iface_raw, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_raw.trim();
        if iface.is_empty() {
            continue;
        }
        saw_any_iface_line = true;
        if iface == "lo"
            || iface.starts_with("veth")
            || iface.starts_with("br-")
            || iface.starts_with("docker")
        {
            continue;
        }
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() < 10 {
            out.push((iface.to_string(), None));
            continue;
        }
        let counters = match (
            cols[0].parse::<u64>(),
            cols[1].parse::<u64>(),
            cols[8].parse::<u64>(),
            cols[9].parse::<u64>(),
        ) {
            (Ok(rx_bytes), Ok(rx_packets), Ok(tx_bytes), Ok(tx_packets)) => {
                Some((rx_bytes, rx_packets, tx_bytes, tx_packets))
            }
            _ => None,
        };
        out.push((iface.to_string(), counters));
    }
    if !saw_any_iface_line {
        return None;
    }
    Some(out)
}

#[cfg(not(windows))]
fn parse_ss_users_field(proc_str: &str) -> (String, Option<u32>) {
    let mut comm = "desconocido".to_string();
    let mut search_slice = proc_str;
    if let Some(start) = proc_str.find("((\"") {
        let after_open = &proc_str[start + 3..];
        if let Some(end) = after_open.find('"') {
            comm = after_open[..end].to_string();
            search_slice = &after_open[end + 1..];
        }
    }
    let pid = search_slice
        .find(",pid=")
        .map(|i| i + 5)
        .or_else(|| search_slice.find("pid=").map(|i| i + 4))
        .and_then(|offset| {
            let rest = &search_slice[offset..];
            let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            num_str.parse::<u32>().ok()
        });
    (comm, pid)
}

#[cfg(not(windows))]
fn read_iface_ifindex(name: &str) -> Option<u32> {
    fs::read_to_string(format!("/sys/class/net/{}/ifindex", name))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}

#[cfg(not(windows))]
fn is_tun_device(name: &str) -> bool {
    Path::new(&format!("/sys/class/net/{}/tun_flags", name)).exists()
}

/// Detecta si una interfaz en `sysfs_root` corresponde a un dispositivo con velocidad sintética
/// de 10 Gbps (TUN/TAP con `tun_flags` o `veth`, incluyendo `veth` con nombre personalizado).
#[cfg(not(windows))]
fn is_synthetic_speed_device_in_sysfs(sysfs_root: &Path, name: &str) -> bool {
    let iface_dir = sysfs_root.join(name);
    if iface_dir.join("tun_flags").exists() || name.starts_with("veth") {
        return true;
    }
    if let Ok(uevent) = fs::read_to_string(iface_dir.join("uevent")) {
        if uevent.lines().any(|l| l.trim() == "DEVTYPE=veth") {
            return true;
        }
    }
    // Heurística para veth con nombre personalizado (ej. contenedores LXC/Podman):
    // interfaz virtual sin device/bridge/bonding/lower_* cuyo `iflink` apunta a otro índice (`!= ifindex`).
    if iface_dir.is_dir()
        && !name.contains('.')
        && !iface_dir.join("device").exists()
        && !iface_dir.join("bridge").exists()
        && !iface_dir.join("bonding").exists()
    {
        let has_lower = fs::read_dir(&iface_dir)
            .ok()
            .map(|rd| {
                rd.flatten().any(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|s| s.starts_with("lower_"))
                })
            })
            .unwrap_or(false);
        if !has_lower {
            let ifindex = fs::read_to_string(iface_dir.join("ifindex"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            let iflink = fs::read_to_string(iface_dir.join("iflink"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            if let (Some(idx), Some(lnk)) = (ifindex, iflink) {
                if idx != lnk {
                    return true;
                }
            }
        }
    }
    false
}

/// Comprueba recursivamente (hasta profundidad 8) si `name` o alguno de sus puertos/ancestros inferiores
/// (`lower_*` o `brif/*`, ej. `br0.10 -> br0 -> vnet0` o `lxdbr0 -> veth*`) es un dispositivo TUN/TAP o `veth`,
/// cuya velocidad sintética de 10 Gbps contaminaría `/sys/class/net/<iface>/speed`.
#[cfg(not(windows))]
pub(crate) fn has_synthetic_speed_in_hierarchy(sysfs_root: &Path, name: &str) -> bool {
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut frontier: Vec<String> = vec![name.to_string()];
    visited.insert(name.to_string());

    for _ in 0..=8 {
        if frontier.is_empty() {
            break;
        }
        let mut next_frontier: Vec<String> = Vec::new();
        for cur in &frontier {
            if is_synthetic_speed_device_in_sysfs(sysfs_root, cur) {
                return true;
            }
            let cur_dir = sysfs_root.join(cur);
            if let Ok(entries) = fs::read_dir(&cur_dir) {
                for entry in entries.flatten() {
                    if let Some(fname) = entry.file_name().to_str() {
                        if let Some(port) = fname.strip_prefix("lower_") {
                            if visited.insert(port.to_string()) {
                                next_frontier.push(port.to_string());
                            }
                        }
                    }
                }
            }
            if let Ok(entries) = fs::read_dir(cur_dir.join("brif")) {
                for entry in entries.flatten() {
                    if let Some(port) = entry.file_name().to_str() {
                        if visited.insert(port.to_string()) {
                            next_frontier.push(port.to_string());
                        }
                    }
                }
            }
        }
        frontier = next_frontier;
    }
    false
}

/// Decodifica secuencias escapadas `\xHH` y `\\` que imprime `iw` para SSIDs con UTF-8 (ñ, tildes, emojis)
#[cfg(not(windows))]
fn decode_iw_ssid(raw: &str) -> String {
    let src = raw.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'\\' && i + 1 < src.len() {
            if src[i + 1] == b'x' && i + 3 < src.len() {
                if let Ok(hex_str) = std::str::from_utf8(&src[i + 2..i + 4]) {
                    if let Ok(byte) = u8::from_str_radix(hex_str, 16) {
                        out.push(byte);
                        i += 4;
                        continue;
                    }
                }
            } else if src[i + 1] == b'\\' {
                out.push(b'\\');
                i += 2;
                continue;
            }
        }
        out.push(src[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn visible_top_processes<'a>(
    procs: &'a [ProcessNetInfo],
    filter_iface: Option<&str>,
) -> Vec<&'a ProcessNetInfo> {
    procs
        .iter()
        .filter(|p| match filter_iface {
            Some(name) => p.ifaces.iter().any(|i| i == name),
            None => true,
        })
        .take(4)
        .collect()
}

pub fn ordered_interfaces_from(
    interfaces: &BTreeMap<String, InterfaceData>,
    show_inactive: bool,
) -> Vec<&InterfaceData> {
    let mut list: Vec<&InterfaceData> = interfaces
        .values()
        .filter(|i| show_inactive || i.is_up)
        .collect();

    list.sort_by(|a, b| {
        let prio = |i: &InterfaceData| -> u8 {
            if i.is_up && i.duplex != DuplexMode::Virtual {
                0
            } else if i.is_up {
                1
            } else {
                2
            }
        };
        prio(a).cmp(&prio(b)).then_with(|| a.name.cmp(&b.name))
    });
    list
}

#[cfg(not(windows))]
enum CmdRunOutcome {
    Success(String),
    NotFound,
    Failed,
}

#[cfg(not(windows))]
fn run_command_with_timeout(bin: &str, args: &[&str], timeout: Duration) -> CmdRunOutcome {
    let mut child = match Command::new(bin)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(err) if err.kind() == ErrorKind::NotFound => return CmdRunOutcome::NotFound,
        Err(_) => return CmdRunOutcome::Failed,
    };

    let (out_tx, out_rx) = mpsc::channel::<std::io::Result<Vec<u8>>>();
    if let Some(mut out) = child.stdout.take() {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let res = out.read_to_end(&mut buf).map(|_| buf);
            let _ = out_tx.send(res);
        });
    } else {
        let _ = out_tx.send(Ok(Vec::new()));
    }

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return CmdRunOutcome::Failed;
                }
                let remaining = timeout.saturating_sub(start.elapsed());
                match out_rx.recv_timeout(remaining) {
                    Ok(Ok(bytes)) => {
                        return CmdRunOutcome::Success(
                            String::from_utf8_lossy(&bytes).into_owned(),
                        );
                    }
                    _ => return CmdRunOutcome::Failed,
                }
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return CmdRunOutcome::Failed;
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return CmdRunOutcome::Failed;
            }
        }
    }
}

#[cfg(not(windows))]
fn query_ip_map() -> (bool, BTreeMap<String, Vec<String>>) {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    match run_command_with_timeout("ip", &["-o", "addr", "show"], PROBE_CMD_TIMEOUT) {
        CmdRunOutcome::Success(text) => {
            for line in text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                // Formato: "2: wlp3s0    inet 192.168.1.10/24 ..." o "5: vlan10@eth0 inet ..."
                if parts.len() >= 4 && (parts[2] == "inet" || parts[2] == "inet6") {
                    let iface = parts[1].split('@').next().unwrap_or(parts[1]).to_string();
                    let ip = parts[3].split('/').next().unwrap_or("").to_string();
                    if !ip.is_empty() {
                        let entry = map.entry(ip).or_default();
                        if !entry.contains(&iface) {
                            entry.push(iface);
                        }
                    }
                }
            }
            (true, map)
        }
        _ => (false, map),
    }
}

#[cfg(not(windows))]
fn query_ss_processes(
    ip_to_ifaces: &BTreeMap<String, Vec<String>>,
) -> (ProcessQueryStatus, Vec<ProcessNetInfo>) {
    let text = match run_command_with_timeout("ss", &["-tupn"], PROBE_CMD_TIMEOUT) {
        CmdRunOutcome::Success(s) => s,
        CmdRunOutcome::NotFound => return (ProcessQueryStatus::SsMissing, Vec::new()),
        CmdRunOutcome::Failed => return (ProcessQueryStatus::SsFailed, Vec::new()),
    };

    let mut list = Vec::new();
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 {
            continue;
        }
        let proto = parts[0].to_string();
        let state = parts[1].to_string();
        let recv_q = parts[2].parse::<u64>().unwrap_or(0);
        let send_q = parts[3].parse::<u64>().unwrap_or(0);
        let local = parts[4].to_string();
        let peer = parts[5].to_string();

        let mut comm = "desconocido".to_string();
        let mut pid = None;

        if parts.len() >= 7 {
            let proc_str = parts[6..].join(" ");
            let (parsed_comm, parsed_pid) = parse_ss_users_field(&proc_str);
            comm = parsed_comm;
            pid = parsed_pid;
        }

        let ifaces = resolve_local_ifaces(&local, ip_to_ifaces);
        if is_loopback_socket(&local, &ifaces) {
            continue;
        }

        list.push(ProcessNetInfo {
            proto,
            pid,
            comm,
            local,
            peer,
            state,
            ifaces,
            queue_bytes: recv_q.saturating_add(send_q),
        });
    }

    // Ordenar: primero ESTAB, luego mayor cola activa (Recv-Q + Send-Q), luego con PID, luego alfabético
    list.sort_by(|a, b| {
        let a_estab = a.state == "ESTAB";
        let b_estab = b.state == "ESTAB";
        b_estab
            .cmp(&a_estab)
            .then_with(|| b.queue_bytes.cmp(&a.queue_bytes))
            .then_with(|| b.pid.is_some().cmp(&a.pid.is_some()))
            .then_with(|| a.comm.cmp(&b.comm))
    });

    (ProcessQueryStatus::Ready, list)
}

pub(crate) fn is_loopback_socket(local: &str, ifaces: &[String]) -> bool {
    if !ifaces.is_empty() && ifaces.iter().all(|i| i == "lo") {
        return true;
    }
    let ip_part = if let Some(rest) = local.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        local.rsplit_once(':').map(|(ip, _)| ip).unwrap_or(local)
    };
    let ip_clean = ip_part.split('%').next().unwrap_or(ip_part);
    let ip_norm = ip_clean.strip_prefix("::ffff:").unwrap_or(ip_clean);
    ip_norm == "::1" || ip_norm.starts_with("127.")
}

#[cfg(not(windows))]
fn run_iw_link(iface_name: &str) -> Option<String> {
    for bin in ["iw", "/usr/sbin/iw", "/sbin/iw"] {
        match run_command_with_timeout(bin, &["dev", iface_name, "link"], PROBE_CMD_TIMEOUT) {
            CmdRunOutcome::Success(out) => return Some(out),
            CmdRunOutcome::NotFound => continue,
            CmdRunOutcome::Failed => return None,
        }
    }
    None
}

pub(crate) fn resolve_local_ifaces(
    local: &str,
    ip_to_ifaces: &BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    // Quitar el puerto final (ej. "192.168.1.10:54321" o "[fe80::1%wlp3s0]:1234")
    let host = local.rsplit_once(':').map(|(h, _)| h).unwrap_or(local);
    let host = host.trim_start_matches('[').trim_end_matches(']');

    if let Some((ip_part, iface_part)) = host.split_once('%') {
        if !iface_part.is_empty() {
            return vec![iface_part.to_string()];
        }
        let clean = ip_part.strip_prefix("::ffff:").unwrap_or(ip_part);
        return ip_to_ifaces.get(clean).cloned().unwrap_or_default();
    }

    let clean = host.strip_prefix("::ffff:").unwrap_or(host);
    ip_to_ifaces.get(clean).cloned().unwrap_or_default()
}

pub fn format_bps(bps: f64) -> String {
    if bps >= 999_995_000.0 {
        format!("{:.2} Gbps", bps / 1_000_000_000.0)
    } else if bps >= 999_950.0 {
        format!("{:.2} Mbps", bps / 1_000_000.0)
    } else if bps >= 999.5 {
        format!("{:.1} Kbps", bps / 1_000.0)
    } else {
        format!("{:.0} bps", bps)
    }
}

/// Clasifica si una interfaz corresponde a radio Wi-Fi física.
/// Las VLAN/subinterfaces (ej. `wlp3s0.10`) carecen de `/wireless`, `/phy80211` y `/device`,
/// por lo que no se tratan como Wi-Fi y heredan la velocidad como interfaces virtuales.
#[cfg(not(windows))]
pub(crate) fn classify_is_wifi(
    name: &str,
    has_wireless: bool,
    has_phy80211: bool,
    has_hw_device: bool,
) -> bool {
    if has_wireless || has_phy80211 {
        return true;
    }
    has_hw_device && name.starts_with("wl") && !name.contains('.') && !name.contains('@')
}

/// Decide si una interfaz Wi-Fi está activa (`is_up`) combinando `operstate` de sysfs
/// y la salida opcional de `iw dev <iface> link`.
/// - En modo AP/hotspot, `iw link` devuelve "Not connected" pero `operstate` es "up",
///   por lo que debe permanecer activa sin parpadear ni ocultarse.
/// - En estado `dormant`, la interfaz aún no pasa tráfico L3 y se mantiene `false` de forma
///   consistente entre `sysfs` e `iw` para evitar parpadeos cada 3 s.
#[cfg(not(windows))]
pub(crate) fn resolve_wifi_is_up(operstate: &str, iw_output: Option<&str>) -> bool {
    let oper_trim = operstate.trim();
    if oper_trim == "dormant" {
        return false;
    }
    let sysfs_up = oper_trim == "up" || oper_trim == "unknown";
    match iw_output {
        Some(text) => {
            let first_line = text.lines().next().map(str::trim).unwrap_or("");
            if first_line.starts_with("Not connected") || text.trim().is_empty() {
                sysfs_up
            } else if oper_trim.is_empty() {
                true
            } else {
                sysfs_up
            }
        }
        None => sysfs_up,
    }
}

pub(crate) fn update_peak_hold(
    peak_bps: &mut f64,
    hold_until: &mut Option<BootInstant>,
    cur_bps: f64,
    now: BootInstant,
    dt: f64,
) {
    if cur_bps >= *peak_bps {
        *peak_bps = cur_bps;
        *hold_until = Some(now + Duration::from_secs(3));
    } else if let Some(until) = *hold_until {
        if now >= until {
            let decay_secs = now.duration_since(until).as_secs_f64().min(dt.max(0.0));
            let decay = 0.90_f64.powf(decay_secs);
            let decayed = *peak_bps * decay;
            if cur_bps >= decayed {
                *peak_bps = cur_bps;
                *hold_until = if cur_bps > 0.0 {
                    Some(now + Duration::from_secs(3))
                } else {
                    None
                };
            } else {
                *peak_bps = decayed;
            }
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn test_wifi_ap_hotspot_is_up_decision() {
        // Modo AP/hotspot: iw responde "Not connected.\n" pero operstate es "up"
        assert!(
            resolve_wifi_is_up("up\n", Some("Not connected.\n")),
            "Wi-Fi en modo AP/hotspot debe seguir UP tras respuesta de iw"
        );
        assert!(
            resolve_wifi_is_up("up\n", None),
            "Wi-Fi en modo AP/hotspot debe seguir UP tras refresco de sysfs"
        );
        assert!(
            resolve_wifi_is_up("unknown\n", Some("Not connected.\n")),
            "operstate unknown con Not connected debe considerarse UP"
        );

        // Cliente Wi-Fi realmente desconectado: operstate es "down"
        assert!(
            !resolve_wifi_is_up("down\n", Some("Not connected.\n")),
            "Wi-Fi con operstate down y Not connected debe quedar DOWN"
        );
        assert!(
            !resolve_wifi_is_up("down\n", None),
            "Wi-Fi con operstate down en refresco sysfs debe quedar DOWN"
        );

        // Cliente Wi-Fi conectado normalmente
        assert!(
            resolve_wifi_is_up(
                "up\n",
                Some("Connected to aa:bb:cc:dd:ee:ff (on wlp3s0)\n\tSSID: Casa\n")
            ),
            "Wi-Fi conectada debe quedar UP"
        );
    }

    #[test]
    fn test_windowed_time_weighted_stats_and_autoscale() {
        let mut iface = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        iface.duplex = DuplexMode::FullDuplex;
        iface.history.clear();

        let t0 = BootInstant::now();
        // Muestra fuera de ventana (>300 s antes de t_end): no debe afectar Máx, Prom ni AutoScale
        iface.history.push_back(TrafficSample {
            rx_bps: 500_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t0),
        });
        // Muestra de 1 s a 100 Mbps (edad 9 s respecto a t_end)
        iface.history.push_back(TrafficSample {
            rx_bps: 100_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t0 + Duration::from_secs(305)),
        });
        // Muestra de 9 s a 0 Mbps (edad 0 s respecto a t_end = t0 + 314s)
        iface.history.push_back(TrafficSample {
            rx_bps: 0.0,
            tx_bps: 0.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 9.0,
            timestamp: Some(t0 + Duration::from_secs(314)),
        });

        let (rx_max, rx_avg, rx_cur) = iface.stats_rx();
        assert!((rx_max - 100_000_000.0).abs() < 1.0, "rx_max={rx_max}");
        // Promedio ponderado: (100M * 1s + 0 * 9s) / 10s = 10M (no 50M)
        assert!((rx_avg - 10_000_000.0).abs() < 1.0, "rx_avg={rx_avg}");
        assert!((rx_cur - 0.0).abs() < 1e-6);

        // AutoScale también debe excluir el pico de 500M que quedó a 314 s
        let auto_ceil = iface.effective_ceiling_bps(ScaleMode::AutoScale);
        assert!(
            (auto_ceil - 115_000_000.0).abs() < 1.0,
            "auto_ceil={auto_ceil} (esperado 115 Mbps)"
        );
    }

    #[test]
    fn test_peak_hold_decay_after_delay() {
        let t0 = BootInstant::now();
        let mut peak = 0.0;
        let mut until = None;

        // Pico inicial de 100 Mbps en t0 -> retenido hasta t0 + 3 s
        update_peak_hold(&mut peak, &mut until, 100_000_000.0, t0, 1.0);
        assert!((peak - 100_000_000.0).abs() < 1.0);

        // Demora de 4 s con tráfico 0: solo 1 s después de vencer la retención -> 100M * 0.90^1 = 90M
        update_peak_hold(&mut peak, &mut until, 0.0, t0 + Duration::from_secs(4), 4.0);
        assert!(
            (peak - 90_000_000.0).abs() < 1.0,
            "peak={peak} (esperado 90 Mbps, no 65.61 Mbps)"
        );

        // Si en t0 + 5 s el tráfico actual (85M) supera el valor decaído (90M * 0.90 = 81M),
        // se acopla a 85M y debe renovar la retención por 3 s (no caer enseguida en t0 + 6 s).
        update_peak_hold(
            &mut peak,
            &mut until,
            85_000_000.0,
            t0 + Duration::from_secs(5),
            1.0,
        );
        assert!((peak - 85_000_000.0).abs() < 1.0);
        update_peak_hold(&mut peak, &mut until, 0.0, t0 + Duration::from_secs(6), 1.0);
        assert!(
            (peak - 85_000_000.0).abs() < 1.0,
            "Tras acoplarse a 85 Mbps debe sostenerlo 3 s (peak={peak})"
        );
    }

    #[test]
    fn test_saturation_respects_speed_known_and_duplex() {
        let now = BootInstant::now();
        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        wifi.negotiated_bps = 100_000_000.0;
        wifi.speed_known = false;
        wifi.last_sample_valid = true;
        wifi.history.push_back(TrafficSample {
            rx_bps: 40_000_000.0,
            tx_bps: 40_000_000.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });

        // Velocidad desconocida: nunca debe disparar alerta falsa
        wifi.update_saturation();
        assert!(!wifi.is_saturated, "No debe alertar con speed_known=false");

        // Velocidad conocida: RX+TX = 80 Mbps >= 65% de 100 Mbps -> saturada
        wifi.speed_known = true;
        wifi.update_saturation();
        assert!(
            wifi.is_saturated,
            "Wi-Fi al 80% (RX+TX) debe marcar saturada"
        );

        // Ethernet Full-Duplex: usa max(RX, TX), no suma (50M RX + 50M TX sobre 100M -> 50% < 90%)
        let mut eth = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        eth.is_wifi = false;
        eth.duplex = DuplexMode::FullDuplex;
        eth.is_up = true;
        eth.negotiated_bps = 100_000_000.0;
        eth.speed_known = true;
        eth.last_sample_valid = true;
        eth.history.push_back(TrafficSample {
            rx_bps: 50_000_000.0,
            tx_bps: 50_000_000.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        eth.update_saturation();
        assert!(
            !eth.is_saturated,
            "Ethernet Full-Duplex 50M+50M sobre 100M no está saturada"
        );

        // Ethernet Full-Duplex exactamente al 90% (>=90%) -> saturada
        eth.history.push_back(TrafficSample {
            rx_bps: 90_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now + Duration::from_secs(1)),
        });
        eth.update_saturation();
        assert!(
            eth.is_saturated,
            "Ethernet Full-Duplex exactamente al 90% debe marcar saturada"
        );
    }

    #[test]
    fn test_decode_iw_ssid_utf8_and_escapes() {
        assert_eq!(decode_iw_ssid("MiRed"), "MiRed");
        assert_eq!(decode_iw_ssid(r"Espa\xc3\xb1a"), "España");
        assert_eq!(decode_iw_ssid(r"Caf\xc3\xa9 \xf0\x9f\x93\xb6"), "Café 📶");
        assert_eq!(decode_iw_ssid(r"A\\B"), r"A\B");
        // Secuencias truncadas o inválidas no deben producir panic
        assert_eq!(decode_iw_ssid(r"Test\xZZ\x"), r"Test\xZZ\x");
    }

    #[test]
    fn test_scale_mode_precision_and_goodput_floor() {
        let m = ScaleMode::FixedMbps(normalize_manual_mbps(49.96));
        assert!(!m.approx_eq(ScaleMode::FixedMbps(50.0)));
        assert_eq!(m.next(), ScaleMode::FixedMbps(50.0));
        assert_eq!(m.label(), "FIJA ISP / Manual (49.96 Mbps)");

        // Límite superior y piso inferior sin infinito
        assert_eq!(normalize_manual_mbps(1e308), MAX_ISP_MBPS);
        assert_eq!(normalize_manual_mbps(0.01), 0.1);
        assert!(ScaleMode::FixedMbps(1e308).label().contains("10000000"));

        // Goodput 65% con PHY de 1 Mbps debe respetar el piso mínimo de 1 Mbps
        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.is_wifi = true;
        wifi.negotiated_bps = 1_000_000.0;
        assert_eq!(
            wifi.effective_ceiling_bps(ScaleMode::UnscaledGoodput65),
            1_000_000.0
        );
    }

    #[test]
    fn test_iw_late_response_does_not_overwrite_newer_sample() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let t1 = BootInstant::now();
        let t2 = t1 + Duration::from_secs(2);

        // Usar un nombre ficticio inexistente en /sys/class/net para aislar 100% del hardware real
        let mut wifi = InterfaceData::new("wlan_test0".to_string(), 0, 0, 0, 0);
        wifi.instance_id = 7;
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        wifi.speed_known = true;
        wifi.last_sample_valid = true;
        wifi.negotiated_bps = 520_000_000.0;
        wifi.history.clear();
        wifi.history.push_back(TrafficSample {
            rx_bps: 10_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        wifi.history.push_back(TrafficSample {
            rx_bps: 200_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t2),
        });
        collector.interfaces.insert("wlan_test0".to_string(), wifi);

        // 1) Consulta `iw` lenta (t1 llega cuando ya existe t2 con 200M sobre 520M):
        //    actualiza t1 y el PHY vigente (130M) porque es la consulta `iw` más reciente,
        //    pero t2 conserva 520M y NO dispara falsa saturación en t2.
        let iw_out =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 130.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(
            t1,
            vec![("wlan_test0".to_string(), Some(7), Some(iw_out.clone()))],
        );

        let w = collector.interfaces.get("wlan_test0").unwrap();
        assert_eq!(
            w.history[0].negotiated_bps, 130_000_000.0,
            "t1 debe actualizarse"
        );
        assert_eq!(
            w.history[1].negotiated_bps, 520_000_000.0,
            "t2 (posterior a la consulta) no debe modificarse"
        );
        assert_eq!(
            w.negotiated_bps, 130_000_000.0,
            "Consulta iw más reciente actualiza PHY vigente"
        );
        assert!(
            !w.is_saturated,
            "t2 (200M sobre su propio techo de 520M) no debe marcar saturada"
        );

        // 2) Consulta `iw` más nueva (t2 = 520M) seguida de una fuera de orden (t0 < t1):
        //    la fuera de orden NO debe pisar el PHY vigente de t2.
        let iw_520 =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 520.0 MBit/s\n".to_string();
        collector
            .apply_wifi_link_results(t2, vec![("wlan_test0".to_string(), Some(7), Some(iw_520))]);
        collector.apply_wifi_link_results(
            t1,
            vec![("wlan_test0".to_string(), Some(7), Some(iw_out.clone()))],
        );
        let w_ord = collector.interfaces.get("wlan_test0").unwrap();
        assert_eq!(
            w_ord.negotiated_bps, 520_000_000.0,
            "Respuesta iw fuera de orden no debe pisar una más nueva"
        );

        // 3) Respuesta de una instancia desconectada (instance_id=6 != 7) debe descartarse por completo
        collector.apply_wifi_link_results(
            t2,
            vec![("wlan_test0".to_string(), Some(6), Some(iw_out.clone()))],
        );
        let w2 = collector.interfaces.get("wlan_test0").unwrap();
        assert_eq!(
            w2.negotiated_bps, 520_000_000.0,
            "instance_id viejo debe ignorarse"
        );

        // 4) Caso complementario: si la respuesta de t2 informa PHY=130M (con tráfico t2=200M >= 65% de 130M),
        //    SÍ debe activarse la saturación (verifica que last_sample_valid=true ejerce update_saturation)
        collector
            .apply_wifi_link_results(t2, vec![("wlan_test0".to_string(), Some(7), Some(iw_out))]);
        let w3 = collector.interfaces.get("wlan_test0").unwrap();
        assert!(
            w3.is_saturated,
            "t2 con 200M sobre PHY de 130M debe activar saturación"
        );
    }

    #[test]
    fn test_resolve_local_iface_formats() {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        map.insert(
            "192.168.1.10".to_string(),
            vec!["wlp3s0".to_string(), "eth0".to_string()],
        );
        map.insert("10.0.0.5".to_string(), vec!["vlan10".to_string()]);

        assert_eq!(
            resolve_local_ifaces("192.168.1.10:54321", &map),
            vec!["wlp3s0".to_string(), "eth0".to_string()]
        );
        assert_eq!(
            resolve_local_ifaces("[::ffff:192.168.1.10]:443", &map),
            vec!["wlp3s0".to_string(), "eth0".to_string()]
        );
        assert_eq!(
            resolve_local_ifaces("[fe80::1%enp0s31f6]:1234", &map),
            vec!["enp0s31f6".to_string()]
        );
        assert_eq!(
            resolve_local_ifaces("10.0.0.5:8080", &map),
            vec!["vlan10".to_string()]
        );
    }

    #[test]
    fn test_tunnel_over_wifi_inherits_wifi_goodput_and_saturation() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let now = BootInstant::now();

        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        wifi.negotiated_bps = 520_000_000.0;
        wifi.tx_phy_mbps = 520.0;
        wifi.rx_phy_mbps = 520.0;
        wifi.speed_known = true;
        collector.interfaces.insert("wlp3s0".to_string(), wifi);

        let mut tun = InterfaceData::new("tailscale0".to_string(), 0, 0, 0, 0);
        tun.is_wifi = false;
        tun.duplex = DuplexMode::Virtual;
        tun.is_up = true;
        tun.has_own_speed = false;
        tun.last_sample_valid = true;
        tun.history.push_back(TrafficSample {
            rx_bps: 200_000_000.0,
            tx_bps: 200_000_000.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        collector.interfaces.insert("tailscale0".to_string(), tun);

        collector.apply_virtual_inherited_speeds(Some(now));
        let ts = collector.interfaces.get_mut("tailscale0").unwrap();
        ts.update_saturation();

        assert_eq!(ts.inherited_duplex, Some(DuplexMode::HalfDuplexWifi));
        assert!(ts.uses_wifi_rules());
        // Goodput 65% de 520 Mbps = 338 Mbps (igual que wlp3s0)
        assert!(
            (ts.effective_ceiling_bps(ScaleMode::UnscaledGoodput65) - 338_000_000.0).abs() < 1.0
        );
        // 200 + 200 = 400 Mbps >= 338 Mbps (65% de 520 Mbps) -> saturada
        assert!(ts.is_saturated);
    }

    #[test]
    fn test_wifi_dormant_and_vlan_classification() {
        // Estado dormant: consistente en false entre sysfs e iw (sin parpadeo)
        assert!(!resolve_wifi_is_up("dormant\n", None));
        assert!(!resolve_wifi_is_up(
            "dormant\n",
            Some("Connected to aa:bb:cc\n\tSSID: Casa\n")
        ));

        // VLAN sobre Wi-Fi (sin /wireless, /phy80211 ni /device) no debe clasificarse como Wi-Fi
        assert!(!classify_is_wifi("wlp3s0.10", false, false, false));
        assert!(!classify_is_wifi("wlp3s0.10", false, false, true));
        assert!(classify_is_wifi("wlp3s0", false, false, true));
        assert!(classify_is_wifi("wlan0", true, false, true));
    }

    #[test]
    fn test_tunnel_does_not_inherit_unknown_wifi_speed_at_startup() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let now = BootInstant::now();

        // Wi-Fi recién creada antes de la primera respuesta de iw (speed_known = false)
        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        assert_eq!(wifi.tx_phy_mbps, 0.0);
        assert_eq!(wifi.rx_phy_mbps, 0.0);
        assert!(!wifi.speed_known);
        collector.interfaces.insert("wlp3s0".to_string(), wifi);

        let mut tun = InterfaceData::new("tailscale0".to_string(), 0, 0, 0, 0);
        tun.is_wifi = false;
        tun.duplex = DuplexMode::Virtual;
        tun.is_up = true;
        tun.has_own_speed = false;
        tun.history.push_back(TrafficSample {
            rx_bps: 80_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        collector.interfaces.insert("tailscale0".to_string(), tun);

        collector.apply_virtual_inherited_speeds(Some(now));
        let ts = collector.interfaces.get_mut("tailscale0").unwrap();
        ts.update_saturation();
        assert!(
            !ts.speed_known,
            "No debe heredar velocidad desconocida del Wi-Fi"
        );
        assert!(
            !ts.is_saturated,
            "No debe disparar saturación falsa con speed desconocida"
        );
    }

    #[test]
    fn test_request_top_processes_preserves_error_status() {
        let mut collector = NetworkCollector::new();
        collector.top_processes.clear();
        collector.process_status = ProcessQueryStatus::SsFailed;
        collector.proc_probe_in_flight = false;

        // Reintento periódico: no debe pisar SsFailed con Loading
        collector.request_top_processes();
        assert_eq!(collector.process_status, ProcessQueryStatus::SsFailed);

        // Reapertura manual sí debe volver a Loading
        collector.proc_probe_in_flight = false;
        collector.reopen_top_processes();
        assert_eq!(collector.process_status, ProcessQueryStatus::Loading);
    }

    #[test]
    fn test_vlan_inherits_from_parent_and_loopback_sockets_filtered() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let now = BootInstant::now();

        // Ethernet rápida a 1 Gbps
        let mut eth = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        eth.is_wifi = false;
        eth.duplex = DuplexMode::FullDuplex;
        eth.is_up = true;
        eth.has_own_speed = true;
        eth.speed_known = true;
        eth.negotiated_bps = 1_000_000_000.0;
        eth.tx_phy_mbps = 1000.0;
        eth.rx_phy_mbps = 1000.0;
        collector.interfaces.insert("eth0".to_string(), eth);

        // Wi-Fi a 300 Mbps
        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        wifi.speed_known = true;
        wifi.negotiated_bps = 300_000_000.0;
        wifi.tx_phy_mbps = 300.0;
        wifi.rx_phy_mbps = 300.0;
        collector.interfaces.insert("wlp3s0".to_string(), wifi);

        // VLAN wlp3s0.10 sin velocidad propia -> debe heredar de wlp3s0 (300M Wi-Fi), no de eth0 (1G)
        let mut vlan = InterfaceData::new("wlp3s0.10".to_string(), 0, 0, 0, 0);
        vlan.is_wifi = false;
        vlan.duplex = DuplexMode::Virtual;
        vlan.is_up = true;
        vlan.has_own_speed = false;
        collector.interfaces.insert("wlp3s0.10".to_string(), vlan);

        collector.apply_virtual_inherited_speeds(Some(now));
        let v = collector.interfaces.get("wlp3s0.10").unwrap();
        assert_eq!(v.negotiated_bps, 300_000_000.0);
        assert_eq!(v.inherited_duplex, Some(DuplexMode::HalfDuplexWifi));
        assert!(v.speed_known);

        // Si el padre wlp3s0 aún no conoce su velocidad (antes de iw), la VLAN NO debe heredar 1 Gbps de eth0
        if let Some(w) = collector.interfaces.get_mut("wlp3s0") {
            w.speed_known = false;
            w.tx_phy_mbps = 0.0;
            w.rx_phy_mbps = 0.0;
        }
        collector.apply_virtual_inherited_speeds(Some(now));
        let v2 = collector.interfaces.get("wlp3s0.10").unwrap();
        assert!(
            !v2.speed_known,
            "VLAN con padre sin velocidad conocida no debe heredar de otra placa (eth0)"
        );
        assert_eq!(v2.negotiated_bps, 100_000_000.0);

        // Filtro de sockets de loopback
        assert!(is_loopback_socket("127.0.0.1:54321", &["lo".to_string()]));
        assert!(is_loopback_socket("127.0.0.53:53", &[]));
        assert!(is_loopback_socket("[::1]:8080", &[]));
        assert!(is_loopback_socket("[::ffff:127.0.0.1]:443", &[]));
        assert!(!is_loopback_socket(
            "192.168.1.10:54321",
            &["wlp3s0".to_string()]
        ));
    }

    #[test]
    fn test_goodput_history_halfduplex_wired_nested_vlan_and_boundary() {
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let now = BootInstant::now();

        // 1. Muestra histórica de túnel tomada sobre Wi-Fi (uses_wifi_rules=true):
        //    al pasar el túnel a Ethernet, sample_ceiling_bps debe seguir dando 65% (338 Mbps)
        let mut tun = InterfaceData::new("tailscale0".to_string(), 0, 0, 0, 0);
        tun.duplex = DuplexMode::Virtual;
        tun.is_up = true;
        tun.inherited_duplex = Some(DuplexMode::FullDuplex);
        let old_sample = TrafficSample {
            rx_bps: 100_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        };
        assert!(
            (tun.sample_ceiling_bps(ScaleMode::UnscaledGoodput65, &old_sample) - 338_000_000.0)
                .abs()
                < 1.0
        );

        // 2. Túnel sobre Ethernet Half-Duplex (100 Mbps): 50M RX + 45M TX = 95% >= 90% -> saturada
        let mut eth_hd = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        eth_hd.duplex = DuplexMode::HalfDuplexWired;
        eth_hd.is_up = true;
        eth_hd.has_own_speed = true;
        eth_hd.speed_known = true;
        eth_hd.negotiated_bps = 100_000_000.0;
        eth_hd.tx_phy_mbps = 100.0;
        eth_hd.rx_phy_mbps = 100.0;
        collector.interfaces.insert("eth0".to_string(), eth_hd);

        tun.last_sample_valid = true;
        tun.history.push_back(TrafficSample {
            rx_bps: 50_000_000.0,
            tx_bps: 45_000_000.0,
            negotiated_bps: 100_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        collector.interfaces.insert("tailscale0".to_string(), tun);
        collector.apply_virtual_inherited_speeds(Some(now));
        let ts = collector.interfaces.get_mut("tailscale0").unwrap();
        ts.update_saturation();
        assert_eq!(ts.inherited_duplex, Some(DuplexMode::HalfDuplexWired));
        assert!(ts.uses_shared_medium());
        assert!(!ts.uses_wifi_rules());
        assert!(
            ts.is_saturated,
            "Túnel sobre Ethernet Half-Duplex al 95% debe marcar saturado"
        );

        // 2b. VLAN con velocidad propia (has_own_speed=true) sobre Ethernet Half-Duplex debe conservar inherited_duplex
        let mut vlan_hd = InterfaceData::new("eth0.20".to_string(), 0, 0, 0, 0);
        vlan_hd.duplex = DuplexMode::Virtual;
        vlan_hd.is_up = true;
        vlan_hd.has_own_speed = true;
        vlan_hd.speed_known = true;
        vlan_hd.negotiated_bps = 100_000_000.0;
        collector.interfaces.insert("eth0.20".to_string(), vlan_hd);
        collector.apply_virtual_inherited_speeds(Some(now));
        let vhd = collector.interfaces.get("eth0.20").unwrap();
        assert_eq!(vhd.inherited_duplex, Some(DuplexMode::HalfDuplexWired));
        assert!(vhd.uses_shared_medium());

        // 3. Virtual anidada: bond0 (2000 Mbps) -> bond0.10 (sin speed propio) debe heredar 2000 Mbps
        let mut bond = InterfaceData::new("bond0".to_string(), 0, 0, 0, 0);
        bond.duplex = DuplexMode::Virtual;
        bond.is_up = true;
        bond.has_own_speed = true;
        bond.speed_known = true;
        bond.negotiated_bps = 2_000_000_000.0;
        bond.tx_phy_mbps = 2000.0;
        bond.rx_phy_mbps = 2000.0;
        collector.interfaces.insert("bond0".to_string(), bond);

        let mut bond_vlan = InterfaceData::new("bond0.10".to_string(), 0, 0, 0, 0);
        bond_vlan.duplex = DuplexMode::Virtual;
        bond_vlan.is_up = true;
        bond_vlan.has_own_speed = false;
        collector
            .interfaces
            .insert("bond0.10".to_string(), bond_vlan);

        collector.apply_virtual_inherited_speeds(Some(now));
        let bv = collector.interfaces.get("bond0.10").unwrap();
        assert!(bv.speed_known);
        assert_eq!(bv.negotiated_bps, 2_000_000_000.0);

        // 4. Borde exacto de 300 s (duración efectiva 0.0) excluido uniformemente
        let edge_sample = TrafficSample {
            rx_bps: 999_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        };
        assert_eq!(
            effective_dt_in_window(now + Duration::from_secs(300), &edge_sample),
            None
        );

        // 5. AutoScale respeta uses_shared_medium histórico aunque el túnel pase después a Wi-Fi
        let mut tun_auto = InterfaceData::new("wg0".to_string(), 0, 0, 0, 0);
        tun_auto.duplex = DuplexMode::Virtual;
        tun_auto.inherited_duplex = Some(DuplexMode::HalfDuplexWifi); // estado actual: Wi-Fi
        tun_auto.history.clear();
        tun_auto.history.push_back(TrafficSample {
            rx_bps: 90_000_000.0,
            tx_bps: 90_000_000.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false, // tomada en Ethernet Full-Duplex -> pico es max=90M, no 180M
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        let auto_c = tun_auto.effective_ceiling_bps(ScaleMode::AutoScale);
        assert!(
            (auto_c - 90_000_000.0 * 1.15).abs() < 1.0,
            "auto_c={auto_c}"
        );

        // 6. Generación de consultas de procesos: reopen incrementa generación y marca rescan si hay una en vuelo
        collector.proc_probe_in_flight = true;
        let prev_gen = collector.proc_generation;
        collector.reopen_top_processes();
        assert_eq!(collector.proc_generation, prev_gen.wrapping_add(1));
        assert!(collector.proc_pending_rescan);

        // 7. VLAN con múltiples puntos (eth0.100.200) resuelve padre inmediato eth0.100;
        //    un túnel con punto (vpn.casa) sin padre existente devuelve None
        assert_eq!(
            resolve_parent_ifaces("eth0.100.200", None),
            vec!["eth0.100".to_string()]
        );
        let known_set: BTreeSet<String> =
            ["eth0", "wlp3s0"].into_iter().map(String::from).collect();
        assert!(
            resolve_parent_ifaces("vpn.casa", Some(&known_set)).is_empty(),
            "Interfaz virtual con punto cuyo padre no existe no debe tratarse como VLAN"
        );

        // 7b. Muestra tomada con speed_known=false (fallback 100M) no debe disparar saturación
        //     aunque después iface.speed_known pase a true (520M)
        let mut wifi_boot = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi_boot.is_wifi = true;
        wifi_boot.duplex = DuplexMode::HalfDuplexWifi;
        wifi_boot.is_up = true;
        wifi_boot.speed_known = true;
        wifi_boot.negotiated_bps = 520_000_000.0;
        wifi_boot.history.push_back(TrafficSample {
            rx_bps: 80_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(now),
        });
        wifi_boot.update_saturation();
        assert!(
            !wifi_boot.is_saturated,
            "Muestra con speed_known=false no debe alertar al conocerse luego el PHY real"
        );

        // 8. VLAN anidada sobre VLAN con velocidad propia sobre Wi-Fi:
        //    wlp3s0 (Wi-Fi) -> wlp3s0.10 (own speed 400M) -> wlp3s0.10.20 (sin own speed)
        //    debe heredar 400M de wlp3s0.10 Y HalfDuplexWifi de wlp3s0
        let mut wifi_root = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi_root.is_wifi = true;
        wifi_root.duplex = DuplexMode::HalfDuplexWifi;
        wifi_root.is_up = true;
        wifi_root.speed_known = true;
        wifi_root.negotiated_bps = 520_000_000.0;
        wifi_root.tx_phy_mbps = 520.0;
        wifi_root.rx_phy_mbps = 520.0;
        collector.interfaces.insert("wlp3s0".to_string(), wifi_root);

        let mut vlan10 = InterfaceData::new("wlp3s0.10".to_string(), 0, 0, 0, 0);
        vlan10.duplex = DuplexMode::Virtual;
        vlan10.is_up = true;
        vlan10.has_own_speed = true;
        vlan10.speed_known = true;
        vlan10.negotiated_bps = 400_000_000.0;
        collector.interfaces.insert("wlp3s0.10".to_string(), vlan10);

        let mut vlan20 = InterfaceData::new("wlp3s0.10.20".to_string(), 0, 0, 0, 0);
        vlan20.duplex = DuplexMode::Virtual;
        vlan20.is_up = true;
        vlan20.has_own_speed = false;
        collector
            .interfaces
            .insert("wlp3s0.10.20".to_string(), vlan20);

        collector.apply_virtual_inherited_speeds(Some(now));
        let v20 = collector.interfaces.get("wlp3s0.10.20").unwrap();
        assert_eq!(v20.negotiated_bps, 400_000_000.0);
        assert_eq!(v20.inherited_duplex, Some(DuplexMode::HalfDuplexWifi));
        assert_eq!(v20.inherited_speed_source.as_deref(), Some("wlp3s0.10"));
        assert!(v20.uses_wifi_rules());

        // Una respuesta histórica fuera de orden de wlp3s0 (130M) NO debe pisar la muestra de wlp3s0.10.20 (400M de wlp3s0.10)
        let t_old = now - Duration::from_secs(5);
        if let Some(w) = collector.interfaces.get_mut("wlp3s0") {
            w.last_wifi_probe_ts = Some(now);
            w.history.push_back(TrafficSample {
                rx_bps: 10_000_000.0,
                tx_bps: 0.0,
                negotiated_bps: 520_000_000.0,
                speed_known: true,
                uses_wifi_rules: true,
                uses_shared_medium: true,
                speed_origin: SampleSpeedOrigin::OwnOrPhysical,
                dt_secs: 1.0,
                timestamp: Some(t_old),
            });
        }
        if let Some(v) = collector.interfaces.get_mut("wlp3s0.10.20") {
            v.history.push_back(TrafficSample {
                rx_bps: 10_000_000.0,
                tx_bps: 0.0,
                negotiated_bps: 400_000_000.0,
                speed_known: true,
                uses_wifi_rules: true,
                uses_shared_medium: true,
                speed_origin: SampleSpeedOrigin::OwnOrPhysical,
                dt_secs: 1.0,
                timestamp: Some(t_old),
            });
        }
        let iw_130 =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 130.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(t_old, vec![("wlp3s0".to_string(), None, Some(iw_130))]);
        let v20_after = collector.interfaces.get("wlp3s0.10.20").unwrap();
        assert_eq!(
            v20_after.history.back().unwrap().negotiated_bps,
            400_000_000.0,
            "wlp3s0.10.20 hereda velocidad de wlp3s0.10, no de wlp3s0"
        );

        // 9. stats_total_half_duplex debe ignorar muestras tomadas en Full-Duplex
        let (hd_max, _, _) = tun_auto.stats_total_half_duplex();
        assert_eq!(
            hd_max, 0.0,
            "Muestras con uses_shared_medium=false no deben entrar en stats HD"
        );

        // 10. Con dos placas Wi-Fi, una respuesta iw de wlan1 no debe reescribir el historial de una virtual sobre wlp3s0
        let mut wlan1 = InterfaceData::new("wlan1".to_string(), 0, 0, 0, 0);
        wlan1.is_wifi = true;
        wlan1.duplex = DuplexMode::HalfDuplexWifi;
        wlan1.is_up = true;
        wlan1.speed_known = true;
        wlan1.negotiated_bps = 800_000_000.0;
        wlan1.tx_phy_mbps = 800.0;
        wlan1.rx_phy_mbps = 800.0;
        wlan1.history.push_back(TrafficSample {
            rx_bps: 10_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 800_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t_old),
        });
        collector.interfaces.insert("wlan1".to_string(), wlan1);
        let iw_800 =
            "Connected to 11:22:33\n\tSSID: Otra\n\ttx bitrate: 800.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(t_old, vec![("wlan1".to_string(), None, Some(iw_800))]);
        let v20_dual = collector.interfaces.get("wlp3s0.10.20").unwrap();
        assert_eq!(
            v20_dual.history.back().unwrap().negotiated_bps,
            400_000_000.0,
            "Respuesta iw de wlan1 no debe alterar el historial de virtuales que dependen de otra placa"
        );
    }

    #[test]
    fn test_tunnel_history_corrected_when_iw_fails_and_multi_lower_parents() {
        // 1. Interfaz nueva arranca con last_sample_valid = false (no inventa 0 bps como válido)
        let fresh = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        assert!(
            !fresh.last_sample_valid,
            "Una interfaz recién creada debe iniciar con last_sample_valid=false"
        );

        // 2. Túnel conserva speed_source por muestra y se corrige a speed_known=false si iw falla
        let mut collector = NetworkCollector::new();
        collector.interfaces.clear();
        let t1 = BootInstant::now();

        let mut wifi = InterfaceData::new("wlp3s0".to_string(), 0, 0, 0, 0);
        wifi.instance_id = 1;
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.is_up = true;
        wifi.speed_known = true;
        wifi.last_sample_valid = true;
        wifi.negotiated_bps = 520_000_000.0;
        wifi.tx_phy_mbps = 520.0;
        wifi.rx_phy_mbps = 520.0;
        wifi.history.push_back(TrafficSample {
            rx_bps: 80_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        collector.interfaces.insert("wlp3s0".to_string(), wifi);

        let mut tun = InterfaceData::new("tailscale0".to_string(), 0, 0, 0, 0);
        tun.is_wifi = false;
        tun.duplex = DuplexMode::Virtual;
        tun.is_up = true;
        tun.has_own_speed = false;
        tun.speed_known = true;
        tun.negotiated_bps = 520_000_000.0;
        tun.inherited_duplex = Some(DuplexMode::HalfDuplexWifi);
        tun.inherited_speed_source = Some("wlp3s0".to_string());
        tun.last_sample_valid = true;
        tun.history.push_back(TrafficSample {
            rx_bps: 80_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 520_000_000.0,
            speed_known: true,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::Inherited("wlp3s0".to_string()),
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        collector.interfaces.insert("tailscale0".to_string(), tun);

        // iw falla (output = None): wlp3s0 pierde speed_known y el túnel pierde inherited_speed_source,
        // pero la muestra histórica en t1 debe actualizarse igualmente a speed_known=false.
        collector.apply_wifi_link_results(t1, vec![("wlp3s0".to_string(), Some(1), None)]);
        let ts = collector.interfaces.get("tailscale0").unwrap();
        let sample_t1 = ts.history.back().unwrap();
        assert!(
            !ts.speed_known,
            "El túnel debe quedar sin velocidad conocida tras fallo de iw"
        );
        assert!(
            !sample_t1.speed_known,
            "La muestra histórica t1 del túnel debe marcarse speed_known=false al fallar iw"
        );
        assert!(
            !ts.is_saturated,
            "No debe alertar saturación tras fallo de iw"
        );

        // 3. Bridges y bonds con múltiples lower_* resuelven el ancestro activo más rápido y su dúplex
        let mut parent_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        parent_map.insert(
            "br0".to_string(),
            vec!["eth0".to_string(), "eth1".to_string()],
        );
        parent_map.insert("br0.10".to_string(), vec!["br0".to_string()]);

        let mut known_by_name: BTreeMap<String, (f64, DuplexMode)> = BTreeMap::new();
        known_by_name.insert(
            "eth0".to_string(),
            (100_000_000.0, DuplexMode::HalfDuplexWired),
        );
        known_by_name.insert(
            "eth1".to_string(),
            (1_000_000_000.0, DuplexMode::FullDuplex),
        );

        let mut duplex_by_name: BTreeMap<String, DuplexMode> = BTreeMap::new();
        duplex_by_name.insert("eth0".to_string(), DuplexMode::HalfDuplexWired);
        duplex_by_name.insert("eth1".to_string(), DuplexMode::FullDuplex);

        let (spd, dup) = resolve_ancestors_from_parents(
            "br0.10",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            spd,
            Some(("eth1".to_string(), 1_000_000_000.0, DuplexMode::FullDuplex)),
            "Bridge/VLAN con múltiples lower_* debe elegir el miembro activo más rápido"
        );
        assert_eq!(dup, Some(DuplexMode::FullDuplex));

        // 4. Bridge mixto (física lenta eth0 Half-Duplex + VLAN rápida eth1.10 sobre eth1 Full-Duplex):
        //    debe tomar la velocidad de eth1.10 Y el dúplex de eth1 (FullDuplex), nunca mezclar con eth0.
        parent_map.insert(
            "br_mix".to_string(),
            vec!["eth0".to_string(), "eth1.10".to_string()],
        );
        parent_map.insert("eth1.10".to_string(), vec!["eth1".to_string()]);
        known_by_name.insert(
            "eth1.10".to_string(),
            (1_000_000_000.0, DuplexMode::Virtual),
        );
        let (mix_spd, mix_dup) = resolve_ancestors_from_parents(
            "br_mix",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            mix_spd,
            Some(("eth1.10".to_string(), 1_000_000_000.0, DuplexMode::Virtual))
        );
        assert_eq!(
            mix_dup,
            Some(DuplexMode::FullDuplex),
            "En bridge mixto el dúplex debe resolverse desde la rama ganadora (eth1.10 -> eth1)"
        );

        // 4b. Si la rama ganadora tiene velocidad propia pero SIN ancestro físico resoluble,
        //     el dúplex debe quedar en None y NO caer al dúplex de otra rama (eth0 Half-Duplex).
        parent_map.insert(
            "br_orphan".to_string(),
            vec!["eth0".to_string(), "virt_fast".to_string()],
        );
        known_by_name.insert(
            "virt_fast".to_string(),
            (2_000_000_000.0, DuplexMode::Virtual),
        );
        let (orphan_spd, orphan_dup) = resolve_ancestors_from_parents(
            "br_orphan",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            orphan_spd,
            Some((
                "virt_fast".to_string(),
                2_000_000_000.0,
                DuplexMode::Virtual
            ))
        );
        assert_eq!(
            orphan_dup, None,
            "Si la rama ganadora no tiene ancestro físico, no debe mezclar el dúplex de otra rama"
        );

        // 4c. Bridge con ramas a distinta profundidad: eth0 (100M, nivel 1) vs vlan_nospeed -> eth1 (1G, nivel 2)
        //     debe descubrir eth1 (1G) y no detenerse en eth0 (100M).
        parent_map.insert(
            "br_nested".to_string(),
            vec!["eth0".to_string(), "vlan_nospeed".to_string()],
        );
        parent_map.insert("vlan_nospeed".to_string(), vec!["eth1".to_string()]);
        let (nested_spd, nested_dup) = resolve_ancestors_from_parents(
            "br_nested",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            nested_spd,
            Some(("eth1".to_string(), 1_000_000_000.0, DuplexMode::FullDuplex)),
            "Debe explorar todas las ramas y elegir eth1 (1G) aunque esté a mayor profundidad que eth0 (100M)"
        );
        assert_eq!(nested_dup, Some(DuplexMode::FullDuplex));

        // 4c-bis. Virtual con velocidad propia (br_own_spd) sobre ramas físicas a distinta profundidad:
        //         find_physical_duplex también debe explorar todas las ramas y elegir el dúplex de eth1 (1G FullDuplex),
        //         no detenerse en eth0 (100M HalfDuplex) de nivel 1.
        parent_map.insert(
            "br_own_spd".to_string(),
            vec!["eth0".to_string(), "vlan_nospeed".to_string()],
        );
        known_by_name.insert(
            "br_own_spd".to_string(),
            (1_000_000_000.0, DuplexMode::Virtual),
        );
        let (_, own_dup) = resolve_ancestors_from_parents(
            "br_own_spd",
            true,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            own_dup,
            Some(DuplexMode::FullDuplex),
            "find_physical_duplex debe explorar todas las ramas y elegir el ancestro físico más rápido"
        );

        // 4d. Si /proc/net/dev falla durante 10 min, window_now avanza y expira muestras > 300 s
        let mut stale = InterfaceData::new("eth0".to_string(), 0, 0, 0, 0);
        stale.history.push_back(TrafficSample {
            rx_bps: 100_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 1_000_000_000.0,
            speed_known: true,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        stale.window_now = Some(t1 + Duration::from_secs(600));
        let (stale_max, stale_avg, _) = stale.stats_rx();
        assert_eq!(
            stale_max, 0.0,
            "Muestras > 300 s respecto a window_now deben expirar"
        );
        assert_eq!(stale_avg, 0.0);

        // 5. Si una virtual adquiere has_own_speed=true mientras iw está en vuelo, una muestra
        //    histórica previa que guardó speed_source="wlp3s0" debe corregirse igual.
        if let Some(ts_mut) = collector.interfaces.get_mut("tailscale0") {
            ts_mut.has_own_speed = true;
            ts_mut.history.back_mut().unwrap().negotiated_bps = 520_000_000.0;
            ts_mut.history.back_mut().unwrap().speed_known = true;
        }
        let iw_130 =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 130.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(t1, vec![("wlp3s0".to_string(), Some(1), Some(iw_130))]);
        let ts_after = collector.interfaces.get("tailscale0").unwrap();
        assert_eq!(
            ts_after.history.back().unwrap().negotiated_bps,
            130_000_000.0,
            "Muestra histórica con speed_source debe corregirse aunque has_own_speed haya cambiado después"
        );

        // 6. Si la ruta por defecto sale por Wi-Fi activo sin velocidad conocida (sin iw) y además hay
        //    Ethernet activo a 1 Gbps, el túnel NO debe heredar 1 Gbps Full-Duplex de Ethernet:
        //    queda con velocidad desconocida (None) y hereda solo HalfDuplexWifi.
        let mut route_known = BTreeMap::new();
        route_known.insert(
            "enp0s31f6".to_string(),
            (1_000_000_000.0, DuplexMode::FullDuplex),
        );
        let mut route_duplex = BTreeMap::new();
        route_duplex.insert("enp0s31f6".to_string(), DuplexMode::FullDuplex);
        route_duplex.insert("wlan_test0".to_string(), DuplexMode::HalfDuplexWifi);
        let empty_parents = BTreeMap::new();
        let (p_spd, p_dup) = resolve_primary_phy_for_tunnels(
            &["wlan_test0".to_string()],
            &empty_parents,
            &route_known,
            &route_duplex,
            Some((
                "enp0s31f6".to_string(),
                1_000_000_000.0,
                DuplexMode::FullDuplex,
            )),
        );
        assert_eq!(
            p_spd, None,
            "Con ruta por defecto física sin bitrate conocido, no debe heredar la velocidad de Ethernet"
        );
        assert_eq!(
            p_dup,
            Some(DuplexMode::HalfDuplexWifi),
            "Debe heredar únicamente el dúplex de la ruta por defecto física"
        );

        // 7. Promoción de unidades sin "1000.00 Mbps" / "1000.0 Kbps" en bordes de redondeo
        assert_eq!(format_bps(999_996_000.0), "1.00 Gbps");
        assert_eq!(format_bps(999_960.0), "1.00 Mbps");
        assert_eq!(format_bps(999.6), "1.0 Kbps");

        // 8. Jerarquía real en sysfs temporal: VLAN sobre bridge con TAP (br0.10 -> br0 -> vnet0),
        //    bridge de contenedores con veth (lxdbr0 -> veth_c0 y podman0 -> custom_veth) vs bridge físico puro.
        let tmp_sysfs =
            std::env::temp_dir().join(format!("pulse_net_sysfs_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_sysfs);
        // br0.10 -> lower_br0 -> brif/vnet0 (tun_flags)
        fs::create_dir_all(tmp_sysfs.join("br0.10/lower_br0")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("br0/brif/vnet0")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("vnet0")).unwrap();
        fs::write(tmp_sysfs.join("vnet0/tun_flags"), "0x1002\n").unwrap();
        // lxdbr0 -> brif/veth1234
        fs::create_dir_all(tmp_sysfs.join("lxdbr0/brif/veth1234")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("veth1234")).unwrap();
        // podman0 -> brif/lxc_peer (veth con nombre personalizado: sin device/lower_*, iflink != ifindex)
        fs::create_dir_all(tmp_sysfs.join("podman0/brif/lxc_peer")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("lxc_peer")).unwrap();
        fs::write(tmp_sysfs.join("lxc_peer/ifindex"), "12\n").unwrap();
        fs::write(tmp_sysfs.join("lxc_peer/iflink"), "13\n").unwrap();
        // br_phys -> brif/eth_phys (física con /device)
        fs::create_dir_all(tmp_sysfs.join("br_phys/brif/eth_phys")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("eth_phys/device")).unwrap();

        assert!(has_synthetic_speed_in_hierarchy(&tmp_sysfs, "vnet0"));
        assert!(has_synthetic_speed_in_hierarchy(&tmp_sysfs, "br0"));
        assert!(
            has_synthetic_speed_in_hierarchy(&tmp_sysfs, "br0.10"),
            "VLAN sobre bridge con TAP debe detectar vnet0 recursivamente"
        );
        assert!(
            has_synthetic_speed_in_hierarchy(&tmp_sysfs, "lxdbr0"),
            "Bridge con veth debe ignorar su speed sintético"
        );
        assert!(
            has_synthetic_speed_in_hierarchy(&tmp_sysfs, "podman0"),
            "Bridge con veth de nombre personalizado debe ignorar su speed sintético"
        );
        assert!(
            !has_synthetic_speed_in_hierarchy(&tmp_sysfs, "br_phys"),
            "Bridge con solo puertos físicos sí puede confiar en sysfs/speed"
        );

        // 8b. Ruta por defecto o VLAN sobre interfaz excluida (`br-lan` -> `wlp3s0` 300M Wi-Fi, con `eth1` 1G):
        //     `br-lan` NO está en `known_names`, pero `build_parent_map_in_sysfs` debe expandirla igualmente.
        fs::create_dir_all(tmp_sysfs.join("br-lan/lower_wlp3s0")).unwrap();
        fs::create_dir_all(tmp_sysfs.join("vlan10/lower_br-lan")).unwrap();
        let vis_known: BTreeSet<String> = ["wlp3s0", "eth1", "vlan10"]
            .into_iter()
            .map(String::from)
            .collect();
        let seeds: Vec<String> = ["wlp3s0", "eth1", "vlan10", "br-lan"]
            .into_iter()
            .map(String::from)
            .collect();
        let pmap_excl = build_parent_map_in_sysfs(&tmp_sysfs, &seeds, &vis_known);
        let mut k_excl = BTreeMap::new();
        k_excl.insert(
            "wlp3s0".to_string(),
            (300_000_000.0, DuplexMode::HalfDuplexWifi),
        );
        k_excl.insert(
            "eth1".to_string(),
            (1_000_000_000.0, DuplexMode::FullDuplex),
        );
        let mut d_excl = BTreeMap::new();
        d_excl.insert("wlp3s0".to_string(), DuplexMode::HalfDuplexWifi);
        d_excl.insert("eth1".to_string(), DuplexMode::FullDuplex);

        let (tun_spd, tun_dup) = resolve_primary_phy_for_tunnels(
            &["br-lan".to_string()],
            &pmap_excl,
            &k_excl,
            &d_excl,
            Some(("eth1".to_string(), 1_000_000_000.0, DuplexMode::FullDuplex)),
        );
        assert_eq!(
            tun_spd,
            Some((
                "wlp3s0".to_string(),
                300_000_000.0,
                DuplexMode::HalfDuplexWifi
            )),
            "Ruta por defecto sobre br-lan excluido debe heredar wlp3s0 (300M), no eth1 (1G)"
        );
        assert_eq!(tun_dup, Some(DuplexMode::HalfDuplexWifi));

        let (v_spd, v_dup) =
            resolve_ancestors_from_parents("vlan10", false, &pmap_excl, &k_excl, &d_excl);
        assert_eq!(
            v_spd,
            Some((
                "wlp3s0".to_string(),
                300_000_000.0,
                DuplexMode::HalfDuplexWifi
            )),
            "VLAN visible sobre br-lan excluido debe heredar wlp3s0 (300M)"
        );
        assert_eq!(v_dup, Some(DuplexMode::HalfDuplexWifi));
        let _ = fs::remove_dir_all(&tmp_sysfs);

        // Herencia: br_vm (vnet0 desconocido + eth1 1G) hereda 1G de eth1; virbr0 (solo vnet0) queda None
        parent_map.insert(
            "br_vm".to_string(),
            vec!["vnet0".to_string(), "eth1".to_string()],
        );
        parent_map.insert("virbr0".to_string(), vec!["vnet0".to_string()]);
        let (br_vm_spd, br_vm_dup) = resolve_ancestors_from_parents(
            "br_vm",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(
            br_vm_spd,
            Some(("eth1".to_string(), 1_000_000_000.0, DuplexMode::FullDuplex))
        );
        assert_eq!(br_vm_dup, Some(DuplexMode::FullDuplex));
        let (virbr_spd, virbr_dup) = resolve_ancestors_from_parents(
            "virbr0",
            false,
            &parent_map,
            &known_by_name,
            &duplex_by_name,
        );
        assert_eq!(virbr_spd, None);
        assert_eq!(virbr_dup, None);

        // 9. B02: Una muestra con SampleSpeedOrigin::OwnOrPhysical nunca debe ser sobrescrita
        //    por una respuesta tardía de iw aunque luego la virtual pierda su velocidad propia.
        if let Some(ts_mut) = collector.interfaces.get_mut("tailscale0") {
            ts_mut.has_own_speed = false;
            ts_mut.inherited_speed_source = Some("wlp3s0".to_string());
            let back = ts_mut.history.back_mut().unwrap();
            back.negotiated_bps = 400_000_000.0;
            back.speed_known = true;
            back.speed_origin = SampleSpeedOrigin::OwnOrPhysical;
        }
        let iw_90 = "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 90.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(t1, vec![("wlp3s0".to_string(), Some(1), Some(iw_90))]);
        assert_eq!(
            collector
                .interfaces
                .get("tailscale0")
                .unwrap()
                .history
                .back()
                .unwrap()
                .negotiated_bps,
            400_000_000.0,
            "Muestra OwnOrPhysical no debe sobrescribirse por respuesta tardía de iw"
        );

        // 9b. PendingInherited(Some("wlan_other")) no debe ser sobrescrita por respuesta de wlp3s0
        if let Some(ts_mut) = collector.interfaces.get_mut("tailscale0") {
            let back = ts_mut.history.back_mut().unwrap();
            back.negotiated_bps = 100_000_000.0;
            back.speed_known = false;
            back.speed_origin = SampleSpeedOrigin::PendingInherited(Some("wlan_other".to_string()));
        }
        let iw_95 = "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 95.0 MBit/s\n".to_string();
        collector.apply_wifi_link_results(t1, vec![("wlp3s0".to_string(), Some(1), Some(iw_95))]);
        assert!(
            !collector
                .interfaces
                .get("tailscale0")
                .unwrap()
                .history
                .back()
                .unwrap()
                .speed_known,
            "PendingInherited(Some(otra_placa)) no debe atribuirse a wlp3s0 si cambió la ruta"
        );

        // 9c. VLAN anidada sobre Wi-Fi (wlan_nest.10.20 -> wlan_nest.10 -> wlan_nest) con velocidad aún
        //     desconocida debe guardar el ancestro FÍSICO (`wlan_nest`) y corregir su muestra al llegar `iw`.
        let mut nest_col = NetworkCollector::new();
        nest_col.interfaces.clear();
        let mut w_nest = InterfaceData::new("wlan_nest".to_string(), 0, 0, 0, 0);
        w_nest.instance_id = 1;
        w_nest.is_wifi = true;
        w_nest.duplex = DuplexMode::HalfDuplexWifi;
        w_nest.is_up = true;
        w_nest.speed_known = false;
        w_nest.last_sample_valid = true;
        w_nest.history.push_back(TrafficSample {
            rx_bps: 300_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        nest_col.interfaces.insert("wlan_nest".to_string(), w_nest);

        for vname in ["wlan_nest.10", "wlan_nest.10.20"] {
            let mut v = InterfaceData::new(vname.to_string(), 0, 0, 0, 0);
            v.is_wifi = false;
            v.duplex = DuplexMode::Virtual;
            v.is_up = true;
            v.has_own_speed = false;
            v.speed_known = false;
            v.last_sample_valid = true;
            v.history.push_back(TrafficSample {
                rx_bps: 300_000_000.0,
                tx_bps: 0.0,
                negotiated_bps: 100_000_000.0,
                speed_known: false,
                uses_wifi_rules: true,
                uses_shared_medium: true,
                speed_origin: SampleSpeedOrigin::PendingInherited(None),
                dt_secs: 1.0,
                timestamp: Some(t1),
            });
            nest_col.interfaces.insert(vname.to_string(), v);
        }
        nest_col.apply_virtual_inherited_speeds(Some(t1));
        assert_eq!(
            nest_col
                .interfaces
                .get("wlan_nest.10.20")
                .unwrap()
                .inherited_speed_source
                .as_deref(),
            Some("wlan_nest"),
            "VLAN anidada sin velocidad debe guardar el ancestro físico wlan_nest, no wlan_nest.10"
        );
        let iw_400 =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 400.0 MBit/s\n".to_string();
        nest_col
            .apply_wifi_link_results(t1, vec![("wlan_nest".to_string(), Some(1), Some(iw_400))]);
        let v20_nest = nest_col.interfaces.get("wlan_nest.10.20").unwrap();
        assert_eq!(
            v20_nest.history.back().unwrap().negotiated_bps,
            400_000_000.0,
            "La muestra histórica de wlan_nest.10.20 debe actualizarse a 400 Mbps al responder iw"
        );
        assert!(v20_nest.history.back().unwrap().speed_known);
        assert!(
            v20_nest.is_saturated,
            "300M sobre 400M Wi-Fi (>=65%) debe activar saturación inmediatamente en wlan_nest.10.20"
        );

        // 10. B04, B08 y B12: parse_proc_net_dev_bytes e ingest_proc_net_dev_bytes conservan la interfaz e historial ante contadores inválidos
        let mut raw_dev = Vec::new();
        raw_dev.extend_from_slice(b"Inter-|   Receive |  Transmit\n");
        raw_dev.extend_from_slice(
            b" face |bytes packets errs drop fifo frame compressed multicast|bytes packets\n",
        );
        raw_dev.extend_from_slice(b"  eth0: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n");
        raw_dev.extend_from_slice(b"  bad\xff: 999 9 0 0 0 0 0 0 999 9 0 0 0 0 0 0\n");
        raw_dev.extend_from_slice(b"  eth1: notanumber 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n");
        raw_dev.extend_from_slice(b"wlp3s0: 3000 30 0 0 0 0 0 0 4000 40 0 0 0 0 0 0\n");
        let parsed = parse_proc_net_dev_bytes(&raw_dev).expect("cabecera válida");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0], ("eth0".to_string(), Some((1000, 10, 2000, 20))));
        assert_eq!(parsed[1], ("eth1".to_string(), None));
        assert_eq!(
            parsed[2],
            ("wlp3s0".to_string(), Some((3000, 30, 4000, 40)))
        );
        // B15 / B08: contenido vacío o truncado (incluso con ambas cabeceras pero sin ninguna interfaz) devuelve None
        assert!(parse_proc_net_dev_bytes(b"").is_none());
        assert!(parse_proc_net_dev_bytes(b"Inter-| Receive\n").is_none());
        assert!(parse_proc_net_dev_bytes(b"Inter-| Receive\n face |bytes\n").is_none());
        assert!(parse_proc_net_dev_bytes(
            b"Inter-| Receive\n face |bytes\n  lo: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0"
        )
        .is_none());
        assert!(parse_proc_net_dev_bytes(b"linea invalida\notra invalida\n").is_none());
        assert_eq!(
            parse_proc_net_dev_bytes(
                b"Inter-| Receive\n face |bytes\n  lo: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n"
            ),
            Some(Vec::new())
        );

        let mut b12_col = NetworkCollector::new();
        b12_col.interfaces.clear();
        let dev_hdr = "Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets\n";
        let dev_t0 = format!("{dev_hdr}  eth_b12: 1000000 10 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n");
        let dev_t1 = format!("{dev_hdr}  eth_b12: 1125000 20 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n");
        let dev_bad = format!("{dev_hdr}  eth_b12: badval 20 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n");
        let dev_t3 = format!("{dev_hdr}  eth_b12: 1375000 40 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n");
        let b12_t0 = t1 - Duration::from_secs(3);
        let b12_t1 = t1 - Duration::from_secs(2);
        let b12_t2 = t1 - Duration::from_secs(1);
        let b12_t3 = t1;
        assert!(b12_col
            .ingest_proc_net_dev_bytes(dev_t0.as_bytes(), b12_t0, 1.0)
            .is_some());
        let orig_id = b12_col.interfaces.get("eth_b12").unwrap().instance_id;
        assert!(b12_col
            .ingest_proc_net_dev_bytes(dev_t1.as_bytes(), b12_t1, 1.0)
            .is_some());
        assert_eq!(
            b12_col
                .interfaces
                .get("eth_b12")
                .unwrap()
                .history
                .back()
                .unwrap()
                .rx_bps,
            1_000_000.0
        );
        // B15: lectura vacía no debe eliminar eth_b12
        assert!(b12_col
            .ingest_proc_net_dev_bytes(b"", b12_t2, 1.0)
            .is_none());
        assert!(b12_col.interfaces.contains_key("eth_b12"));
        // Lectura inválida en t2: conserva la interfaz, instance_id, contadores e historial
        let (_, removed_bad) = b12_col
            .ingest_proc_net_dev_bytes(dev_bad.as_bytes(), b12_t2, 1.0)
            .expect("cabecera válida");
        assert!(
            !removed_bad,
            "Una lectura con contadores inválidos no debe eliminar la interfaz"
        );
        let e_bad = b12_col.interfaces.get("eth_b12").unwrap();
        assert_eq!(e_bad.instance_id, orig_id);
        assert!(!e_bad.last_sample_valid);
        assert_eq!(e_bad.last_rx_bytes, 1_125_000);
        // Al recuperarse en t3 (+2s desde t1, +250000 bytes => 1_000_000 bps), no hay pico ficticio
        assert!(b12_col
            .ingest_proc_net_dev_bytes(dev_t3.as_bytes(), b12_t3, 1.0)
            .is_some());
        let e_rec = b12_col.interfaces.get("eth_b12").unwrap();
        assert_eq!(e_rec.instance_id, orig_id);
        assert!(e_rec.last_sample_valid);
        assert!((e_rec.history.back().unwrap().rx_bps - 1_000_000.0).abs() < 1.0);

        // 11. B07 y B13: PendingInherited(None) sin ancestro al tomar la muestra no adopta Wi-Fi aparecido después
        let mut b07_col = NetworkCollector::new();
        b07_col.interfaces.clear();
        let mut b07_wifi = InterfaceData::new("wlan_b07".to_string(), 0, 0, 0, 0);
        b07_wifi.is_up = true;
        b07_wifi.is_wifi = true;
        b07_wifi.duplex = DuplexMode::HalfDuplexWifi;
        b07_wifi.speed_known = false;
        b07_wifi.instance_id = 1;
        b07_wifi.last_sample_valid = true;
        b07_wifi.history.push_back(TrafficSample {
            rx_bps: 50_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        b07_col.interfaces.insert("wlan_b07".to_string(), b07_wifi);
        let mut b07_tun = InterfaceData::new("tun_b07".to_string(), 0, 0, 0, 0);
        b07_tun.is_up = true;
        b07_tun.duplex = DuplexMode::Virtual;
        b07_tun.has_own_speed = false;
        b07_tun.speed_known = false;
        b07_tun.last_sample_valid = true;
        b07_tun.history.push_back(TrafficSample {
            rx_bps: 50_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: false,
            uses_shared_medium: false,
            speed_origin: SampleSpeedOrigin::PendingInherited(None),
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        b07_col.interfaces.insert("tun_b07".to_string(), b07_tun);
        let iw_b07 =
            "Connected to aa:bb:cc\n\tSSID: Casa\n\ttx bitrate: 300.0 MBit/s\n".to_string();
        b07_col.apply_wifi_link_results(
            t1,
            vec![("wlan_b07".to_string(), Some(1), Some(iw_b07.clone()))],
        );
        let b07_wifi_sample = b07_col
            .interfaces
            .get("wlan_b07")
            .unwrap()
            .history
            .back()
            .unwrap();
        assert!(
            b07_wifi_sample.speed_known,
            "La placa física wlan_b07 debe actualizar su muestra histórica en t1"
        );
        assert_eq!(b07_wifi_sample.negotiated_bps, 300_000_000.0);
        let b07_sample = b07_col
            .interfaces
            .get("tun_b07")
            .unwrap()
            .history
            .back()
            .unwrap();
        assert!(
            !b07_sample.speed_known,
            "PendingInherited(None) debe conservar speed_known=false incluso cuando historical_wifi_updates está poblado"
        );
        assert_eq!(b07_sample.negotiated_bps, 100_000_000.0);

        // 12. B14: túnel con ancestro Wi-Fi identificado corrige su muestra histórica aunque la placa física no tenga muestra en t1
        let mut b14_col = NetworkCollector::new();
        b14_col.interfaces.clear();
        let mut b14_wifi = InterfaceData::new("wlan_b14".to_string(), 0, 0, 0, 0);
        b14_wifi.is_up = true;
        b14_wifi.is_wifi = true;
        b14_wifi.duplex = DuplexMode::HalfDuplexWifi;
        b14_wifi.speed_known = false;
        b14_wifi.instance_id = 1;
        b14_wifi.last_sample_valid = false; // Sin muestra física en t1 (ej. contadores malformados)
        b14_col.interfaces.insert("wlan_b14".to_string(), b14_wifi);
        let mut b14_tun = InterfaceData::new("tun_b14".to_string(), 0, 0, 0, 0);
        b14_tun.is_up = true;
        b14_tun.duplex = DuplexMode::Virtual;
        b14_tun.has_own_speed = false;
        b14_tun.speed_known = false;
        b14_tun.inherited_duplex = Some(DuplexMode::HalfDuplexWifi);
        b14_tun.inherited_speed_source = Some("wlan_b14".to_string());
        b14_tun.last_sample_valid = true;
        b14_tun.history.push_back(TrafficSample {
            rx_bps: 220_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::PendingInherited(Some("wlan_b14".to_string())),
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        b14_col.interfaces.insert("tun_b14".to_string(), b14_tun);
        b14_col.apply_wifi_link_results(t1, vec![("wlan_b14".to_string(), Some(1), Some(iw_b07))]);
        let b14_tun_after = b14_col.interfaces.get("tun_b14").unwrap();
        let b14_sample = b14_tun_after.history.back().unwrap();
        assert!(
            b14_sample.speed_known,
            "La muestra válida del túnel en t1 debe actualizarse aunque wlan_b14 no tuviera muestra en t1"
        );
        assert_eq!(b14_sample.negotiated_bps, 300_000_000.0);
        assert!(
            b14_tun_after.is_saturated,
            "220M sobre 300M Wi-Fi (>=65%) debe activar saturación en tun_b14"
        );

        // 13. B10: parse_ss_users_field no confunde "pid=..." dentro del nombre del proceso
        let (c1, p1) = parse_ss_users_field(r#"users:(("pid=123",pid=4567,fd=8))"#);
        assert_eq!(c1, "pid=123");
        assert_eq!(p1, Some(4567));
        let (c2, p2) = parse_ss_users_field(r#"users:(("firefox",pid=999,fd=12))"#);
        assert_eq!(c2, "firefox");
        assert_eq!(p2, Some(999));
    }
}
