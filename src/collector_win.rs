use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetAdaptersAddresses, GetExtendedTcpTable, GetExtendedUdpTable, GetIfTable2,
    GetIpForwardTable2, GetIpInterfaceTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_PROP_VIRTUAL,
    IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
    MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_TABLE, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID,
    MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::NetworkManagement::WiFi::{
    wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::collector::{
    is_loopback_socket, resolve_local_ifaces, update_peak_hold, visible_top_processes, BootInstant,
    DuplexMode, InterfaceData, ProcessNetInfo, ProcessQueryStatus, SampleSpeedOrigin,
    TrafficSample, HISTORY_LEN,
};

struct WinWifiInfo {
    ssid: String,
    signal_dbm: Option<i32>,
    tx_phy_mbps: f64,
    rx_phy_mbps: f64,
    connected: bool,
}

struct WifiProbeResult {
    requested_at: BootInstant,
    /// `(instance_id, link_epoch)` por interfaz al despachar la consulta WLAN
    epochs: BTreeMap<String, (u64, u64)>,
    by_guid: BTreeMap<[u8; 16], WinWifiInfo>,
}

struct ProcProbeResult {
    generation: u64,
    ip_map_ok: bool,
    status: ProcessQueryStatus,
    processes: Vec<ProcessNetInfo>,
}

pub struct NetworkCollector {
    pub interfaces: BTreeMap<String, InterfaceData>,
    pub top_processes: Vec<ProcessNetInfo>,
    pub process_status: ProcessQueryStatus,
    pub ip_map_available: bool,
    pub show_top_processes: bool,
    last_sample_time: BootInstant,
    tick_counter: u64,
    next_instance_id: u64,
    iface_guids: BTreeMap<String, [u8; 16]>,
    wifi_link_epochs: BTreeMap<String, u64>,
    wifi_res_tx: Sender<WifiProbeResult>,
    wifi_rx: Receiver<WifiProbeResult>,
    wifi_probe_in_flight: bool,
    proc_tx: Sender<u64>,
    proc_rx: Receiver<ProcProbeResult>,
    proc_probe_in_flight: bool,
    proc_generation: u64,
    proc_pending_rescan: bool,
}

impl NetworkCollector {
    pub fn new() -> Self {
        let (wifi_res_tx, wifi_res_rx) = mpsc::channel::<WifiProbeResult>();
        let (proc_req_tx, proc_req_rx) = mpsc::channel::<u64>();
        let (proc_res_tx, proc_res_rx) = mpsc::channel::<ProcProbeResult>();

        thread::spawn(move || {
            while let Ok(generation) = proc_req_rx.recv() {
                let (ip_map_ok, ip_map) = query_windows_ip_map();
                let (status, processes) = query_windows_sockets(&ip_map);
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
            next_instance_id: 1,
            iface_guids: BTreeMap::new(),
            wifi_link_epochs: BTreeMap::new(),
            wifi_res_tx,
            wifi_rx: wifi_res_rx,
            wifi_probe_in_flight: false,
            proc_tx: proc_req_tx,
            proc_rx: proc_res_rx,
            proc_probe_in_flight: false,
            proc_generation: 0,
            proc_pending_rescan: false,
        };
        collector.sample(false);
        collector
    }

    pub fn poll_async_results(
        &mut self,
        proc_filter: Option<&str>,
        drawer_visible: bool,
    ) -> (bool, bool) {
        let mut wifi_changed = false;
        let mut proc_changed = false;

        while let Ok(res) = self.wifi_rx.try_recv() {
            self.wifi_probe_in_flight = false;
            if self.apply_wifi_results(res) {
                wifi_changed = true;
            }
        }

        while let Ok(res) = self.proc_rx.try_recv() {
            self.proc_probe_in_flight = false;
            if res.generation != self.proc_generation {
                if self.proc_pending_rescan && drawer_visible {
                    self.request_top_processes();
                } else {
                    self.proc_pending_rescan = false;
                }
                continue;
            }
            self.proc_pending_rescan = false;
            let prev_vis: Vec<ProcessNetInfo> =
                visible_top_processes(&self.top_processes, proc_filter)
                    .into_iter()
                    .cloned()
                    .collect();
            let new_vis: Vec<ProcessNetInfo> = visible_top_processes(&res.processes, proc_filter)
                .into_iter()
                .cloned()
                .collect();
            if self.ip_map_available != res.ip_map_ok
                || self.process_status != res.status
                || prev_vis != new_vis
            {
                proc_changed = true;
            }
            self.ip_map_available = res.ip_map_ok;
            self.process_status = res.status;
            self.top_processes = res.processes;
        }

        (wifi_changed, proc_changed)
    }

    pub fn request_top_processes(&mut self) {
        if self.proc_probe_in_flight {
            return;
        }
        if self.proc_tx.send(self.proc_generation).is_ok() {
            self.proc_probe_in_flight = true;
            self.proc_pending_rescan = false;
        }
    }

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
        let mut read_ok = false;

        if let Some(rows) = query_windows_if_table() {
            read_ok = true;
            self.last_sample_time = now;
            let mut seen = BTreeSet::new();

            for row in rows {
                seen.insert(row.name.clone());
                self.iface_guids.insert(row.name.clone(), row.guid_bytes);

                let recreated = self
                    .interfaces
                    .get(&row.name)
                    .is_some_and(|e| e.ifindex.is_some() && e.ifindex != Some(row.ifindex));

                if !recreated {
                    if let Some(entry) = self.interfaces.get_mut(&row.name) {
                        let iface_dt = entry
                            .last_counter_ts
                            .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                            .unwrap_or(dt)
                            .max(0.05);
                        let prev_up = entry.is_up;
                        entry.ifindex = Some(row.ifindex);
                        entry.is_up = row.is_up;
                        entry.is_wifi = row.is_wifi;
                        entry.duplex = row.duplex;
                        entry.has_own_speed = row.has_own_speed;
                        if row.is_wifi && prev_up != row.is_up {
                            let ep = self.wifi_link_epochs.entry(row.name.clone()).or_insert(0);
                            *ep = ep.wrapping_add(1);
                            entry.last_wifi_probe_ts = None;
                        }
                        if row.is_wifi {
                            if !row.is_up {
                                entry.negotiated_bps = 100_000_000.0;
                                entry.speed_known = false;
                                entry.tx_phy_mbps = 0.0;
                                entry.rx_phy_mbps = 0.0;
                                entry.ssid.clear();
                                entry.signal_dbm = None;
                            } else if row.has_own_speed && entry.last_wifi_probe_ts.is_none() {
                                entry.negotiated_bps = row.speed_bps;
                                entry.speed_known = true;
                                let mbps = row.speed_bps / 1_000_000.0;
                                entry.tx_phy_mbps = mbps;
                                entry.rx_phy_mbps = mbps;
                            }
                        } else if row.has_own_speed {
                            entry.negotiated_bps = row.speed_bps;
                            entry.speed_known = true;
                            entry.inherited_duplex = None;
                            entry.inherited_speed_source = None;
                            let mbps = row.speed_bps / 1_000_000.0;
                            entry.tx_phy_mbps = mbps;
                            entry.rx_phy_mbps = mbps;
                        } else if entry.duplex != DuplexMode::Virtual {
                            entry.negotiated_bps = 100_000_000.0;
                            entry.speed_known = false;
                            entry.tx_phy_mbps = 0.0;
                            entry.rx_phy_mbps = 0.0;
                        }

                        entry.last_sample_valid = true;
                        let d_rx = row.rx_bytes.saturating_sub(entry.last_rx_bytes);
                        let d_tx = row.tx_bytes.saturating_sub(entry.last_tx_bytes);
                        let d_rx_pkt = row.rx_packets.saturating_sub(entry.last_rx_packets);
                        let d_tx_pkt = row.tx_packets.saturating_sub(entry.last_tx_packets);
                        let rx_bps = (d_rx as f64 * 8.0) / iface_dt;
                        let tx_bps = (d_tx as f64 * 8.0) / iface_dt;

                        entry.rx_packets_delta = d_rx_pkt;
                        entry.tx_packets_delta = d_tx_pkt;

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

                        entry.last_rx_bytes = row.rx_bytes;
                        entry.last_tx_bytes = row.tx_bytes;
                        entry.last_rx_packets = row.rx_packets;
                        entry.last_tx_packets = row.tx_packets;
                        entry.last_counter_ts = Some(now);
                        continue;
                    }
                }

                let mut new_iface = InterfaceData::new(
                    row.name.clone(),
                    row.rx_bytes,
                    row.tx_bytes,
                    row.rx_packets,
                    row.tx_packets,
                );
                new_iface.ifindex = Some(row.ifindex);
                new_iface.is_up = row.is_up;
                new_iface.is_wifi = row.is_wifi;
                new_iface.duplex = row.duplex;
                new_iface.has_own_speed = row.has_own_speed;
                if row.has_own_speed {
                    new_iface.negotiated_bps = row.speed_bps;
                    new_iface.speed_known = true;
                    let mbps = row.speed_bps / 1_000_000.0;
                    new_iface.tx_phy_mbps = mbps;
                    new_iface.rx_phy_mbps = mbps;
                }
                new_iface.last_counter_ts = Some(now);
                new_iface.instance_id = self.next_instance_id;
                self.next_instance_id = self.next_instance_id.wrapping_add(1);
                self.interfaces.insert(row.name, new_iface);
                inserted_new = true;
            }

            let prev_len = self.interfaces.len();
            self.interfaces.retain(|name, _| seen.contains(name));
            self.iface_guids.retain(|name, _| seen.contains(name));
            self.wifi_link_epochs.retain(|name, _| seen.contains(name));
            removed_any = self.interfaces.len() < prev_len;
        } else {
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

        for iface in self.interfaces.values_mut() {
            iface.window_now = Some(now);
        }

        self.tick_counter += 1;
        if inserted_new || removed_any || self.tick_counter % 3 == 1 {
            self.apply_virtual_inherited_speeds(if read_ok { Some(now) } else { None });
            self.dispatch_wifi_probe(now);
        }

        if read_ok {
            for iface in self.interfaces.values_mut() {
                iface.update_saturation();
            }
        }

        if drawer_visible && self.tick_counter.is_multiple_of(2) {
            self.request_top_processes();
        }
    }

    fn dispatch_wifi_probe(&mut self, requested_at: BootInstant) {
        if self.wifi_probe_in_flight || !self.interfaces.values().any(|i| i.is_wifi) {
            return;
        }
        self.wifi_probe_in_flight = true;
        let epochs: BTreeMap<String, (u64, u64)> = self
            .interfaces
            .iter()
            .filter(|(_, i)| i.is_wifi)
            .map(|(name, i)| {
                let ep = self.wifi_link_epochs.get(name).copied().unwrap_or(0);
                (name.clone(), (i.instance_id, ep))
            })
            .collect();
        let tx = self.wifi_res_tx.clone();
        thread::spawn(move || {
            let by_guid = query_windows_wlan_info();
            let _ = tx.send(WifiProbeResult {
                requested_at,
                epochs,
                by_guid,
            });
        });
    }

    fn apply_wifi_results(&mut self, res: WifiProbeResult) -> bool {
        let mut changed = false;
        let mut updated_wifi: BTreeMap<String, (f64, bool)> = BTreeMap::new();
        let mut any_newer = false;

        for (name, iface) in self.interfaces.iter_mut() {
            if !iface.is_wifi {
                continue;
            }
            let Some(guid) = self.iface_guids.get(name) else {
                continue;
            };
            let is_newer = iface
                .last_wifi_probe_ts
                .map(|prev| res.requested_at >= prev)
                .unwrap_or(true);
            let (new_ssid, new_signal, new_tx, new_rx, new_bps, new_known) =
                match res.by_guid.get(guid) {
                    Some(info) if info.connected => {
                        let best_mbps = info.tx_phy_mbps.max(info.rx_phy_mbps);
                        if best_mbps > 0.0 {
                            (
                                info.ssid.clone(),
                                info.signal_dbm,
                                info.tx_phy_mbps,
                                info.rx_phy_mbps,
                                best_mbps * 1_000_000.0,
                                true,
                            )
                        } else {
                            (
                                info.ssid.clone(),
                                info.signal_dbm,
                                0.0,
                                0.0,
                                100_000_000.0,
                                false,
                            )
                        }
                    }
                    // Desconectada o fallo de WlanQueryInterface: limpiar telemetría previa
                    Some(_) | None => (String::new(), None, 0.0, 0.0, 100_000_000.0, false),
                };

            if let Some(sample) = iface
                .history
                .iter_mut()
                .rev()
                .find(|s| s.timestamp == Some(res.requested_at))
            {
                sample.negotiated_bps = new_bps;
                sample.speed_known = new_known;
            }
            updated_wifi.insert(name.clone(), (new_bps, new_known));

            let cur_epoch = self.wifi_link_epochs.get(name).copied().unwrap_or(0);
            let same_instance_and_epoch =
                res.epochs.get(name).copied() == Some((iface.instance_id, cur_epoch));
            if is_newer && same_instance_and_epoch {
                any_newer = true;
                iface.last_wifi_probe_ts = Some(res.requested_at);
                // B16: si la interfaz ya se desconectó (!iface.is_up) mientras la consulta WLAN
                // estaba en vuelo, no restaurar SSID/señal/PHY obsoletos en el estado vigente
                // (la corrección histórica en `res.requested_at` ya se aplicó arriba).
                let (live_ssid, live_signal, live_tx, live_rx, live_bps, live_known) =
                    if iface.is_up {
                        (new_ssid, new_signal, new_tx, new_rx, new_bps, new_known)
                    } else {
                        (String::new(), None, 0.0, 0.0, 100_000_000.0, false)
                    };
                if iface.ssid != live_ssid
                    || iface.signal_dbm != live_signal
                    || (iface.negotiated_bps - live_bps).abs() > 1.0
                    || iface.speed_known != live_known
                {
                    changed = true;
                }
                iface.ssid = live_ssid;
                iface.signal_dbm = live_signal;
                iface.tx_phy_mbps = live_tx;
                iface.rx_phy_mbps = live_rx;
                iface.negotiated_bps = live_bps;
                iface.speed_known = live_known;
            }
        }

        if !updated_wifi.is_empty() {
            // Propagar corrección histórica a muestras virtuales en `res.requested_at`
            for iface in self.interfaces.values_mut() {
                if iface.duplex == DuplexMode::Virtual {
                    if let Some(sample) = iface
                        .history
                        .iter_mut()
                        .rev()
                        .find(|s| s.timestamp == Some(res.requested_at))
                    {
                        let target_src: Option<&str> = match &sample.speed_origin {
                            SampleSpeedOrigin::OwnOrPhysical => None,
                            SampleSpeedOrigin::Inherited(src) => Some(src.as_str()),
                            SampleSpeedOrigin::PendingInherited(Some(expected)) => {
                                Some(expected.as_str())
                            }
                            SampleSpeedOrigin::PendingInherited(None) => None,
                        };
                        if let Some((src, bps, known)) = target_src.and_then(|s| {
                            updated_wifi
                                .get(s)
                                .copied()
                                .map(|(bps, known)| (s.to_string(), bps, known))
                        }) {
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

        if any_newer {
            self.apply_virtual_inherited_speeds(None);
        }

        if !updated_wifi.is_empty() || any_newer {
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

    fn apply_virtual_inherited_speeds(&mut self, sample_ts: Option<BootInstant>) {
        let default_ifindexes = query_default_route_ifindexes();

        // Mapear ifindex -> (nombre, speed_bps, speed_known, duplex) para físicas activas
        let mut phy_by_idx: BTreeMap<u32, (String, f64, bool, DuplexMode)> = BTreeMap::new();
        let mut fastest_phy: Option<(String, f64, DuplexMode)> = None;
        for iface in self.interfaces.values() {
            if iface.is_up && iface.duplex != DuplexMode::Virtual {
                if let Some(idx) = iface.ifindex {
                    phy_by_idx.insert(
                        idx,
                        (
                            iface.name.clone(),
                            iface.negotiated_bps,
                            iface.speed_known,
                            iface.duplex,
                        ),
                    );
                }
                if iface.speed_known {
                    let replace = fastest_phy
                        .as_ref()
                        .map(|(_, bps, _)| iface.negotiated_bps > *bps)
                        .unwrap_or(true);
                    if replace {
                        fastest_phy =
                            Some((iface.name.clone(), iface.negotiated_bps, iface.duplex));
                    }
                }
            }
        }

        let mut primary_phy: Option<(String, f64, bool, DuplexMode)> = None;
        for idx in default_ifindexes {
            if let Some(found) = phy_by_idx.get(&idx) {
                primary_phy = Some(found.clone());
                break;
            }
        }
        if primary_phy.is_none() {
            if let Some((name, bps, dup)) = fastest_phy {
                primary_phy = Some((name, bps, true, dup));
            }
        }

        for iface in self.interfaces.values_mut() {
            if iface.duplex == DuplexMode::Virtual && !iface.has_own_speed {
                if let Some((ref src, bps, known, dup)) = primary_phy {
                    iface.inherited_duplex = Some(dup);
                    iface.inherited_speed_source = Some(src.clone());
                    if known {
                        iface.negotiated_bps = bps;
                        iface.speed_known = true;
                        let mbps = bps / 1_000_000.0;
                        iface.tx_phy_mbps = mbps;
                        iface.rx_phy_mbps = mbps;
                    } else {
                        iface.negotiated_bps = 100_000_000.0;
                        iface.speed_known = false;
                        iface.tx_phy_mbps = 0.0;
                        iface.rx_phy_mbps = 0.0;
                    }
                } else {
                    iface.inherited_duplex = None;
                    iface.inherited_speed_source = None;
                    iface.negotiated_bps = 100_000_000.0;
                    iface.speed_known = false;
                    iface.tx_phy_mbps = 0.0;
                    iface.rx_phy_mbps = 0.0;
                }
                if let Some(ts) = sample_ts {
                    let uses_wifi = iface.uses_wifi_rules();
                    let uses_shared = iface.uses_shared_medium();
                    let new_origin = if iface.speed_known {
                        match &iface.inherited_speed_source {
                            Some(src) => SampleSpeedOrigin::Inherited(src.clone()),
                            None => SampleSpeedOrigin::PendingInherited(None),
                        }
                    } else {
                        SampleSpeedOrigin::PendingInherited(iface.inherited_speed_source.clone())
                    };
                    if let Some(last) = iface.history.back_mut() {
                        if last.timestamp == Some(ts) {
                            last.negotiated_bps = iface.negotiated_bps;
                            last.speed_known = iface.speed_known;
                            last.uses_wifi_rules = uses_wifi;
                            last.uses_shared_medium = uses_shared;
                            last.speed_origin = new_origin;
                        }
                    }
                }
            }
        }
    }
}

struct WinIfRow {
    name: String,
    ifindex: u32,
    guid_bytes: [u8; 16],
    is_up: bool,
    is_wifi: bool,
    duplex: DuplexMode,
    has_own_speed: bool,
    speed_bps: f64,
    rx_bytes: u64,
    tx_bytes: u64,
    rx_packets: u64,
    tx_packets: u64,
}

fn guid_to_bytes(g: GUID) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&g.data1.to_le_bytes());
    b[4..6].copy_from_slice(&g.data2.to_le_bytes());
    b[6..8].copy_from_slice(&g.data3.to_le_bytes());
    b[8..16].copy_from_slice(&g.data4);
    b
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn is_ignored_windows_adapter(alias: &str, desc: &str) -> bool {
    let a = alias.to_ascii_lowercase();
    let d = desc.to_ascii_lowercase();
    d.contains("wfp ")
        || d.contains("qos packet scheduler")
        || d.contains("kernel debug")
        || d.contains("npcap")
        || d.contains("miniport")
        || d.contains("teredo")
        || d.contains("isatap")
        || d.contains("6to4")
        || a.contains("loopback")
}

fn query_windows_if_table() -> Option<Vec<WinIfRow>> {
    let mut table_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();
    let rc = unsafe { GetIfTable2(&mut table_ptr) };
    if rc != ERROR_SUCCESS || table_ptr.is_null() {
        return None;
    }

    let mut out = Vec::new();
    let mut used_names: BTreeMap<String, usize> = BTreeMap::new();
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows_ptr = (*table_ptr).Table.as_ptr();
        for i in 0..count {
            let row: &MIB_IF_ROW2 = &*rows_ptr.add(i);
            if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hw = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if is_filter {
                continue;
            }
            let alias = utf16_z_to_string(&row.Alias);
            let desc = utf16_z_to_string(&row.Description);
            if alias.is_empty() || is_ignored_windows_adapter(&alias, &desc) {
                continue;
            }
            let is_up = row.OperStatus == IfOperStatusUp;
            let is_wifi = row.Type == IF_TYPE_IEEE80211;
            let is_tunnel_or_virtual = !is_hw
                || row.Type == IF_TYPE_TUNNEL
                || row.Type == IF_TYPE_PROP_VIRTUAL
                || desc.to_ascii_lowercase().contains("wintun")
                || desc.to_ascii_lowercase().contains("wireguard")
                || desc.to_ascii_lowercase().contains("tailscale")
                || desc.to_ascii_lowercase().contains("tap-windows")
                || desc.to_ascii_lowercase().contains("openvpn");

            // Omitir adaptadores virtuales completamente inactivos sin tráfico salvo VPN conocidas
            if is_tunnel_or_virtual
                && !is_up
                && row.InOctets == 0
                && row.OutOctets == 0
                && row.Type != IF_TYPE_ETHERNET_CSMACD
                && row.Type != IF_TYPE_TUNNEL
            {
                continue;
            }

            let duplex = if is_wifi {
                DuplexMode::HalfDuplexWifi
            } else if is_tunnel_or_virtual {
                DuplexMode::Virtual
            } else if is_up {
                DuplexMode::FullDuplex
            } else {
                DuplexMode::Unknown
            };

            let raw_speed = row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed);
            let valid_speed = raw_speed > 0 && raw_speed != u64::MAX;
            // Wintun/Tailscale/TAP en Windows suelen reportar 100 Gbps o 10 Gbps sintéticos:
            // ignorarlos para heredar el techo real y Goodput de la placa física subyacente.
            let has_own_speed = if is_tunnel_or_virtual || !is_up {
                false
            } else {
                valid_speed
            };
            let speed_bps = if has_own_speed {
                raw_speed as f64
            } else {
                100_000_000.0
            };

            let name = match used_names.get_mut(&alias) {
                Some(n) => {
                    *n += 1;
                    format!("{} #{}", alias, *n)
                }
                None => {
                    used_names.insert(alias.clone(), 1);
                    alias
                }
            };

            out.push(WinIfRow {
                name,
                ifindex: row.InterfaceIndex,
                guid_bytes: guid_to_bytes(row.InterfaceGuid),
                is_up,
                is_wifi,
                duplex,
                has_own_speed,
                speed_bps,
                rx_bytes: row.InOctets,
                tx_bytes: row.OutOctets,
                rx_packets: row.InUcastPkts.saturating_add(row.InNUcastPkts),
                tx_packets: row.OutUcastPkts.saturating_add(row.OutNUcastPkts),
            });
        }
        FreeMibTable(table_ptr as *const _);
    }

    Some(out)
}

fn query_windows_wlan_info() -> BTreeMap<[u8; 16], WinWifiInfo> {
    let mut out = BTreeMap::new();
    let mut negotiated_ver = 0u32;
    let mut client_handle = ptr::null_mut();
    let rc = unsafe { WlanOpenHandle(2, ptr::null_mut(), &mut negotiated_ver, &mut client_handle) };
    if rc != ERROR_SUCCESS || client_handle.is_null() {
        return out;
    }

    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
    let rc_enum = unsafe { WlanEnumInterfaces(client_handle, ptr::null_mut(), &mut list_ptr) };
    if rc_enum == ERROR_SUCCESS && !list_ptr.is_null() {
        unsafe {
            let count = (*list_ptr).dwNumberOfItems as usize;
            let items_ptr = (*list_ptr).InterfaceInfo.as_ptr();
            for i in 0..count {
                let info = &*items_ptr.add(i);
                let guid = info.InterfaceGuid;
                let guid_key = guid_to_bytes(guid);
                let connected = info.isState == wlan_interface_state_connected;
                if !connected {
                    out.insert(
                        guid_key,
                        WinWifiInfo {
                            ssid: String::new(),
                            signal_dbm: None,
                            tx_phy_mbps: 0.0,
                            rx_phy_mbps: 0.0,
                            connected: false,
                        },
                    );
                    continue;
                }

                let mut data_size = 0u32;
                let mut data_ptr: *mut core::ffi::c_void = ptr::null_mut();
                let mut opcode_val_type = 0i32;
                let rc_q = WlanQueryInterface(
                    client_handle,
                    &guid,
                    wlan_intf_opcode_current_connection,
                    ptr::null_mut(),
                    &mut data_size,
                    &mut data_ptr,
                    &mut opcode_val_type,
                );
                if rc_q == ERROR_SUCCESS
                    && !data_ptr.is_null()
                    && (data_size as usize) >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
                {
                    let attrs = &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES);
                    let assoc = &attrs.wlanAssociationAttributes;
                    let ssid_len = (assoc.dot11Ssid.uSSIDLength as usize).min(32);
                    let ssid =
                        String::from_utf8_lossy(&assoc.dot11Ssid.ucSSID[..ssid_len]).to_string();
                    let signal_dbm = Some((assoc.wlanSignalQuality as i32) / 2 - 100);
                    let tx_phy_mbps = (assoc.ulTxRate as f64) / 1000.0;
                    let rx_phy_mbps = (assoc.ulRxRate as f64) / 1000.0;
                    out.insert(
                        guid_key,
                        WinWifiInfo {
                            ssid,
                            signal_dbm,
                            tx_phy_mbps,
                            rx_phy_mbps,
                            connected: true,
                        },
                    );
                }
                if !data_ptr.is_null() {
                    WlanFreeMemory(data_ptr);
                }
            }
            WlanFreeMemory(list_ptr as *mut _);
        }
    }

    unsafe {
        WlanCloseHandle(client_handle, ptr::null_mut());
    }
    out
}

fn query_interface_metrics() -> BTreeMap<(u16, u32), u32> {
    let mut out = BTreeMap::new();
    let mut table_ptr: *mut MIB_IPINTERFACE_TABLE = ptr::null_mut();
    let rc = unsafe { GetIpInterfaceTable(AF_UNSPEC, &mut table_ptr) };
    if rc != ERROR_SUCCESS || table_ptr.is_null() {
        return out;
    }
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows_ptr = (*table_ptr).Table.as_ptr();
        for i in 0..count {
            let row = &*rows_ptr.add(i);
            out.insert((row.Family, row.InterfaceIndex), row.Metric);
        }
        FreeMibTable(table_ptr as *const _);
    }
    out
}

fn query_default_route_ifindexes() -> Vec<u32> {
    let iface_metrics = query_interface_metrics();
    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    let rc = unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table_ptr) };
    if rc != ERROR_SUCCESS || table_ptr.is_null() {
        return Vec::new();
    }
    let mut routes: Vec<(u32, u32)> = Vec::new();
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows_ptr = (*table_ptr).Table.as_ptr();
        for i in 0..count {
            let row = &*rows_ptr.add(i);
            if row.DestinationPrefix.PrefixLength == 0 {
                let fam = row.DestinationPrefix.Prefix.si_family;
                let if_metric = iface_metrics
                    .get(&(fam, row.InterfaceIndex))
                    .copied()
                    .unwrap_or(0);
                // Windows calcula la métrica efectiva como Metric de ruta + Metric de interfaz
                let eff_metric = row.Metric.saturating_add(if_metric);
                routes.push((eff_metric, row.InterfaceIndex));
            }
        }
        FreeMibTable(table_ptr as *const _);
    }
    routes.sort_by_key(|(metric, _)| *metric);
    let mut out = Vec::new();
    for (_, idx) in routes {
        if !out.contains(&idx) {
            out.push(idx);
        }
    }
    out
}

fn query_windows_ip_map() -> (bool, BTreeMap<String, Vec<String>>) {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len = 16384u32;
    // Vec<u64> garantiza alineación de 8 bytes requerida por IP_ADAPTER_ADDRESSES_LH
    let mut buf = vec![0u64; (buf_len as usize).div_ceil(8)];

    for _ in 0..4 {
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
        if rc == ERROR_SUCCESS {
            unsafe {
                let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
                while !cur.is_null() {
                    let adapter = &*cur;
                    let name = if !adapter.FriendlyName.is_null() {
                        let mut len = 0usize;
                        while *adapter.FriendlyName.add(len) != 0 {
                            len += 1;
                        }
                        String::from_utf16_lossy(std::slice::from_raw_parts(
                            adapter.FriendlyName,
                            len,
                        ))
                    } else {
                        String::new()
                    };
                    if !name.is_empty() {
                        let mut ua = adapter.FirstUnicastAddress;
                        while !ua.is_null() {
                            let sa = (*ua).Address.lpSockaddr;
                            if !sa.is_null() {
                                let family = (*sa).sa_family;
                                let ip_str = if family == AF_INET {
                                    let sin = &*(sa as *const SOCKADDR_IN);
                                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                                    Some(ip.to_string())
                                } else if family == AF_INET6 {
                                    let sin6 = &*(sa as *const SOCKADDR_IN6);
                                    let ip = Ipv6Addr::from(sin6.sin6_addr.u.Byte);
                                    Some(ip.to_string())
                                } else {
                                    None
                                };
                                if let Some(ip) = ip_str {
                                    let list = map.entry(ip).or_default();
                                    if !list.contains(&name) {
                                        list.push(name.clone());
                                    }
                                }
                            }
                            ua = (*ua).Next;
                        }
                    }
                    cur = adapter.Next;
                }
            }
            return (true, map);
        } else if rc == ERROR_BUFFER_OVERFLOW || rc == ERROR_INSUFFICIENT_BUFFER {
            buf.resize((buf_len as usize).div_ceil(8), 0);
        } else {
            return (false, map);
        }
    }
    (false, map)
}

fn tcp_state_name(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN-SENT",
        4 => "SYN-RECV",
        5 => "ESTAB",
        6 => "FIN-WAIT-1",
        7 => "FIN-WAIT-2",
        8 => "CLOSE-WAIT",
        9 => "CLOSING",
        10 => "LAST-ACK",
        11 => "TIME-WAIT",
        12 => "DELETE-TCB",
        _ => "UNKNOWN",
    }
}

fn resolve_pid_name(pid: u32, cache: &mut BTreeMap<u32, String>) -> String {
    if pid == 0 {
        return "System Idle".to_string();
    }
    if pid == 4 {
        return "System".to_string();
    }
    if let Some(cached) = cache.get(&pid) {
        return cached.clone();
    }
    let name = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            "desconocido".to_string()
        } else {
            let mut buf = [0u16; 512];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok != 0 && size > 0 {
                let full = String::from_utf16_lossy(&buf[..size as usize]);
                full.rsplit(['\\', '/'])
                    .next()
                    .unwrap_or("desconocido")
                    .to_string()
            } else {
                "desconocido".to_string()
            }
        }
    };
    cache.insert(pid, name.clone());
    name
}

fn query_windows_sockets(
    ip_to_ifaces: &BTreeMap<String, Vec<String>>,
) -> (ProcessQueryStatus, Vec<ProcessNetInfo>) {
    let mut list = Vec::new();
    let mut pid_cache: BTreeMap<u32, String> = BTreeMap::new();
    let mut any_failed = false;

    // 1. TCP IPv4
    match fetch_tcp_table(AF_INET as u32) {
        Ok(Some(buf)) => unsafe {
            let tbl = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
            let rows_ptr = tbl.table.as_ptr();
            for i in 0..(tbl.dwNumEntries as usize) {
                let r: &MIB_TCPROW_OWNER_PID = &*rows_ptr.add(i);
                let l_ip = Ipv4Addr::from(u32::from_be(r.dwLocalAddr));
                let l_port = u16::from_be(r.dwLocalPort as u16);
                let r_ip = Ipv4Addr::from(u32::from_be(r.dwRemoteAddr));
                let r_port = u16::from_be(r.dwRemotePort as u16);
                let local = format!("{}:{}", l_ip, l_port);
                let peer = format!("{}:{}", r_ip, r_port);
                let ifaces = resolve_local_ifaces(&local, ip_to_ifaces);
                if is_loopback_socket(&local, &ifaces) {
                    continue;
                }
                let comm = resolve_pid_name(r.dwOwningPid, &mut pid_cache);
                list.push(ProcessNetInfo {
                    proto: "tcp".to_string(),
                    pid: Some(r.dwOwningPid),
                    comm,
                    local,
                    peer,
                    state: tcp_state_name(r.dwState).to_string(),
                    ifaces,
                    queue_bytes: 0,
                });
            }
        },
        Ok(None) => {}
        Err(_) => any_failed = true,
    }

    // 2. TCP IPv6
    match fetch_tcp_table(AF_INET6 as u32) {
        Ok(Some(buf)) => unsafe {
            let tbl = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
            let rows_ptr = tbl.table.as_ptr();
            for i in 0..(tbl.dwNumEntries as usize) {
                let r: &MIB_TCP6ROW_OWNER_PID = &*rows_ptr.add(i);
                let l_ip = Ipv6Addr::from(r.ucLocalAddr);
                let l_port = u16::from_be(r.dwLocalPort as u16);
                let r_ip = Ipv6Addr::from(r.ucRemoteAddr);
                let r_port = u16::from_be(r.dwRemotePort as u16);
                let local = format!("[{}]:{}", l_ip, l_port);
                let peer = format!("[{}]:{}", r_ip, r_port);
                let ifaces = resolve_local_ifaces(&local, ip_to_ifaces);
                if is_loopback_socket(&local, &ifaces) {
                    continue;
                }
                let comm = resolve_pid_name(r.dwOwningPid, &mut pid_cache);
                list.push(ProcessNetInfo {
                    proto: "tcp6".to_string(),
                    pid: Some(r.dwOwningPid),
                    comm,
                    local,
                    peer,
                    state: tcp_state_name(r.dwState).to_string(),
                    ifaces,
                    queue_bytes: 0,
                });
            }
        },
        Ok(None) => {}
        Err(_) => any_failed = true,
    }

    // 3. UDP IPv4
    match fetch_udp_table(AF_INET as u32) {
        Ok(Some(buf)) => unsafe {
            let tbl = &*(buf.as_ptr() as *const MIB_UDPTABLE_OWNER_PID);
            let rows_ptr = tbl.table.as_ptr();
            for i in 0..(tbl.dwNumEntries as usize) {
                let r: &MIB_UDPROW_OWNER_PID = &*rows_ptr.add(i);
                let l_ip = Ipv4Addr::from(u32::from_be(r.dwLocalAddr));
                let l_port = u16::from_be(r.dwLocalPort as u16);
                let local = format!("{}:{}", l_ip, l_port);
                let ifaces = resolve_local_ifaces(&local, ip_to_ifaces);
                if is_loopback_socket(&local, &ifaces) {
                    continue;
                }
                let comm = resolve_pid_name(r.dwOwningPid, &mut pid_cache);
                list.push(ProcessNetInfo {
                    proto: "udp".to_string(),
                    pid: Some(r.dwOwningPid),
                    comm,
                    local,
                    peer: "*:*".to_string(),
                    state: "UNCONN".to_string(),
                    ifaces,
                    queue_bytes: 0,
                });
            }
        },
        Ok(None) => {}
        Err(_) => any_failed = true,
    }

    // 4. UDP IPv6
    match fetch_udp_table(AF_INET6 as u32) {
        Ok(Some(buf)) => unsafe {
            let tbl = &*(buf.as_ptr() as *const MIB_UDP6TABLE_OWNER_PID);
            let rows_ptr = tbl.table.as_ptr();
            for i in 0..(tbl.dwNumEntries as usize) {
                let r: &MIB_UDP6ROW_OWNER_PID = &*rows_ptr.add(i);
                let l_ip = Ipv6Addr::from(r.ucLocalAddr);
                let l_port = u16::from_be(r.dwLocalPort as u16);
                let local = format!("[{}]:{}", l_ip, l_port);
                let ifaces = resolve_local_ifaces(&local, ip_to_ifaces);
                if is_loopback_socket(&local, &ifaces) {
                    continue;
                }
                let comm = resolve_pid_name(r.dwOwningPid, &mut pid_cache);
                list.push(ProcessNetInfo {
                    proto: "udp6".to_string(),
                    pid: Some(r.dwOwningPid),
                    comm,
                    local,
                    peer: "*:*".to_string(),
                    state: "UNCONN".to_string(),
                    ifaces,
                    queue_bytes: 0,
                });
            }
        },
        Ok(None) => {}
        Err(_) => any_failed = true,
    }

    finalize_windows_socket_query(any_failed, list)
}

fn finalize_windows_socket_query(
    any_failed: bool,
    mut list: Vec<ProcessNetInfo>,
) -> (ProcessQueryStatus, Vec<ProcessNetInfo>) {
    if any_failed {
        return (ProcessQueryStatus::SsFailed, Vec::new());
    }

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

fn fetch_tcp_table(family: u32) -> Result<Option<Vec<u64>>, u32> {
    let mut size = 0u32;
    let rc0 = unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            family,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if rc0 != ERROR_SUCCESS && rc0 != ERROR_INSUFFICIENT_BUFFER {
        return Err(rc0);
    }
    if size == 0 {
        return Ok(None);
    }
    let mut buf = vec![0u64; (size as usize + 1024).div_ceil(8)];
    for _ in 0..4 {
        let mut cur_size = (buf.len() * 8) as u32;
        let rc = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr() as *mut _,
                &mut cur_size,
                0,
                family,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if rc == ERROR_SUCCESS {
            return Ok(Some(buf));
        } else if rc == ERROR_INSUFFICIENT_BUFFER {
            let needed = (cur_size as usize).max(buf.len() * 8) + 1024;
            buf.resize(needed.div_ceil(8), 0);
        } else {
            return Err(rc);
        }
    }
    Err(ERROR_INSUFFICIENT_BUFFER)
}

fn fetch_udp_table(family: u32) -> Result<Option<Vec<u64>>, u32> {
    let mut size = 0u32;
    let rc0 = unsafe {
        GetExtendedUdpTable(
            ptr::null_mut(),
            &mut size,
            0,
            family,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if rc0 != ERROR_SUCCESS && rc0 != ERROR_INSUFFICIENT_BUFFER {
        return Err(rc0);
    }
    if size == 0 {
        return Ok(None);
    }
    let mut buf = vec![0u64; (size as usize + 1024).div_ceil(8)];
    for _ in 0..4 {
        let mut cur_size = (buf.len() * 8) as u32;
        let rc = unsafe {
            GetExtendedUdpTable(
                buf.as_mut_ptr() as *mut _,
                &mut cur_size,
                0,
                family,
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if rc == ERROR_SUCCESS {
            return Ok(Some(buf));
        } else if rc == ERROR_INSUFFICIENT_BUFFER {
            let needed = (cur_size as usize).max(buf.len() * 8) + 1024;
            buf.resize(needed.div_ceil(8), 0);
        } else {
            return Err(rc);
        }
    }
    Err(ERROR_INSUFFICIENT_BUFFER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_windows_helpers_and_wifi_disconnect_propagation() {
        let g = GUID {
            data1: 0x0102_0304,
            data2: 0x0506,
            data3: 0x0708,
            data4: [1, 2, 3, 4, 5, 6, 7, 8],
        };
        let gb = guid_to_bytes(g);
        assert_eq!(&gb[0..4], &0x0102_0304u32.to_le_bytes());
        assert_eq!(&gb[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);

        let wide: Vec<u16> = "  Wi-Fi \0ignored".encode_utf16().collect();
        assert_eq!(utf16_z_to_string(&wide), "Wi-Fi");
        assert!(is_ignored_windows_adapter("Loopback Pseudo-Interface", ""));
        assert!(is_ignored_windows_adapter(
            "Ethernet",
            "Microsoft Kernel Debug Network Adapter"
        ));
        assert!(!is_ignored_windows_adapter("Wi-Fi", "Intel Wi-Fi 6 AX201"));
        assert_eq!(tcp_state_name(5), "ESTAB");
        assert_eq!(tcp_state_name(2), "LISTEN");

        // Verificar propagación histórica de WLAN a túnel y limpieza al desconectarse
        let mut col = NetworkCollector::new();
        col.interfaces.clear();
        col.iface_guids.clear();
        let t1 = BootInstant::now();
        let mut wifi = InterfaceData::new("Wi-Fi".to_string(), 0, 0, 0, 0);
        wifi.is_up = true;
        wifi.is_wifi = true;
        wifi.duplex = DuplexMode::HalfDuplexWifi;
        wifi.speed_known = false;
        wifi.last_sample_valid = true;
        wifi.history.push_back(TrafficSample {
            rx_bps: 100_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::OwnOrPhysical,
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        col.interfaces.insert("Wi-Fi".to_string(), wifi);
        col.iface_guids.insert("Wi-Fi".to_string(), gb);

        let mut tun = InterfaceData::new("Tailscale".to_string(), 0, 0, 0, 0);
        tun.is_up = true;
        tun.duplex = DuplexMode::Virtual;
        tun.has_own_speed = false;
        tun.inherited_duplex = Some(DuplexMode::HalfDuplexWifi);
        tun.inherited_speed_source = Some("Wi-Fi".to_string());
        tun.last_sample_valid = true;
        tun.history.push_back(TrafficSample {
            rx_bps: 220_000_000.0,
            tx_bps: 0.0,
            negotiated_bps: 100_000_000.0,
            speed_known: false,
            uses_wifi_rules: true,
            uses_shared_medium: true,
            speed_origin: SampleSpeedOrigin::PendingInherited(Some("Wi-Fi".to_string())),
            dt_secs: 1.0,
            timestamp: Some(t1),
        });
        col.interfaces.insert("Tailscale".to_string(), tun);

        let mut by_guid = BTreeMap::new();
        by_guid.insert(
            gb,
            WinWifiInfo {
                ssid: "Casa5G".to_string(),
                signal_dbm: Some(-55),
                tx_phy_mbps: 300.0,
                rx_phy_mbps: 260.0,
                connected: true,
            },
        );
        let mut epochs_ok = BTreeMap::new();
        epochs_ok.insert("Wi-Fi".to_string(), (0, 0));
        col.apply_wifi_results(WifiProbeResult {
            requested_at: t1,
            epochs: epochs_ok.clone(),
            by_guid,
        });
        let tun_after = col.interfaces.get("Tailscale").unwrap();
        assert_eq!(
            tun_after.history.back().unwrap().negotiated_bps,
            300_000_000.0
        );
        assert!(tun_after.history.back().unwrap().speed_known);
        assert!(tun_after.is_saturated);

        // Desconexión o fallo de WlanQueryInterface limpia SSID, señal y speed_known
        let t2 = t1 + std::time::Duration::from_secs(1);
        col.apply_wifi_results(WifiProbeResult {
            requested_at: t2,
            epochs: epochs_ok.clone(),
            by_guid: BTreeMap::new(),
        });
        let wifi_after = col.interfaces.get("Wi-Fi").unwrap();
        assert!(!wifi_after.speed_known);
        assert!(wifi_after.ssid.is_empty());
        assert_eq!(wifi_after.signal_dbm, None);
        assert_eq!(wifi_after.tx_phy_mbps, 0.0);

        // B16: si la interfaz ya está desconectada (!is_up), una respuesta WLAN tardía
        // no debe restaurar SSID/PHY en el estado vigente, aunque sí corrija su muestra histórica.
        let t3 = t2 + std::time::Duration::from_secs(1);
        {
            let w = col.interfaces.get_mut("Wi-Fi").unwrap();
            w.is_up = false;
            w.history.push_back(TrafficSample {
                rx_bps: 80_000_000.0,
                tx_bps: 0.0,
                negotiated_bps: 100_000_000.0,
                speed_known: false,
                uses_wifi_rules: true,
                uses_shared_medium: true,
                speed_origin: SampleSpeedOrigin::OwnOrPhysical,
                dt_secs: 1.0,
                timestamp: Some(t3),
            });
        }
        let mut late_map = BTreeMap::new();
        late_map.insert(
            gb,
            WinWifiInfo {
                ssid: "Casa5G".to_string(),
                signal_dbm: Some(-52),
                tx_phy_mbps: 400.0,
                rx_phy_mbps: 400.0,
                connected: true,
            },
        );
        col.apply_wifi_results(WifiProbeResult {
            requested_at: t3,
            epochs: epochs_ok,
            by_guid: late_map,
        });
        let wifi_late = col.interfaces.get("Wi-Fi").unwrap();
        assert!(!wifi_late.speed_known);
        assert!(wifi_late.ssid.is_empty());
        assert_eq!(wifi_late.signal_dbm, None);
        assert_eq!(
            wifi_late.history.back().unwrap().negotiated_bps,
            400_000_000.0
        );
        assert!(wifi_late.history.back().unwrap().speed_known);

        // 1) Recreación con el mismo nombre (nuevo instance_id=42, época reiniciada a 0):
        // una respuesta vieja con (instance_id=0, epoch=0) no debe restaurar SSID/PHY.
        let t4 = t3 + std::time::Duration::from_secs(1);
        {
            let w = col.interfaces.get_mut("Wi-Fi").unwrap();
            w.is_up = true;
            w.instance_id = 42;
        }
        col.wifi_link_epochs.insert("Wi-Fi".to_string(), 0);
        let mut stale_recreate_map = BTreeMap::new();
        stale_recreate_map.insert(
            gb,
            WinWifiInfo {
                ssid: "RedVieja".to_string(),
                signal_dbm: Some(-60),
                tx_phy_mbps: 200.0,
                rx_phy_mbps: 200.0,
                connected: true,
            },
        );
        let mut old_instance_epochs = BTreeMap::new();
        old_instance_epochs.insert("Wi-Fi".to_string(), (0, 0));
        col.apply_wifi_results(WifiProbeResult {
            requested_at: t4,
            epochs: old_instance_epochs,
            by_guid: stale_recreate_map,
        });
        let wifi_recreated = col.interfaces.get("Wi-Fi").unwrap();
        assert!(!wifi_recreated.speed_known);
        assert!(wifi_recreated.ssid.is_empty());

        // 2) Reconexión rápida sobre la misma instancia (mismo instance_id=42, cambia solo link_epoch 0 -> 2):
        // una respuesta vieja con (42, 0) no debe restaurar SSID/PHY.
        let t5 = t4 + std::time::Duration::from_secs(1);
        col.wifi_link_epochs.insert("Wi-Fi".to_string(), 2);
        let mut stale_epoch_map = BTreeMap::new();
        stale_epoch_map.insert(
            gb,
            WinWifiInfo {
                ssid: "RedAnterior".to_string(),
                signal_dbm: Some(-58),
                tx_phy_mbps: 250.0,
                rx_phy_mbps: 250.0,
                connected: true,
            },
        );
        let mut old_link_epochs = BTreeMap::new();
        old_link_epochs.insert("Wi-Fi".to_string(), (42, 0));
        col.apply_wifi_results(WifiProbeResult {
            requested_at: t5,
            epochs: old_link_epochs,
            by_guid: stale_epoch_map,
        });
        let wifi_reconn = col.interfaces.get("Wi-Fi").unwrap();
        assert!(!wifi_reconn.speed_known);
        assert!(wifi_reconn.ssid.is_empty());

        // B15: fallo parcial en consultas de sockets devuelve SsFailed en vez de Ready parcial
        let sample_proc = ProcessNetInfo {
            proto: "udp6".to_string(),
            pid: Some(42),
            comm: "app.exe".to_string(),
            local: "[::]:5353".to_string(),
            peer: "*:*".to_string(),
            state: "UNCONN".to_string(),
            ifaces: vec!["Wi-Fi".to_string()],
            queue_bytes: 0,
        };
        let (st_fail, list_fail) = finalize_windows_socket_query(true, vec![sample_proc.clone()]);
        assert_eq!(st_fail, ProcessQueryStatus::SsFailed);
        assert!(list_fail.is_empty());
        let (st_ok, list_ok) = finalize_windows_socket_query(false, vec![sample_proc]);
        assert_eq!(st_ok, ProcessQueryStatus::Ready);
        assert_eq!(list_ok.len(), 1);
    }
}
