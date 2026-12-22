use crate::dashboard_actions;
use serde::Serialize;
use std::{collections::HashMap, mem, ptr, thread, time::Duration};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE},
    NetworkManagement::WiFi::*,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiActiveConnection {
    pub interface_name: String,
    pub ssid: String,
    pub bssid: String,
    pub vendor: String,
    pub band: String,
    pub channel: u32,
    pub width_mhz: u32,
    pub rssi_dbm: i32,
    pub signal_pct: u32,
    pub rx_mbps: u32,
    pub tx_mbps: u32,
    pub phy: String,
    pub security: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiBssEntry {
    pub ssid: String,
    pub bssid: String,
    pub vendor: String,
    pub band: String,
    pub channel: u32,
    pub freq_mhz: u32,
    pub width_mhz: u32,
    pub rssi_dbm: i32,
    pub signal_pct: u32,
    pub phy: String,
    pub security: String,
    pub security_risk: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRecommendation {
    pub band: String,
    pub channel: u32,
    pub ap_count: usize,
    pub score: u32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiAnalyzerReport {
    pub available: bool,
    pub location_restricted: bool,
    pub interface_name: String,
    pub active: Option<WifiActiveConnection>,
    pub networks: Vec<WifiBssEntry>,
    pub recommendations: Vec<ChannelRecommendation>,
    pub message: String,
}

struct WlanHandle(HANDLE);
impl Drop for WlanHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanCloseHandle(self.0, ptr::null());
            }
        }
    }
}

pub fn open_location_settings() -> Result<(), String> {
    dashboard_actions::shell_open("ms-settings:privacy-location", None, false)
}

pub fn scan(trigger_active_scan: bool) -> WifiAnalyzerReport {
    let mut negotiated = 0u32;
    let mut raw_handle: HANDLE = ptr::null_mut();
    let status = unsafe { WlanOpenHandle(2, ptr::null(), &mut negotiated, &mut raw_handle) };
    if status != ERROR_SUCCESS || raw_handle.is_null() {
        return WifiAnalyzerReport {
            available: false,
            location_restricted: false,
            interface_name: String::new(),
            active: None,
            networks: Vec::new(),
            recommendations: Vec::new(),
            message:
                "Windows WLAN AutoConfig (WlanSvc) is unavailable or no Wi-Fi adapter is installed."
                    .into(),
        };
    }
    let handle = WlanHandle(raw_handle);

    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
    let enum_rc = unsafe { WlanEnumInterfaces(handle.0, ptr::null(), &mut list_ptr) };
    if enum_rc != ERROR_SUCCESS || list_ptr.is_null() {
        return WifiAnalyzerReport {
            available: false,
            location_restricted: false,
            interface_name: String::new(),
            active: None,
            networks: Vec::new(),
            recommendations: Vec::new(),
            message: "No active Wi-Fi interfaces found.".into(),
        };
    }

    let iface = unsafe {
        let count = (*list_ptr).dwNumberOfItems as usize;
        if count == 0 {
            WlanFreeMemory(list_ptr.cast());
            return WifiAnalyzerReport {
                available: false,
                location_restricted: false,
                interface_name: String::new(),
                active: None,
                networks: Vec::new(),
                recommendations: Vec::new(),
                message: "No Wi-Fi adapter detected on this PC.".into(),
            };
        }
        let items = std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count);
        let chosen = items
            .iter()
            .find(|i| i.isState == wlan_interface_state_connected)
            .unwrap_or(&items[0]);
        let name = utf16_slice_to_string(&chosen.strInterfaceDescription);
        let guid = chosen.InterfaceGuid;
        WlanFreeMemory(list_ptr.cast());
        (guid, name)
    };

    if trigger_active_scan {
        unsafe {
            let _ = WlanScan(handle.0, &iface.0, ptr::null(), ptr::null(), ptr::null());
        }
        thread::sleep(Duration::from_millis(650));
    }

    // 1. Query current connection attributes
    let mut active_conn = query_active_connection(handle.0, &iface.0, &iface.1);
    let connected_bssid = active_conn
        .as_ref()
        .map(|a| a.bssid.clone())
        .unwrap_or_default();

    // 2. Query available networks for security metadata (SSID -> security label)
    let mut security_by_ssid: HashMap<String, (String, bool)> = HashMap::new();
    let mut avail_ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
    let avail_rc = unsafe {
        WlanGetAvailableNetworkList(
            handle.0,
            &iface.0,
            WLAN_AVAILABLE_NETWORK_INCLUDE_ALL_ADHOC_PROFILES
                | WLAN_AVAILABLE_NETWORK_INCLUDE_ALL_MANUAL_HIDDEN_PROFILES,
            ptr::null(),
            &mut avail_ptr,
        )
    };
    let mut location_restricted = avail_rc == ERROR_ACCESS_DENIED;
    if avail_rc == ERROR_SUCCESS && !avail_ptr.is_null() {
        unsafe {
            let count = (*avail_ptr).dwNumberOfItems as usize;
            let items = std::slice::from_raw_parts((*avail_ptr).Network.as_ptr(), count);
            for n in items {
                let ssid = dot11_ssid_to_string(&n.dot11Ssid);
                let (sec, risk) =
                    format_security(n.dot11DefaultAuthAlgorithm, n.dot11DefaultCipherAlgorithm);
                if !ssid.is_empty() {
                    security_by_ssid.entry(ssid).or_insert((sec, risk));
                }
            }
            WlanFreeMemory(avail_ptr.cast());
        }
    }

    // 3. Query raw BSS list (per-BSSID RSSI, center frequency, and 802.11 Information Elements)
    let mut networks = Vec::new();
    let mut bss_ptr: *mut WLAN_BSS_LIST = ptr::null_mut();
    let bss_rc = unsafe {
        WlanGetNetworkBssList(
            handle.0,
            &iface.0,
            ptr::null(),
            dot11_BSS_type_any,
            0,
            ptr::null(),
            &mut bss_ptr,
        )
    };
    if bss_rc == ERROR_ACCESS_DENIED {
        location_restricted = true;
    } else if bss_rc == ERROR_SUCCESS && !bss_ptr.is_null() {
        unsafe {
            let count = (*bss_ptr).dwNumberOfItems as usize;
            let base_ptr = (*bss_ptr).wlanBssEntries.as_ptr();
            let entries = std::slice::from_raw_parts(base_ptr, count);
            for e in entries {
                let ssid_raw = dot11_ssid_to_string(&e.dot11Ssid);
                let ssid = if ssid_raw.is_empty() {
                    "(Hidden Network)".to_owned()
                } else {
                    ssid_raw.clone()
                };
                let bssid = format_mac(&e.dot11Bssid);
                let vendor = oui_vendor(&bssid).to_owned();
                let (band, channel) = freq_khz_to_band_channel(e.ulChCenterFrequency);
                let freq_mhz = e.ulChCenterFrequency / 1000;
                let ie_slice = if e.ulIeSize > 0 && e.ulIeOffset > 0 && e.ulIeSize < 65_536 {
                    let entry_bytes = (e as *const WLAN_BSS_ENTRY).cast::<u8>();
                    std::slice::from_raw_parts(
                        entry_bytes.add(e.ulIeOffset as usize),
                        e.ulIeSize as usize,
                    )
                } else {
                    &[]
                };
                let width_mhz = parse_channel_width_mhz(ie_slice);
                let rssi_dbm = e.lRssi;
                let signal_pct = e.uLinkQuality.min(100);
                let phy = format_phy(e.dot11BssPhyType).to_owned();
                let (security, security_risk) =
                    security_by_ssid.get(&ssid_raw).cloned().unwrap_or_else(|| {
                        if (e.usCapabilityInformation & 0x0010) == 0 {
                            ("Open".into(), true)
                        } else {
                            ("WPA2 / WPA3".into(), false)
                        }
                    });
                let connected =
                    !connected_bssid.is_empty() && bssid.eq_ignore_ascii_case(&connected_bssid);
                if connected && let Some(ref mut act) = active_conn {
                    act.band = band.to_owned();
                    act.channel = channel;
                    act.width_mhz = width_mhz;
                    act.rssi_dbm = rssi_dbm;
                }
                networks.push(WifiBssEntry {
                    ssid,
                    bssid,
                    vendor,
                    band: band.to_owned(),
                    channel,
                    freq_mhz,
                    width_mhz,
                    rssi_dbm,
                    signal_pct,
                    phy,
                    security,
                    security_risk,
                    connected,
                });
            }
            WlanFreeMemory(bss_ptr.cast());
        }
    }

    networks.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.rssi_dbm.cmp(&a.rssi_dbm))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });

    let recommendations = recommend_channels(&networks);
    let message = if location_restricted && networks.is_empty() {
        "Windows Location Services is blocking nearby Wi-Fi BSSID scanning. Enable Location for desktop apps to see nearby access points.".into()
    } else {
        format!(
            "Detected {} nearby BSSID(s) on {}.",
            networks.len(),
            iface.1
        )
    };

    WifiAnalyzerReport {
        available: true,
        location_restricted,
        interface_name: iface.1,
        active: active_conn,
        networks,
        recommendations,
        message,
    }
}

fn query_active_connection(
    handle: HANDLE,
    guid: &windows_sys::core::GUID,
    iface_name: &str,
) -> Option<WifiActiveConnection> {
    let mut data_size = 0u32;
    let mut data_ptr: *mut std::ffi::c_void = ptr::null_mut();
    let mut opcode_type = 0i32;
    let rc = unsafe {
        WlanQueryInterface(
            handle,
            guid,
            wlan_intf_opcode_current_connection,
            ptr::null(),
            &mut data_size,
            &mut data_ptr,
            &mut opcode_type,
        )
    };
    if rc != ERROR_SUCCESS
        || data_ptr.is_null()
        || (data_size as usize) < mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
    {
        if !data_ptr.is_null() {
            unsafe {
                WlanFreeMemory(data_ptr);
            }
        }
        return None;
    }

    let conn = unsafe {
        let attr = &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES);
        if attr.isState != wlan_interface_state_connected {
            WlanFreeMemory(data_ptr);
            return None;
        }
        let a = &attr.wlanAssociationAttributes;
        let s = &attr.wlanSecurityAttributes;
        let ssid = dot11_ssid_to_string(&a.dot11Ssid);
        let bssid = format_mac(&a.dot11Bssid);
        let vendor = oui_vendor(&bssid).to_owned();
        let signal_pct = a.wlanSignalQuality.min(100);
        let rssi_dbm = (signal_pct as i32) / 2 - 100;
        let (security, _) = format_security(s.dot11AuthAlgorithm, s.dot11CipherAlgorithm);
        let out = WifiActiveConnection {
            interface_name: iface_name.to_owned(),
            ssid,
            bssid,
            vendor,
            band: "—".into(),
            channel: 0,
            width_mhz: 20,
            rssi_dbm,
            signal_pct,
            rx_mbps: a.ulRxRate / 1000,
            tx_mbps: a.ulTxRate / 1000,
            phy: format_phy(a.dot11PhyType).to_owned(),
            security,
        };
        WlanFreeMemory(data_ptr);
        out
    };
    Some(conn)
}

fn utf16_slice_to_string(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len]).trim().to_owned()
}

fn dot11_ssid_to_string(ssid: &DOT11_SSID) -> String {
    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    String::from_utf8_lossy(&ssid.ucSSID[..len])
        .trim()
        .to_owned()
}

fn format_mac(mac: &[u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

pub fn freq_khz_to_band_channel(freq_khz: u32) -> (&'static str, u32) {
    let mhz = freq_khz / 1000;
    if (2412..=2472).contains(&mhz) {
        ("2.4", (mhz - 2407) / 5)
    } else if mhz == 2484 {
        ("2.4", 14)
    } else if (5180..=5885).contains(&mhz) {
        ("5", (mhz - 5000) / 5)
    } else if (5955..=7115).contains(&mhz) {
        ("6", (mhz - 5950) / 5)
    } else {
        ("—", 0)
    }
}

pub fn parse_channel_width_mhz(ie_bytes: &[u8]) -> u32 {
    let mut width = 20u32;
    let mut i = 0usize;
    while i + 2 <= ie_bytes.len() {
        let id = ie_bytes[i];
        let len = ie_bytes[i + 1] as usize;
        let start = i + 2;
        let end = start + len;
        if end > ie_bytes.len() {
            break;
        }
        let payload = &ie_bytes[start..end];
        // IE 61: HT Operation (secondary channel offset in byte 1 bits 0..1)
        if id == 61 && payload.len() >= 2 && (payload[1] & 0x03) != 0 {
            width = width.max(40);
        }
        // IE 192: VHT Operation (channel width in byte 0: 1=80MHz, 2=160MHz, 3=80+80MHz)
        if id == 192 && !payload.is_empty() {
            match payload[0] {
                1 => width = width.max(80),
                2 | 3 => width = width.max(160),
                _ => {}
            }
        }
        // IE 255: Extension Element (Ext 36 = HE Operation / 6GHz Info, Ext 106 = EHT Operation)
        if id == 255 && payload.len() >= 2 {
            let ext_id = payload[0];
            if ext_id == 106 && payload.len() >= 7 {
                // EHT Operation Information Control bits 0..2: 0=20, 1=40, 2=80, 3=160, 4=320
                match payload[5] & 0x07 {
                    1 => width = width.max(40),
                    2 => width = width.max(80),
                    3 => width = width.max(160),
                    4 => width = width.max(320),
                    _ => {}
                }
            }
        }
        i = end;
    }
    width
}

fn format_phy(phy: DOT11_PHY_TYPE) -> &'static str {
    match phy {
        10 => "Wi-Fi 7 (802.11be)",
        9 => "Wi-Fi 6 (802.11ax)",
        8 => "Wi-Fi 5 (802.11ac)",
        7 => "Wi-Fi 4 (802.11n)",
        6 => "802.11g",
        5 => "802.11b",
        4 => "802.11a",
        _ => "802.11",
    }
}

fn format_security(auth: DOT11_AUTH_ALGORITHM, cipher: DOT11_CIPHER_ALGORITHM) -> (String, bool) {
    let auth_str = match auth {
        1 => "Open",
        2 => "WEP Shared",
        3 => "WPA-Enterprise",
        4 => "WPA-Personal",
        6 => "WPA2-Enterprise",
        7 => "WPA2-Personal",
        8 => "WPA3-Enterprise",
        9 => "WPA3-SAE",
        10 => "OWE",
        11 => "WPA3-Enterprise 192",
        _ => "Secured",
    };
    let cipher_str = match cipher {
        0 => "",
        1 | 5 => "WEP",
        2 => "TKIP",
        4 => "AES",
        8 | 9 => "GCMP",
        _ => "",
    };
    let risk = matches!(auth, 1 | 2) || matches!(cipher, 1 | 2 | 5);
    let label = if cipher_str.is_empty() || auth == 1 {
        auth_str.to_owned()
    } else {
        format!("{auth_str} ({cipher_str})")
    };
    (label, risk)
}

pub fn oui_vendor(mac: &str) -> &'static str {
    let prefix = mac.get(..8).unwrap_or("");
    match prefix {
        "00:15:6D" | "04:18:D6" | "18:E8:29" | "24:5A:4C" | "44:D9:E7" | "68:D7:9A"
        | "74:83:C2" | "78:8A:20" | "80:2A:A8" | "B4:FB:E4" | "DC:9F:DB" | "E0:63:DA"
        | "F0:9F:C2" | "FC:EC:DA" => "Ubiquiti",
        "04:92:26" | "08:60:6E" | "10:7B:44" | "1C:87:2C" | "2C:FD:A1" | "38:D5:47"
        | "40:B0:76" | "50:46:5D" | "60:45:CB" | "70:8B:CD" | "9C:5C:8E" | "AC:9E:17"
        | "B0:6E:BF" | "D4:5D:64" | "F0:2F:74" => "ASUS",
        "00:23:CD" | "14:CC:20" | "1C:3B:F3" | "30:B5:C2" | "50:C7:BF" | "60:E3:27"
        | "74:DA:88" | "98:DA:C4" | "AC:84:C6" | "B0:BE:76" | "C0:25:E9" | "D8:07:B6"
        | "E8:DE:27" | "F4:F2:6D" => "TP-Link",
        "00:1F:33" | "10:0C:6B" | "20:E5:2A" | "28:C6:8E" | "44:94:FC" | "6C:B0:CE"
        | "84:1B:5E" | "9C:3D:CF" | "A0:40:A0" | "B0:39:56" | "C0:3F:0E" | "E0:46:9A" => "Netgear",
        "00:1A:A1" | "00:26:CB" | "34:DB:FD" | "58:AC:78" | "68:CA:E4" | "AC:17:C8"
        | "E0:55:3D" | "F4:CF:E2" => "Cisco / Meraki",
        "00:14:BF" | "14:91:82" | "20:AA:4B" | "58:EF:68" | "98:FC:11" | "C0:56:27" => "Linksys",
        "20:DF:B9" | "48:D6:D5" | "54:60:09" | "70:3A:CB" | "F4:F5:D8" => "Google / Nest",
        "44:65:0D" | "68:37:E9" | "74:C2:46" | "A0:02:DC" | "FC:65:DE" => "Amazon / Eero",
        "00:17:F2" | "28:CF:DA" | "3C:15:C2" | "68:A8:6D" | "A4:5E:60" | "F0:18:98" => "Apple",
        "00:13:E8" | "34:02:86" | "48:51:B7" | "80:86:F2" | "A4:C4:94" | "CC:15:31" => "Intel",
        "00:11:32" | "90:09:D0" => "Synology",
        "00:0C:42" | "4C:5E:0C" | "6C:3B:6B" | "B8:69:F4" | "D4:CA:6D" => "MikroTik",
        "00:1D:D0" | "10:5F:49" | "20:3D:66" | "68:EE:96" | "C4:27:95" => "Arris / CommScope",
        _ => "Unknown",
    }
}

pub fn recommend_channels(networks: &[WifiBssEntry]) -> Vec<ChannelRecommendation> {
    let mut recs = Vec::new();

    // 2.4 GHz non-overlapping channels: 1, 6, 11
    for &ch in &[1u32, 6, 11] {
        let mut load = 0u32;
        let mut ap_count = 0usize;
        for n in networks.iter().filter(|n| n.band == "2.4" && n.channel > 0) {
            let diff = n.channel.abs_diff(ch);
            if diff <= 3 {
                let weight = (n.rssi_dbm + 100).clamp(5, 80) as u32;
                let factor = if diff == 0 { 4 } else { 4 - diff };
                load = load.saturating_add(weight * factor / 2);
                if diff == 0 {
                    ap_count += 1;
                }
            }
        }
        let score = 100u32.saturating_sub(load.min(100));
        recs.push(ChannelRecommendation {
            band: "2.4".into(),
            channel: ch,
            ap_count,
            score,
            label: if score >= 80 {
                "Clean".into()
            } else if score >= 50 {
                "Moderate".into()
            } else {
                "Congested".into()
            },
        });
    }

    // 5 GHz common non-DFS channels
    for &ch in &[36u32, 40, 44, 48, 149, 153, 157, 161, 165] {
        let mut load = 0u32;
        let mut ap_count = 0usize;
        for n in networks.iter().filter(|n| n.band == "5" && n.channel > 0) {
            let span = (n.width_mhz / 20).max(1) * 2;
            let diff = n.channel.abs_diff(ch);
            if diff < span {
                let weight = (n.rssi_dbm + 100).clamp(5, 80) as u32;
                load = load.saturating_add(weight / 2);
                if diff == 0 {
                    ap_count += 1;
                }
            }
        }
        let score = 100u32.saturating_sub(load.min(100));
        recs.push(ChannelRecommendation {
            band: "5".into(),
            channel: ch,
            ap_count,
            score,
            label: if score >= 85 {
                "Clean".into()
            } else if score >= 55 {
                "Moderate".into()
            } else {
                "Congested".into()
            },
        });
    }

    recs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_frequencies_and_channel_widths_and_recommendations() {
        assert_eq!(freq_khz_to_band_channel(2_437_000), ("2.4", 6));
        assert_eq!(freq_khz_to_band_channel(5_180_000), ("5", 36));
        assert_eq!(freq_khz_to_band_channel(5_975_000), ("6", 5));

        // VHT Operation IE (192) with width = 1 (80 MHz)
        let ie_vht80 = [192u8, 5, 1, 42, 0, 0, 0];
        assert_eq!(parse_channel_width_mhz(&ie_vht80), 80);
        // HT Operation IE (61) with secondary channel offset = 1 (40 MHz)
        let ie_ht40 = [61u8, 2, 6, 1];
        assert_eq!(parse_channel_width_mhz(&ie_ht40), 40);

        assert_eq!(oui_vendor("CC:15:31:EA:7F:B3"), "Intel");
        assert_eq!(oui_vendor("74:83:C2:11:22:33"), "Ubiquiti");

        let nets = vec![WifiBssEntry {
            ssid: "BusyNet".into(),
            bssid: "74:83:C2:11:22:33".into(),
            vendor: "Ubiquiti".into(),
            band: "2.4".into(),
            channel: 6,
            freq_mhz: 2437,
            width_mhz: 20,
            rssi_dbm: -45,
            signal_pct: 90,
            phy: "Wi-Fi 6 (802.11ax)".into(),
            security: "WPA3-SAE".into(),
            security_risk: false,
            connected: false,
        }];
        let recs = recommend_channels(&nets);
        let ch1 = recs
            .iter()
            .find(|r| r.band == "2.4" && r.channel == 1)
            .unwrap();
        let ch6 = recs
            .iter()
            .find(|r| r.band == "2.4" && r.channel == 6)
            .unwrap();
        assert!(ch1.score > ch6.score);
    }
}
