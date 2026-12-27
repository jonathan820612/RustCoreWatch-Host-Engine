//! Single Shared Telemetry Producer (`v2.5.0`)
//!
//! Collects fast-loop and detail-loop snapshots once and fans them out to
//! Dashboard, Micro-HUD, Gaming Capture & Compare, Smart Alerts, Thermal Lab,
//! and RGB Thermal Reactive with zero duplicated OS/sensor polls.

use serde::Serialize;
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedTelemetryFrame {
    pub revision: u64,
    pub cpu_pct: Option<f32>,
    pub cpu_mhz: Option<u64>,
    pub cpu_temp_c: Option<f64>,
    pub gpu_temp_c: Option<f64>,
    pub gpu_power_w: Option<f32>,
    pub ram_pct: Option<f64>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub min_drive_free_pct: Option<(String, f64)>,
    pub has_default_route: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryHubStats {
    pub revision: u64,
    pub fast_publishes: u64,
    pub detail_publishes: u64,
}

pub struct TelemetryHub {
    frame: RwLock<SharedTelemetryFrame>,
    revision: AtomicU64,
    fast_publishes: AtomicU64,
    detail_publishes: AtomicU64,
}

impl TelemetryHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            frame: RwLock::new(SharedTelemetryFrame::default()),
            revision: AtomicU64::new(0),
            fast_publishes: AtomicU64::new(0),
            detail_publishes: AtomicU64::new(0),
        })
    }

    pub fn publish_fast(
        &self,
        cpu_pct: Option<f32>,
        cpu_mhz: Option<u64>,
        ram_used_bytes: u64,
        ram_total_bytes: u64,
        rx_bps: f64,
        tx_bps: f64,
    ) -> u64 {
        let rev = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.fast_publishes.fetch_add(1, Ordering::Relaxed);
        let ram_pct = (ram_total_bytes > 0)
            .then_some((ram_used_bytes as f64 / ram_total_bytes as f64) * 100.0);
        if let Ok(mut guard) = self.frame.write() {
            guard.revision = rev;
            guard.cpu_pct = cpu_pct;
            guard.cpu_mhz = cpu_mhz;
            guard.ram_used_bytes = ram_used_bytes;
            guard.ram_total_bytes = ram_total_bytes;
            guard.ram_pct = ram_pct;
            guard.rx_bps = rx_bps;
            guard.tx_bps = tx_bps;
        }
        rev
    }

    pub fn publish_details(
        &self,
        cpu_temp_c: Option<f64>,
        gpu_temp_c: Option<f64>,
        gpu_power_w: Option<f32>,
        min_drive_free_pct: Option<(String, f64)>,
        has_default_route: bool,
    ) -> u64 {
        let rev = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.detail_publishes.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.frame.write() {
            guard.revision = rev;
            guard.cpu_temp_c = cpu_temp_c;
            guard.gpu_temp_c = gpu_temp_c;
            guard.gpu_power_w = gpu_power_w;
            guard.min_drive_free_pct = min_drive_free_pct;
            guard.has_default_route = has_default_route;
        }
        rev
    }

    pub fn latest(&self) -> SharedTelemetryFrame {
        self.frame.read().map(|g| g.clone()).unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn stats(&self) -> TelemetryHubStats {
        TelemetryHubStats {
            revision: self.revision.load(Ordering::Acquire),
            fast_publishes: self.fast_publishes.load(Ordering::Relaxed),
            detail_publishes: self.detail_publishes.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_fast_and_detail_updates_monotonically() {
        let hub = TelemetryHub::new();
        let r1 = hub.publish_fast(Some(24.5), Some(4200), 8_000, 16_000, 1024.0, 512.0);
        let r2 = hub.publish_details(
            Some(61.0),
            Some(54.0),
            Some(120.5),
            Some(("C:".into(), 42.0)),
            true,
        );
        assert_eq!(r1, 1);
        assert_eq!(r2, 2);
        let snap = hub.latest();
        assert_eq!(snap.cpu_pct, Some(24.5));
        assert_eq!(snap.ram_pct, Some(50.0));
        assert_eq!(snap.cpu_temp_c, Some(61.0));
        assert_eq!(snap.gpu_temp_c, Some(54.0));
        assert!(snap.has_default_route);
        let st = hub.stats();
        assert_eq!(st.fast_publishes, 1);
        assert_eq!(st.detail_publishes, 1);
    }
}
