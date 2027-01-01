# 📡 Network Manager & Diagnostics

![Network Diagnostics](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/network-diagnostics.png)

Button location: Top Navigation Bar → **`📡 Network`**.

---

## Sub-Views & Tools

### 1. Network Adapters & IPv4/DNS Configuration

![Network Adapters & IPv4/DNS](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/network-adapters.png)

- Displays every physical, Wi-Fi, VPN, and virtual adapter with **Interface Status**, **MAC Address**, **Driver Name/Version**, **Link Speed**, **IPv4/IPv6 Addresses**, **Default Gateway**, **DNS Servers**, and **ARP Neighbor Table**.
- **Admin Controls**: Switch between **DHCP** and **Static IPv4 / Custom DNS**, run **Release / Renew IP**, or **Flush Windows DNS Resolver Cache**.

### 2. Ordered 4-Stage Connection Check & Dropout Recorder
Inside the **`Diagnostics`** sub-tab:
- **Ordered 4-Stage Pipeline** (*stops pinpoint exact failure layer*):
  1. **Adapter**: Verifies physical/virtual NIC link-up and valid non-APIPA IPv4.
  2. **Gateway**: Measures ICMP round-trip latency, jitter, and packet loss to your default gateway.
  3. **DNS**: Benchmarks DNS resolution against target hosts and reports failure/slowness ratios.
  4. **Internet**: Checks external connectivity, HTTP/ICMP latency, and packet loss.
- **Intermittent Dropout Recorder** *(Opt-In)*:
  - Arm for a chosen short window (`5–30 minutes`) to monitor unstable connections with configurable target & interval.
  - Zero background traffic when disarmed. Captures outage timestamps, duration, loss %, and jitter bursts.
  - **1-Click Redacted Export**: Exports a clean diagnostic report safe to send to your ISP without leaking local private details.

### 3. Ping, Traceroute, Port Tester, Wi-Fi & Routing

![Wi-Fi Analyzer (Native Win32 WLAN)](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/wifi-analyzer.png)

- **Ping & Traceroute**: Multi-hop native ICMP traceroute and continuous ping latency charting.
- **TCP Port Tester**: Probes single or multiple ports (`22`, `80`, `443`, `3389`, etc.) with millisecond connect timings.
- **Wi-Fi Inspector**: SSID/BSSID, RSSI signal %, channel, band, and Wi-Fi standard (`Wi-Fi 5 / 6 / 6E / 7`).
- **Routing Table**: Full native IPv4/IPv6 Windows route metrics (`GetIpForwardTable2`).

### 4. App Traffic & Connections

![Network Traffic & Firewall](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/network-traffic-firewall.png)

Inside the **`App Traffic`** sub-tab:
- **Live Per-App Rx / Tx Throughput**: Tracks real-time download/upload `Mbps`, active remote IP/port endpoints, and protocol per process.
- **Per-Process Watch Stream**: Arm **Watch** on any executable to log new outbound/inbound connection bursts.
- **1-Click Windows Firewall Block / Unblock** *(Admin)*: Instantly block or restore outbound network access for any listed application directly through Windows Firewall.
