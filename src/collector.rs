use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

pub const HISTORY_LEN: usize = 301;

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

#[derive(Debug, Clone)]
pub struct ProcessNetInfo {
    pub proto: String,
    pub pid: Option<u32>,
    pub comm: String,
    pub local: String,
    pub peer: String,
    pub state: String,
    pub iface: Option<String>,
    pub queue_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplexMode {
    HalfDuplexWifi,
    HalfDuplexWired,
    FullDuplex,
    Virtual,
}

impl DuplexMode {
    pub fn is_shared_medium(self) -> bool {
        matches!(self, DuplexMode::HalfDuplexWifi | DuplexMode::HalfDuplexWired)
    }

    pub fn label(self) -> &'static str {
        match self {
            DuplexMode::HalfDuplexWifi => "Half-Duplex (802.11 CSMA/CA)",
            DuplexMode::HalfDuplexWired => "Half-Duplex",
            DuplexMode::FullDuplex => "Full-Duplex",
            DuplexMode::Virtual => "Túnel / Virtual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScaleMode {
    /// Escala fija Unscaled: 100% = Capacidad PHY negociada en la interfaz
    UnscaledPhy100,
    /// Escala fija Goodput: 100% = 65% del PHY en Wi-Fi (techo real CSMA/CA), 100% en Ethernet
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
            (ScaleMode::FixedMbps(a), ScaleMode::FixedMbps(b)) => (a - b).abs() < 0.05,
            _ => false,
        }
    }

    pub fn label(self) -> String {
        match self {
            ScaleMode::UnscaledPhy100 => "FIJA 100% PHY (Vínculo)".to_string(),
            ScaleMode::UnscaledGoodput65 => "FIJA 100% Goodput (65% PHY)".to_string(),
            ScaleMode::FixedMbps(mbps) => {
                if (mbps - mbps.round()).abs() < 0.05 {
                    format!("FIJA ISP / Manual ({:.0} Mbps)", mbps)
                } else {
                    format!("FIJA ISP / Manual ({:.1} Mbps)", mbps)
                }
            }
            ScaleMode::AutoScale => "AUTO-ESCALA (Zoom)".to_string(),
        }
    }

    pub fn short_preset_label(self) -> String {
        match self {
            ScaleMode::UnscaledPhy100 => "100% Vínculo PHY (Auto-negociado)".to_string(),
            ScaleMode::UnscaledGoodput65 => "65% Goodput Wi-Fi CSMA/CA".to_string(),
            ScaleMode::FixedMbps(mbps) => {
                if (mbps - 1000.0).abs() < 0.1 {
                    "ISP 1000 Mbps (1 Gbps)".to_string()
                } else {
                    format!("ISP {:.0} Mbps", mbps)
                }
            }
            ScaleMode::AutoScale => "Auto-Escala (Zoom dinámico)".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrafficSample {
    pub rx_bps: f64,
    pub tx_bps: f64,
}

#[derive(Debug, Clone)]
pub struct InterfaceData {
    pub name: String,
    pub is_up: bool,
    pub is_wifi: bool,
    pub duplex: DuplexMode,
    pub negotiated_bps: f64,
    pub tx_phy_mbps: f64,
    pub rx_phy_mbps: f64,
    pub ssid: String,
    pub signal_dbm: Option<i32>,
    pub mcs_detail: String,
    pub last_rx_bytes: u64,
    pub last_tx_bytes: u64,
    pub last_rx_packets: u64,
    pub last_tx_packets: u64,
    pub rx_packets_delta: u64,
    pub tx_packets_delta: u64,
    pub rx_peak_hold_bps: f64,
    pub tx_peak_hold_bps: f64,
    pub rx_peak_hold_timer: u8,
    pub tx_peak_hold_timer: u8,
    pub is_saturated: bool,
    pub samples_collected: usize,
    pub history: VecDeque<TrafficSample>,
}

impl InterfaceData {
    pub fn new(name: String, rx_bytes: u64, tx_bytes: u64, rx_packets: u64, tx_packets: u64) -> Self {
        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back(TrafficSample {
                rx_bps: 0.0,
                tx_bps: 0.0,
            });
        }
        let is_wifi = Path::new(&format!("/sys/class/net/{}/wireless", name)).exists()
            || name.starts_with("wl");
        let has_hw_device = Path::new(&format!("/sys/class/net/{}/device", name)).exists();
        let duplex = if is_wifi {
            DuplexMode::HalfDuplexWifi
        } else if !has_hw_device
            || name.starts_with("tailscale")
            || name.starts_with("tun")
            || name.starts_with("wg")
        {
            DuplexMode::Virtual
        } else {
            DuplexMode::FullDuplex
        };

        let oper = fs::read_to_string(format!("/sys/class/net/{}/operstate", name))
            .unwrap_or_default();
        let oper_trim = oper.trim();
        let is_up = oper_trim == "up" || oper_trim == "unknown";

        Self {
            name,
            is_up,
            is_wifi,
            duplex,
            negotiated_bps: 100_000_000.0,
            tx_phy_mbps: 100.0,
            rx_phy_mbps: 100.0,
            ssid: String::new(),
            signal_dbm: None,
            mcs_detail: String::new(),
            last_rx_bytes: rx_bytes,
            last_tx_bytes: tx_bytes,
            last_rx_packets: rx_packets,
            last_tx_packets: tx_packets,
            rx_packets_delta: 0,
            tx_packets_delta: 0,
            rx_peak_hold_bps: 0.0,
            tx_peak_hold_bps: 0.0,
            rx_peak_hold_timer: 0,
            tx_peak_hold_timer: 0,
            is_saturated: false,
            samples_collected: 0,
            history,
        }
    }

    /// Devuelve el techo del 100% del eje Y en bits/s según el modo de escala elegido
    pub fn effective_ceiling_bps(&self, mode: ScaleMode) -> f64 {
        match mode {
            ScaleMode::UnscaledPhy100 => self.negotiated_bps.max(1_000_000.0),
            ScaleMode::UnscaledGoodput65 => {
                if self.is_wifi {
                    (self.negotiated_bps * 0.65).max(1_000_000.0)
                } else {
                    self.negotiated_bps.max(1_000_000.0)
                }
            }
            ScaleMode::FixedMbps(mbps) => (mbps.max(0.1)) * 1_000_000.0,
            ScaleMode::AutoScale => {
                let mut peak = 100_000.0_f64; // mínimo 100 Kbps en auto-escala
                for s in &self.history {
                    let v = if self.duplex.is_shared_medium() {
                        s.rx_bps + s.tx_bps
                    } else {
                        s.rx_bps.max(s.tx_bps)
                    };
                    if v > peak {
                        peak = v;
                    }
                }
                peak * 1.15
            }
        }
    }

    pub fn stats_rx(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut sum_v = 0.0_f64;
        for s in &self.history {
            if s.rx_bps > max_v {
                max_v = s.rx_bps;
            }
            sum_v += s.rx_bps;
        }
        let avg_v = if self.samples_collected == 0 {
            0.0
        } else {
            sum_v / (self.samples_collected as f64)
        };
        let cur_v = self.history.back().map(|s| s.rx_bps).unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }

    pub fn stats_tx(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut sum_v = 0.0_f64;
        for s in &self.history {
            if s.tx_bps > max_v {
                max_v = s.tx_bps;
            }
            sum_v += s.tx_bps;
        }
        let avg_v = if self.samples_collected == 0 {
            0.0
        } else {
            sum_v / (self.samples_collected as f64)
        };
        let cur_v = self.history.back().map(|s| s.tx_bps).unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }

    pub fn stats_total_half_duplex(&self) -> (f64, f64, f64) {
        let mut max_v = 0.0_f64;
        let mut sum_v = 0.0_f64;
        for s in &self.history {
            let tot = s.rx_bps + s.tx_bps;
            if tot > max_v {
                max_v = tot;
            }
            sum_v += tot;
        }
        let avg_v = if self.samples_collected == 0 {
            0.0
        } else {
            sum_v / (self.samples_collected as f64)
        };
        let cur_v = self
            .history
            .back()
            .map(|s| s.rx_bps + s.tx_bps)
            .unwrap_or(0.0);
        (max_v, avg_v, cur_v)
    }
}

pub struct NetworkCollector {
    pub interfaces: BTreeMap<String, InterfaceData>,
    pub top_processes: Vec<ProcessNetInfo>,
    pub show_top_processes: bool,
    ip_to_iface: BTreeMap<String, String>,
    last_sample_time: Instant,
    tick_counter: u64,
}

impl NetworkCollector {
    pub fn new() -> Self {
        let mut collector = Self {
            interfaces: BTreeMap::new(),
            top_processes: Vec::new(),
            show_top_processes: false,
            ip_to_iface: BTreeMap::new(),
            last_sample_time: Instant::now(),
            tick_counter: 0,
        };
        collector.sample();
        collector
    }

    pub fn sample(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_sample_time).as_secs_f64();
        let is_initial = self.interfaces.is_empty();
        if !is_initial && dt < 0.05 {
            return;
        }
        self.last_sample_time = now;
        let mut inserted_new = false;

        if let Ok(content) = fs::read_to_string("/proc/net/dev") {
            let mut seen = BTreeSet::new();
            for line in content.lines().skip(2) {
                let Some((iface_raw, rest)) = line.split_once(':') else {
                    continue;
                };
                let iface = iface_raw.trim();
                if iface == "lo" || iface.starts_with("veth") || iface.starts_with("br-") || iface.starts_with("docker") {
                    continue;
                }

                let cols: Vec<&str> = rest.split_whitespace().collect();
                if cols.len() < 10 {
                    continue;
                }
                seen.insert(iface.to_string());

                let rx_bytes = cols[0].parse::<u64>().unwrap_or(0);
                let rx_packets = cols[1].parse::<u64>().unwrap_or(0);
                let tx_bytes = cols[8].parse::<u64>().unwrap_or(0);
                let tx_packets = cols[9].parse::<u64>().unwrap_or(0);

                if let Some(entry) = self.interfaces.get_mut(iface) {
                    let d_rx = rx_bytes.saturating_sub(entry.last_rx_bytes);
                    let d_tx = tx_bytes.saturating_sub(entry.last_tx_bytes);
                    let d_rx_pkt = rx_packets.saturating_sub(entry.last_rx_packets);
                    let d_tx_pkt = tx_packets.saturating_sub(entry.last_tx_packets);
                    let rx_bps = (d_rx as f64 * 8.0) / dt;
                    let tx_bps = (d_tx as f64 * 8.0) / dt;

                    entry.rx_packets_delta = d_rx_pkt;
                    entry.tx_packets_delta = d_tx_pkt;

                    // Retención de pico (Peak Hold)
                    if rx_bps >= entry.rx_peak_hold_bps {
                        entry.rx_peak_hold_bps = rx_bps;
                        entry.rx_peak_hold_timer = 3;
                    } else if entry.rx_peak_hold_timer > 0 {
                        entry.rx_peak_hold_timer -= 1;
                    } else {
                        entry.rx_peak_hold_bps = (entry.rx_peak_hold_bps * 0.90).max(rx_bps);
                    }

                    if tx_bps >= entry.tx_peak_hold_bps {
                        entry.tx_peak_hold_bps = tx_bps;
                        entry.tx_peak_hold_timer = 3;
                    } else if entry.tx_peak_hold_timer > 0 {
                        entry.tx_peak_hold_timer -= 1;
                    } else {
                        entry.tx_peak_hold_bps = (entry.tx_peak_hold_bps * 0.90).max(tx_bps);
                    }

                    // Alerta de saturación / contención Wi-Fi / Ethernet
                    let tot_rate = if entry.duplex.is_shared_medium() {
                        rx_bps + tx_bps
                    } else {
                        rx_bps.max(tx_bps)
                    };
                    let sat_thresh = if entry.is_wifi { 0.65 } else { 0.90 };
                    entry.is_saturated = tot_rate >= (entry.negotiated_bps * sat_thresh);

                    if entry.history.len() >= HISTORY_LEN {
                        entry.history.pop_front();
                    }
                    entry.history.push_back(TrafficSample { rx_bps, tx_bps });
                    entry.samples_collected = (entry.samples_collected + 1).min(HISTORY_LEN);

                    entry.last_rx_bytes = rx_bytes;
                    entry.last_tx_bytes = tx_bytes;
                    entry.last_rx_packets = rx_packets;
                    entry.last_tx_packets = tx_packets;
                } else {
                    self.interfaces.insert(
                        iface.to_string(),
                        InterfaceData::new(iface.to_string(), rx_bytes, tx_bytes, rx_packets, tx_packets),
                    );
                    inserted_new = true;
                }
            }
            self.interfaces.retain(|name, _| seen.contains(name));
        }

        self.tick_counter += 1;
        if inserted_new || self.tick_counter % 3 == 1 {
            self.refresh_link_negotiation();
        }

        if self.show_top_processes && self.tick_counter % 2 == 0 {
            self.refresh_top_processes();
        }
    }

    pub fn refresh_top_processes(&mut self) {
        if self.ip_to_iface.is_empty() {
            self.refresh_ip_map();
        }
        if let Ok(output) = Command::new("ss").args(["-tupn"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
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
                    if let Some(start) = proc_str.find("((\"") {
                        if let Some(end) = proc_str[start + 3..].find('"') {
                            comm = proc_str[start + 3..start + 3 + end].to_string();
                        }
                    }
                    if let Some(pstart) = proc_str.find("pid=") {
                        let rest = &proc_str[pstart + 4..];
                        let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        pid = num_str.parse::<u32>().ok();
                    }
                }

                let iface = resolve_local_iface(&local, &self.ip_to_iface);

                list.push(ProcessNetInfo {
                    proto,
                    pid,
                    comm,
                    local,
                    peer,
                    state,
                    iface,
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
            self.top_processes = list;
        }
    }

    fn refresh_ip_map(&mut self) {
        let mut map = BTreeMap::new();
        if let Ok(output) = Command::new("ip").args(["-o", "addr", "show"]).output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    // Formato: "2: wlp3s0    inet 192.168.1.10/24 ..."
                    if parts.len() >= 4 && (parts[2] == "inet" || parts[2] == "inet6") {
                        let iface = parts[1].to_string();
                        let ip = parts[3].split('/').next().unwrap_or("").to_string();
                        if !ip.is_empty() {
                            map.insert(ip, iface);
                        }
                    }
                }
            }
        }
        self.ip_to_iface = map;
    }

    pub fn refresh_link_negotiation(&mut self) {
        if self.show_top_processes {
            self.refresh_ip_map();
        }
        let mut primary_phy_bps: Option<f64> = None;
        let mut has_own_speed = BTreeSet::new();

        for iface in self.interfaces.values_mut() {
            let oper = fs::read_to_string(format!("/sys/class/net/{}/operstate", iface.name))
                .unwrap_or_default();
            let oper_trim = oper.trim();
            iface.is_up = oper_trim == "up" || oper_trim == "unknown";

            if iface.is_wifi {
                iface.duplex = DuplexMode::HalfDuplexWifi;
                if let Some(text) = run_iw_link(&iface.name) {
                    if text.contains("Not connected") {
                        iface.is_up = false;
                        iface.ssid = "Desconectado".to_string();
                        iface.signal_dbm = None;
                        iface.mcs_detail.clear();
                        iface.tx_phy_mbps = 0.0;
                        iface.rx_phy_mbps = 0.0;
                        iface.negotiated_bps = 100_000_000.0;
                        iface.is_saturated = false;
                    } else if !text.trim().is_empty() {
                        iface.is_up = true;
                        let mut tx_mbps = 0.0_f64;
                        let mut rx_mbps = 0.0_f64;
                        for line in text.lines() {
                            let l = line.trim();
                            if let Some(rest) = l.strip_prefix("SSID:") {
                                iface.ssid = rest.trim().to_string();
                            } else if let Some(rest) = l.strip_prefix("signal:") {
                                let num_str = rest.split_whitespace().next().unwrap_or("-50");
                                iface.signal_dbm = num_str.parse::<i32>().ok();
                            } else if let Some(rest) = l.strip_prefix("tx bitrate:") {
                                let parts: Vec<&str> = rest.split_whitespace().collect();
                                if let Some(first) = parts.first() {
                                    tx_mbps = first.parse::<f64>().unwrap_or(0.0);
                                }
                                if parts.len() > 2 {
                                    iface.mcs_detail = parts[2..].join(" ");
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
                            iface.tx_phy_mbps = if tx_mbps > 0.0 { tx_mbps } else { negotiated_mbps };
                            iface.rx_phy_mbps = if rx_mbps > 0.0 { rx_mbps } else { negotiated_mbps };
                            iface.negotiated_bps = negotiated_mbps * 1_000_000.0;
                            primary_phy_bps = Some(
                                primary_phy_bps.map_or(iface.negotiated_bps, |p| p.max(iface.negotiated_bps)),
                            );
                        }
                    }
                }
            } else {
                let speed_str = fs::read_to_string(format!("/sys/class/net/{}/speed", iface.name))
                    .unwrap_or_default();
                if let Ok(spd_mbps) = speed_str.trim().parse::<f64>() {
                    if spd_mbps > 0.0 && spd_mbps <= 10_000_000.0 {
                        iface.negotiated_bps = spd_mbps * 1_000_000.0;
                        iface.tx_phy_mbps = spd_mbps;
                        iface.rx_phy_mbps = spd_mbps;
                        has_own_speed.insert(iface.name.clone());
                        if iface.is_up && iface.duplex != DuplexMode::Virtual {
                            primary_phy_bps = Some(
                                primary_phy_bps.map_or(iface.negotiated_bps, |p| p.max(iface.negotiated_bps)),
                            );
                        }
                    }
                }
                if iface.duplex != DuplexMode::Virtual {
                    let dup_str = fs::read_to_string(format!("/sys/class/net/{}/duplex", iface.name))
                        .unwrap_or_default();
                    match dup_str.trim() {
                        "half" => iface.duplex = DuplexMode::HalfDuplexWired,
                        "full" => iface.duplex = DuplexMode::FullDuplex,
                        _ => {}
                    }
                }
            }
        }

        // Para interfaces virtuales sin speed propio (ej. tailscale0, wg0), heredar capacidad del vínculo físico activo
        let inherited_bps = primary_phy_bps.unwrap_or(100_000_000.0);
        for iface in self.interfaces.values_mut() {
            if iface.duplex == DuplexMode::Virtual && !has_own_speed.contains(&iface.name) {
                iface.negotiated_bps = inherited_bps;
                iface.tx_phy_mbps = inherited_bps / 1_000_000.0;
                iface.rx_phy_mbps = inherited_bps / 1_000_000.0;
            }
        }
    }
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

fn run_iw_link(iface_name: &str) -> Option<String> {
    for bin in ["iw", "/usr/sbin/iw", "/sbin/iw"] {
        if let Ok(output) = Command::new(bin).args(["dev", iface_name, "link"]).output() {
            if output.status.success() {
                return Some(String::from_utf8_lossy(&output.stdout).into_owned());
            }
            return None;
        }
    }
    None
}

fn resolve_local_iface(local: &str, ip_to_iface: &BTreeMap<String, String>) -> Option<String> {
    // Quitar el puerto final (ej. "192.168.1.10:54321" o "[fe80::1%wlp3s0]:1234")
    let host = local.rsplit_once(':').map(|(h, _)| h).unwrap_or(local);
    let host = host.trim_start_matches('[').trim_end_matches(']');

    if let Some((ip_part, iface_part)) = host.split_once('%') {
        if !iface_part.is_empty() {
            return Some(iface_part.to_string());
        }
        let clean = ip_part.strip_prefix("::ffff:").unwrap_or(ip_part);
        return ip_to_iface.get(clean).cloned();
    }

    let clean = host.strip_prefix("::ffff:").unwrap_or(host);
    ip_to_iface.get(clean).cloned()
}

pub fn format_bps(bps: f64) -> String {
    if bps >= 1_000_000_000.0 {
        format!("{:.2} Gbps", bps / 1_000_000_000.0)
    } else if bps >= 1_000_000.0 {
        format!("{:.2} Mbps", bps / 1_000_000.0)
    } else if bps >= 1_000.0 {
        format!("{:.1} Kbps", bps / 1_000.0)
    } else {
        format!("{:.0} bps", bps)
    }
}
