//! Zero-.NET Pure-Rust Hardware Sensor & SuperIO Engine (RustCoreWatch v2.0)
//!
//! Directly reads:
//! - AMD Ryzen 1000–9000 (Family 17h/19h/1Ah) CPU Tctl/Tdie, CCD temps & RAPL Package Power via PawnIO `AMDFamily17.bin`
//! - Intel Core 2nd–15th Gen CPU Package Temp & RAPL Package Power via PawnIO `IntelMSR.bin`
//! - Motherboard SuperIO chips (ITE IT86xx/IT87xx & Nuvoton NCT677x/NCT679x) temps, fan RPMs, PWM %
//!   **and full software PWM fan control + BIOS Auto restore** via PawnIO `LpcIO.bin`
//! - Native Win32 NVMe & SATA drive temperatures + real firmware Warning/Critical thresholds via
//!   `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceTemperatureProperty`) — zero WMI, zero .NET!

use crate::thermal_providers::{ProviderFrame, ProviderPower, ProviderTemp};
use std::{
    collections::HashMap,
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::{Mutex, OnceLock},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::LibraryLoader::{GetProcAddress, LoadLibraryW},
};

/// Loads a signed LGPL-2.1 PawnIO kernel module from disk (`pawnio/<name>` beside the executable
/// or `assets/pawnio/<name>` in development) instead of embedding binary ELF blobs inside the `.exe`.
pub fn load_pawnio_blob(filename: &str) -> Result<Vec<u8>, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("pawnio").join(filename));
        candidates.push(dir.join("assets").join("pawnio").join(filename));
        if let Some(parent2) = dir.parent().and_then(|p| p.parent()) {
            candidates.push(parent2.join("assets").join("pawnio").join(filename));
        }
    }
    candidates.push(PathBuf::from("pawnio").join(filename));
    candidates.push(PathBuf::from("assets").join("pawnio").join(filename));

    for path in candidates {
        if path.is_file() {
            return std::fs::read(&path)
                .map_err(|e| format!("Failed reading PawnIO module {}: {e}", path.display()));
        }
    }
    Err(format!(
        "PawnIO module '{filename}' not found in pawnio/ directory"
    ))
}

type FnPawnioOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnPawnioLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnPawnioExecute = unsafe extern "system" fn(
    HANDLE,
    *const i8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type FnPawnioClose = unsafe extern "system" fn(HANDLE) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> HANDLE;
    fn WaitForSingleObject(handle: HANDLE, milliseconds: u32) -> u32;
    fn ReleaseMutex(handle: HANDLE) -> i32;
    fn DeviceIoControl(
        device: HANDLE,
        io_control_code: u32,
        in_buffer: *const core::ffi::c_void,
        in_buffer_size: u32,
        out_buffer: *mut core::ffi::c_void,
        out_buffer_size: u32,
        bytes_returned: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
}

// =========================================================================
// SHARED PAWNIO MODULE EXECUTOR & ISA BUS LOCK
// =========================================================================

static PAWNIO_BUS_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

/// Serializes all in-process PawnIO PCI / SMBus / LPC bus accesses so our own
/// telemetry and RGB threads cannot contend on 0xCF8/0xCFC or SuperIO ports.
pub fn pawnio_bus_lock() -> std::sync::MutexGuard<'static, ()> {
    PAWNIO_BUS_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

struct IsaBusLock {
    handle: HANDLE,
    _inproc: std::sync::MutexGuard<'static, ()>,
}

impl IsaBusLock {
    fn acquire() -> Option<Self> {
        let inproc = pawnio_bus_lock();
        let name = crate::native::wide(r"Global\Access_ISABus");
        unsafe {
            let h = CreateMutexW(ptr::null(), 0, name.as_ptr());
            if h.is_null() {
                return None;
            }
            let wait = WaitForSingleObject(h, 250);
            if wait == 0 || wait == 0x0000_0080 {
                Some(Self {
                    handle: h,
                    _inproc: inproc,
                })
            } else {
                CloseHandle(h);
                None
            }
        }
    }
}

impl Drop for IsaBusLock {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                ReleaseMutex(self.handle);
                CloseHandle(self.handle);
            }
        }
    }
}

/// Official inter-process PCI config space mutex (`Global\Access_PCI`) shared with
/// HWiNFO64, LibreHardwareMonitor, CPU-Z, and FanControl to prevent Ring-0 0xCF8/0xCFC collisions.
struct PciBusLock {
    handle: HANDLE,
    _inproc: std::sync::MutexGuard<'static, ()>,
}

impl PciBusLock {
    fn acquire() -> Option<Self> {
        let inproc = pawnio_bus_lock();
        let name = crate::native::wide(r"Global\Access_PCI");
        unsafe {
            let h = CreateMutexW(ptr::null(), 0, name.as_ptr());
            if h.is_null() {
                return None;
            }
            let wait = WaitForSingleObject(h, 150);
            if wait == 0 || wait == 0x0000_0080 {
                Some(Self {
                    handle: h,
                    _inproc: inproc,
                })
            } else {
                CloseHandle(h);
                None
            }
        }
    }
}

impl Drop for PciBusLock {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                ReleaseMutex(self.handle);
                CloseHandle(self.handle);
            }
        }
    }
}

struct PawnIoApi {
    _module: HMODULE,
    open: FnPawnioOpen,
    load: FnPawnioLoad,
    execute: FnPawnioExecute,
    close: FnPawnioClose,
}

unsafe impl Send for PawnIoApi {}
unsafe impl Sync for PawnIoApi {}

static PAWNIO_API: OnceLock<Option<PawnIoApi>> = OnceLock::new();

fn pawnio_api() -> Option<&'static PawnIoApi> {
    PAWNIO_API
        .get_or_init(|| {
            let mut candidates = vec![PathBuf::from(r"C:\Program Files\PawnIO\PawnIOLib.dll")];
            if let Ok(pf) = std::env::var("ProgramFiles") {
                let p = PathBuf::from(pf).join(r"PawnIO\PawnIOLib.dll");
                if !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
            let dll = candidates.into_iter().find(|p| p.is_file())?;
            let wide: Vec<u16> = OsStr::new(&dll).encode_wide().chain([0]).collect();
            unsafe {
                let module = LoadLibraryW(wide.as_ptr());
                if module.is_null() {
                    return None;
                }
                let get = |sym: &[u8]| GetProcAddress(module, sym.as_ptr());
                let (Some(p_open), Some(p_load), Some(p_exec), Some(p_close)) = (
                    get(b"pawnio_open\0"),
                    get(b"pawnio_load\0"),
                    get(b"pawnio_execute\0"),
                    get(b"pawnio_close\0"),
                ) else {
                    FreeLibrary(module);
                    return None;
                };
                type RawProc = unsafe extern "system" fn() -> isize;
                Some(PawnIoApi {
                    _module: module,
                    open: std::mem::transmute::<RawProc, FnPawnioOpen>(p_open),
                    load: std::mem::transmute::<RawProc, FnPawnioLoad>(p_load),
                    execute: std::mem::transmute::<RawProc, FnPawnioExecute>(p_exec),
                    close: std::mem::transmute::<RawProc, FnPawnioClose>(p_close),
                })
            }
        })
        .as_ref()
}

pub fn pawnio_dll_installed() -> bool {
    pawnio_api().is_some()
}

struct PawnModule {
    handle: HANDLE,
    api: &'static PawnIoApi,
}

unsafe impl Send for PawnModule {}

impl PawnModule {
    fn open(blob: &[u8]) -> Result<Self, String> {
        let api = pawnio_api().ok_or("PawnIOLib.dll not installed")?;
        let mut handle: HANDLE = ptr::null_mut();
        let hr = unsafe { (api.open)(&mut handle) };
        if hr < 0 || handle.is_null() {
            return Err(format!("pawnio_open failed (0x{:08X})", hr as u32));
        }
        let hr_load = unsafe { (api.load)(handle, blob.as_ptr(), blob.len()) };
        if hr_load < 0 {
            unsafe { (api.close)(handle) };
            return Err(format!("pawnio_load failed (0x{:08X})", hr_load as u32));
        }
        Ok(Self { handle, api })
    }

    fn exec(&self, name: &[u8], input: &[u64], output: &mut [u64]) -> Result<usize, String> {
        let mut written = 0usize;
        let mut dummy_in = [0u64; 1];
        let mut dummy_out = [0u64; 1];
        let hr = unsafe {
            (self.api.execute)(
                self.handle,
                name.as_ptr().cast(),
                if input.is_empty() {
                    dummy_in.as_mut_ptr()
                } else {
                    input.as_ptr()
                },
                input.len(),
                if output.is_empty() {
                    dummy_out.as_mut_ptr()
                } else {
                    output.as_mut_ptr()
                },
                output.len(),
                &mut written,
            )
        };
        if hr < 0 {
            return Err(format!("PawnIO call failed (0x{:08X})", hr as u32));
        }
        Ok(written)
    }
}

impl Drop for PawnModule {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.api.close)(self.handle) };
        }
    }
}

// =========================================================================
// 1. PURE-RUST CPU TELEMETRY (AMD RYZEN SMN/RAPL & INTEL MSR/RAPL)
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuVendor {
    Amd,
    Intel,
    Other,
}

pub fn cpu_vendor_is_amd() -> bool {
    matches!(detect_cpu_identity().vendor, CpuVendor::Amd)
}

pub fn cpu_vendor_is_intel() -> bool {
    matches!(detect_cpu_identity().vendor, CpuVendor::Intel)
}

#[derive(Debug, Clone)]
struct CpuIdentity {
    vendor: CpuVendor,
    family: u32,
    model: u32,
    brand: String,
}

fn detect_cpu_identity() -> CpuIdentity {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        #[cfg(target_arch = "x86")]
        use std::arch::x86::__cpuid;
        #[cfg(target_arch = "x86_64")]
        use std::arch::x86_64::__cpuid;

        let leaf0 = __cpuid(0);
        let mut vbytes = [0u8; 12];
        vbytes[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
        vbytes[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
        vbytes[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
        let vendor = match &vbytes {
            b"AuthenticAMD" => CpuVendor::Amd,
            b"GenuineIntel" => CpuVendor::Intel,
            _ => CpuVendor::Other,
        };

        let leaf1 = __cpuid(1);
        let base_family = (leaf1.eax >> 8) & 0xF;
        let ext_family = (leaf1.eax >> 20) & 0xFF;
        let family = if base_family == 0xF {
            base_family + ext_family
        } else {
            base_family
        };
        let base_model = (leaf1.eax >> 4) & 0xF;
        let ext_model = (leaf1.eax >> 16) & 0xF;
        let model = if base_family == 0x6 || base_family == 0xF {
            (ext_model << 4) | base_model
        } else {
            base_model
        };

        let max_ext = __cpuid(0x8000_0000).eax;
        let mut brand_bytes = [0u8; 48];
        if max_ext >= 0x8000_0004 {
            for (i, leaf) in [0x8000_0002u32, 0x8000_0003, 0x8000_0004]
                .iter()
                .enumerate()
            {
                let r = __cpuid(*leaf);
                let off = i * 16;
                brand_bytes[off..off + 4].copy_from_slice(&r.eax.to_le_bytes());
                brand_bytes[off + 4..off + 8].copy_from_slice(&r.ebx.to_le_bytes());
                brand_bytes[off + 8..off + 12].copy_from_slice(&r.ecx.to_le_bytes());
                brand_bytes[off + 12..off + 16].copy_from_slice(&r.edx.to_le_bytes());
            }
        }
        let end = brand_bytes.iter().position(|&b| b == 0).unwrap_or(48);
        let brand = String::from_utf8_lossy(&brand_bytes[..end])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        CpuIdentity {
            vendor,
            family,
            model,
            brand: if brand.is_empty() {
                "CPU".into()
            } else {
                brand
            },
        }
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    CpuIdentity {
        vendor: CpuVendor::Other,
        family: 0,
        model: 0,
        brand: "CPU".into(),
    }
}

/// AMD Ryzen Tctl offset table (only first-gen Zen/Zen+ X/TR SKUs had a fixed Tctl offset).
pub fn amd_tctl_offset(brand: &str) -> f64 {
    let b = brand.to_ascii_uppercase();
    if b.contains("1600X") || b.contains("1700X") || b.contains("1800X") {
        20.0
    } else if b.contains("2700X") {
        10.0
    } else if b.contains("1900X")
        || b.contains("1920X")
        || b.contains("1950X")
        || b.contains("2920X")
        || b.contains("2950X")
        || b.contains("2970WX")
        || b.contains("2990WX")
    {
        27.0
    } else {
        0.0
    }
}

/// Decodes AMD Family 17h/19h/1Ah SMN `THM_TCON_CUR_TMP` (0x0005_9800) register into °C.
pub fn decode_amd_smn_tctl(raw: u32, tctl_offset: f64) -> Option<f64> {
    if raw == 0 || raw == u32::MAX {
        return None;
    }
    let mut temp = f64::from((raw >> 21) & 0x7FF) * 0.125;
    if (raw & (1 << 19)) != 0 {
        temp -= 49.0;
    }
    temp -= tctl_offset;
    if (5.0..=135.0).contains(&temp) {
        Some((temp * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Decodes Intel `IA32_TEMPERATURE_TARGET` (0x1A2) + `IA32_PACKAGE_THERM_STATUS` (0x1B1) into °C.
pub fn decode_intel_pkg_temp(target_msr: u64, status_msr: u64) -> Option<f64> {
    let tj_raw = ((target_msr >> 16) & 0xFF) as u32;
    let tjmax = if (65..=125).contains(&tj_raw) {
        f64::from(tj_raw)
    } else {
        100.0
    };
    let valid = (status_msr & (1 << 31)) != 0;
    if !valid {
        return None;
    }
    let delta = ((status_msr >> 16) & 0x7F) as u32;
    let temp = tjmax - f64::from(delta);
    (5.0..=135.0).contains(&temp).then_some(temp)
}

#[derive(Debug, Clone, Default)]
pub struct CpuReading {
    pub hardware: String,
    pub package_temp_c: Option<f64>,
    pub ccd_temps_c: Vec<(String, f64)>,
    pub package_power_w: Option<f64>,
    pub sensor_label: String,
}

struct CpuSession {
    ident: CpuIdentity,
    module: PawnModule,
    energy_unit_j: f64,
    last_energy: Option<(Instant, u32)>,
    last_reading: Option<(Instant, CpuReading)>,
}

static CPU_SESSION: OnceLock<Mutex<Option<CpuSession>>> = OnceLock::new();

fn read_msr_u64(module: &PawnModule, msr: u32) -> Option<u64> {
    let mut out = [0u64; 1];
    module
        .exec(b"ioctl_read_msr\0", &[u64::from(msr)], &mut out)
        .ok()?;
    Some(out[0])
}

fn read_smn_u32(module: &PawnModule, addr: u32) -> Option<u32> {
    let mut out = [0u64; 1];
    module
        .exec(b"ioctl_read_smn\0", &[u64::from(addr)], &mut out)
        .ok()?;
    Some(out[0] as u32)
}

pub fn read_native_cpu() -> Result<Option<CpuReading>, String> {
    if !crate::native::elevated() {
        return Ok(None);
    }
    let lock = CPU_SESSION.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let ident = detect_cpu_identity();
        let (module, energy_unit_j) = match ident.vendor {
            CpuVendor::Amd if ident.family >= 0x17 => {
                let blob = load_pawnio_blob("AMDFamily17.bin")?;
                let m = PawnModule::open(&blob)?;
                let unit_bits = read_msr_u64(&m, 0xC001_0299)
                    .map(|v| ((v >> 8) & 0x1F) as i32)
                    .unwrap_or(16);
                (m, 0.5_f64.powi(unit_bits))
            }
            CpuVendor::Intel => {
                let blob = load_pawnio_blob("IntelMSR.bin")?;
                let m = PawnModule::open(&blob)?;
                let unit_bits = read_msr_u64(&m, 0x606)
                    .map(|v| ((v >> 8) & 0x1F) as i32)
                    .unwrap_or(14);
                (m, 0.5_f64.powi(unit_bits))
            }
            _ => return Ok(None),
        };
        *guard = Some(CpuSession {
            ident,
            module,
            energy_unit_j,
            last_energy: None,
            last_reading: None,
        });
    }
    let sess = guard.as_mut().ok_or("CPU session unavailable")?;
    // Rate-limit Ring-0 SMN/MSR polling to 1.5s so Dashboard + Thermal Lab + Micro-HUD share one safe read
    if let Some((at, ref cached)) = sess.last_reading
        && at.elapsed() < std::time::Duration::from_millis(1500)
    {
        return Ok(Some(cached.clone()));
    }
    let mut reading = CpuReading {
        hardware: sess.ident.brand.clone(),
        ..Default::default()
    };

    match sess.ident.vendor {
        CpuVendor::Amd => {
            // MANDATORY Global\Access_PCI mutex around AMD SMN PCI config-space reads (0xCF8/0xCFC)
            let Some(_pci_lock) = PciBusLock::acquire() else {
                return Ok(sess.last_reading.as_ref().map(|(_, r)| r.clone()));
            };
            let offset = amd_tctl_offset(&sess.ident.brand);
            if let Some(raw) = read_smn_u32(&sess.module, 0x0005_9800) {
                reading.package_temp_c = decode_amd_smn_tctl(raw, offset);
                reading.sensor_label = "Core (Tctl/Tdie)".into();
            }
            // Read Zen2/Zen3/Zen4/Zen5 CCD die temperatures (SMN 0x0005_9954 + idx*4)
            let ccd_base: u32 = if sess.ident.family == 0x17 && sess.ident.model < 0x30 {
                0
            } else {
                0x0005_9954
            };
            if ccd_base != 0 {
                for idx in 0..8u32 {
                    if let Some(raw) = read_smn_u32(&sess.module, ccd_base + idx * 4)
                        && (raw & 0x800) != 0
                    {
                        let c = f64::from(raw & 0x7FF) * 0.125 - 49.0;
                        if (10.0..=130.0).contains(&c) {
                            reading.ccd_temps_c.push((
                                format!("CCD{} (Tdie)", idx + 1),
                                (c * 10.0).round() / 10.0,
                            ));
                        }
                    }
                }
            }
            if let Some(raw_e) = read_msr_u64(&sess.module, 0xC001_029B) {
                let cur = raw_e as u32;
                let now = Instant::now();
                if let Some((prev_t, prev_e)) = sess.last_energy {
                    let dt = now.saturating_duration_since(prev_t).as_secs_f64();
                    if dt >= 0.2 {
                        let delta = cur.wrapping_sub(prev_e);
                        let watts = (f64::from(delta) * sess.energy_unit_j) / dt;
                        if (0.5..=650.0).contains(&watts) {
                            reading.package_power_w = Some((watts * 10.0).round() / 10.0);
                        }
                    }
                }
                sess.last_energy = Some((now, cur));
            }
        }
        CpuVendor::Intel => {
            let target = read_msr_u64(&sess.module, 0x1A2).unwrap_or(0);
            let status = read_msr_u64(&sess.module, 0x1B1)
                .or_else(|| read_msr_u64(&sess.module, 0x19C))
                .unwrap_or(0);
            reading.package_temp_c = decode_intel_pkg_temp(target, status);
            reading.sensor_label = "CPU Package".into();
            if let Some(raw_e) = read_msr_u64(&sess.module, 0x611) {
                let cur = raw_e as u32;
                let now = Instant::now();
                if let Some((prev_t, prev_e)) = sess.last_energy {
                    let dt = now.saturating_duration_since(prev_t).as_secs_f64();
                    if dt >= 0.2 {
                        let delta = cur.wrapping_sub(prev_e);
                        let watts = (f64::from(delta) * sess.energy_unit_j) / dt;
                        if (0.5..=650.0).contains(&watts) {
                            reading.package_power_w = Some((watts * 10.0).round() / 10.0);
                        }
                    }
                }
                sess.last_energy = Some((now, cur));
            }
        }
        CpuVendor::Other => return Ok(None),
    }
    sess.last_reading = Some((Instant::now(), reading.clone()));
    Ok(Some(reading))
}

// =========================================================================
// 2. PURE-RUST SUPERIO ENGINE (ITE IT86xx/IT87xx & NUVOTON NCT677x/NCT679x)
//    Full Telemetry + Software PWM Fan Control + Safe BIOS Auto Restore!
// =========================================================================

#[derive(Debug, Clone)]
pub struct NativeFanReading {
    pub id: String,
    pub control_id: Option<String>,
    pub name: String,
    pub hardware: String,
    pub category: String,
    pub rpm: u32,
    pub pwm_pct: Option<f64>,
    pub controllable: bool,
    pub min_pct: u8,
    pub max_pct: u8,
}

#[derive(Debug, Clone, Default)]
pub struct NativeSuperIoSnapshot {
    pub chips: Vec<String>,
    pub temperatures: Vec<ProviderTemp>,
    pub fans: Vec<NativeFanReading>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SuperIoKind {
    Ite(u16),
    Nuvoton(u16),
}

struct DetectedChip {
    lpc: PawnModule,
    slot: u64,
    kind: SuperIoKind,
    name: &'static str,
    base: u16,
    disabled_fans: [bool; 6],
    has_ext_reg: bool,
    has_alt_6th: bool,
}

#[derive(Debug, Clone)]
struct SavedPwmRegs {
    chip_idx: usize,
    fan_idx: usize,
    orig_mode: u8,
    orig_duty: u8,
    orig_main_bit: Option<bool>,
}

struct SuperIoManager {
    chips: Vec<DetectedChip>,
    saved_pwm: HashMap<String, SavedPwmRegs>,
}

static SUPERIO_MGR: OnceLock<Mutex<Option<SuperIoManager>>> = OnceLock::new();

fn ite_chip_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x8688 => "ITE IT8688E",
        0x8686 => "ITE IT8686E",
        0x8689 => "ITE IT8689E",
        0x8695 => "ITE IT87952E",
        0x8696 => "ITE IT8696E",
        0x8655 => "ITE IT8655E",
        0x8665 => "ITE IT8665E",
        0x8628 => "ITE IT8628E",
        0x8625 => "ITE IT8625E",
        0x8623 => "ITE IT8623E",
        0x8622 => "ITE IT8622E",
        0x8620 => "ITE IT8620E",
        0x8659 => "ITE IT8659E",
        0x8668 => "ITE IT8668E",
        0x8671 => "ITE IT8671E",
        0x8685 => "ITE IT8685E",
        0x8693 => "ITE IT8693E",
        0x8786 => "ITE IT8786E",
        0x8790 => "ITE IT8790E",
        0x8791 => "ITE IT8791E",
        0x8792 | 0x8733 => "ITE IT8792E",
        0x8795 => "ITE IT8795E",
        0x8772 => "ITE IT8772E",
        0x8771 => "ITE IT8771E",
        0x8728 => "ITE IT8728F",
        0x8726 => "ITE IT8726F",
        0x8721 => "ITE IT8721F",
        0x8720 => "ITE IT8720F",
        0x8718 => "ITE IT8718F",
        0x8716 => "ITE IT8716F",
        0x8712 => "ITE IT8712F",
        0x8705 => "ITE IT8705F",
        0x8613 => "ITE IT8613E",
        0x8631 => "ITE IT8631E",
        0x8638 => "ITE IT8638E",
        _ => return None,
    })
}

fn is_ite_secondary(id: u16) -> bool {
    matches!(id, 0x8733 | 0x8790 | 0x8792 | 0x8795 | 0x8695)
}

fn ite_has_ext_reg(id: u16) -> bool {
    matches!(
        id,
        0x8721
            | 0x8728
            | 0x8665
            | 0x8686
            | 0x8688
            | 0x8689
            | 0x8695
            | 0x8628
            | 0x8625
            | 0x8620
            | 0x8613
            | 0x8733
            | 0x8792
            | 0x8795
            | 0x8655
            | 0x8631
            | 0x8638
            | 0x8696
            | 0x8772
    )
}

fn decode_ite_16bit_rpm(lsb: u8, msb: u8) -> u32 {
    let raw = (u32::from(msb) << 8) | u32::from(lsb);
    if raw > 0x3F && raw < 0xFFFF {
        1_350_000 / (raw * 2)
    } else {
        0
    }
}

fn ite_fan_layout(id: u16) -> &'static [(u8, u8, Option<u8>, Option<u8>)] {
    // (lsb_tach, msb_tach, pwm_duty_ext_or_direct_reg, pwm_mode_ctrl_reg)
    if is_ite_secondary(id) {
        return &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
        ];
    }
    match id {
        0x8686 | 0x8688 => &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
            (0x80, 0x81, Some(0x7B), Some(0x7F)),
            (0x82, 0x83, Some(0xA3), Some(0xA7)),
            (0x4C, 0x4D, None, None),
        ],
        0x8689 | 0x8696 | 0x8628 => &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
            (0x80, 0x81, Some(0x7B), Some(0x7F)),
            (0x82, 0x83, Some(0xA3), Some(0xA7)),
            (0x4C, 0x4D, Some(0xAB), Some(0xAF)),
        ],
        0x8625 | 0x8665 => &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
            (0x80, 0x81, Some(0x7B), Some(0x1E)),
            (0x82, 0x83, Some(0xA3), Some(0x1F)),
            (0x93, 0x94, Some(0xAB), Some(0x92)),
        ],
        0x8613 => &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
            (0x80, 0x81, Some(0x7B), Some(0x7F)),
            (0x82, 0x83, None, None),
        ],
        _ => &[
            (0x0D, 0x18, Some(0x63), Some(0x15)),
            (0x0E, 0x19, Some(0x6B), Some(0x16)),
            (0x0F, 0x1A, Some(0x73), Some(0x17)),
            (0x80, 0x81, Some(0x7B), Some(0x7F)),
            (0x82, 0x83, Some(0xA3), Some(0xA7)),
        ],
    }
}

fn nuvoton_chip_name(id: u16) -> Option<&'static str> {
    Some(match id & 0xFFF0 {
        0xC560 => "Nuvoton NCT6779D",
        0xC800 => "Nuvoton NCT6791D",
        0xC910 => "Nuvoton NCT6792D",
        0xD120 => "Nuvoton NCT6793D",
        0xD350 => "Nuvoton NCT6795D",
        0xD420 => "Nuvoton NCT6796D",
        0xD450 => "Nuvoton NCT6797D",
        0xD428 | 0xD42A => "Nuvoton NCT6798D",
        0xD800 => "Nuvoton NCT6799D",
        _ => return None,
    })
}

impl DetectedChip {
    fn pio_inb(&self, port: u16) -> Result<u8, String> {
        lpc_pio_inb(&self.lpc, port)
    }

    fn pio_outb(&self, port: u16, val: u8) -> Result<(), String> {
        lpc_pio_outb(&self.lpc, port, val)
    }

    fn read_ec(&self, reg: u8) -> Result<u8, String> {
        self.pio_outb(self.base + 5, reg)?;
        self.pio_inb(self.base + 6)
    }

    fn write_ec(&self, reg: u8, val: u8) -> Result<(), String> {
        self.pio_outb(self.base + 5, reg)?;
        self.pio_outb(self.base + 6, val)?;
        let _ = self.pio_inb(self.base + 5);
        Ok(())
    }

    fn read_nuvoton_bank(&self, bank: u8, reg: u8) -> Result<u8, String> {
        self.write_ec(0x4E, bank)?;
        self.read_ec(reg)
    }

    fn write_nuvoton_bank(&self, bank: u8, reg: u8, val: u8) -> Result<(), String> {
        self.write_ec(0x4E, bank)?;
        self.write_ec(reg, val)
    }
}

fn lpc_select_slot(lpc: &PawnModule, slot: u64) -> Result<(), String> {
    lpc.exec(b"ioctl_select_slot\0", &[slot], &mut [])
        .map(|_| ())
}

fn lpc_find_bars(lpc: &PawnModule) -> Result<(), String> {
    lpc.exec(b"ioctl_find_bars\0", &[], &mut []).map(|_| ())
}

fn lpc_superio_inb(lpc: &PawnModule, reg: u8) -> Result<u8, String> {
    let mut out = [0u64; 1];
    lpc.exec(b"ioctl_superio_inb\0", &[u64::from(reg)], &mut out)?;
    Ok((out[0] & 0xFF) as u8)
}

fn lpc_superio_inw(lpc: &PawnModule, reg: u8) -> Result<u16, String> {
    let mut out = [0u64; 1];
    lpc.exec(b"ioctl_superio_inw\0", &[u64::from(reg)], &mut out)?;
    Ok((out[0] & 0xFFFF) as u16)
}

fn lpc_superio_outb(lpc: &PawnModule, reg: u8, val: u8) -> Result<(), String> {
    lpc.exec(
        b"ioctl_superio_outb\0",
        &[u64::from(reg), u64::from(val)],
        &mut [],
    )
    .map(|_| ())
}

fn lpc_pio_inb(lpc: &PawnModule, port: u16) -> Result<u8, String> {
    let mut out = [0u64; 1];
    lpc.exec(b"ioctl_pio_inb\0", &[u64::from(port)], &mut out)?;
    Ok((out[0] & 0xFF) as u8)
}

fn lpc_pio_outb(lpc: &PawnModule, port: u16, val: u8) -> Result<(), String> {
    lpc.exec(
        b"ioctl_pio_outb\0",
        &[u64::from(port), u64::from(val)],
        &mut [],
    )
    .map(|_| ())
}

fn it87_enter(lpc: &PawnModule, slot: u64) -> Result<(), String> {
    let port = if slot == 0 { 0x2Eu16 } else { 0x4Eu16 };
    lpc_pio_outb(lpc, port, 0x87)?;
    lpc_pio_outb(lpc, port, 0x01)?;
    lpc_pio_outb(lpc, port, 0x55)?;
    lpc_pio_outb(lpc, port, if slot == 0 { 0x55 } else { 0xAA })
}

fn it87_exit(lpc: &PawnModule, slot: u64) {
    let port = if slot == 0 { 0x2Eu16 } else { 0x4Eu16 };
    let _ = lpc_pio_outb(lpc, port, 0x02);
    let _ = lpc_pio_outb(lpc, port + 1, 0x02);
}

fn nuvoton_enter(lpc: &PawnModule, slot: u64) -> Result<(), String> {
    let port = if slot == 0 { 0x2Eu16 } else { 0x4Eu16 };
    lpc_pio_outb(lpc, port, 0x87)?;
    lpc_pio_outb(lpc, port, 0x87)
}

fn nuvoton_exit(lpc: &PawnModule, slot: u64) {
    let port = if slot == 0 { 0x2Eu16 } else { 0x4Eu16 };
    let _ = lpc_pio_outb(lpc, port, 0xAA);
}

fn is_laptop_chassis_type(code: u16) -> bool {
    // SMBIOS System Enclosure ChassisTypes: Portable(8), Laptop(9), Notebook(10),
    // Hand Held(11), Docking(12), Sub Notebook(14), Tablet(30), Convertible(31), Detachable(32).
    matches!(code, 8..=12 | 14 | 30..=32)
}

/// Returns true if SMBIOS System Enclosure reports a mobile/laptop form factor where direct
/// SuperIO `0x2E`/`0x4E` probing risks colliding with a vendor Embedded Controller.
pub(crate) fn is_laptop_chassis() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct EnclosureRow {
            chassis_types: Option<Vec<u16>>,
        }
        let Ok(conn) = wmi::WMIConnection::new() else {
            return false;
        };
        let Ok(rows) =
            conn.raw_query::<EnclosureRow>("SELECT ChassisTypes FROM Win32_SystemEnclosure")
        else {
            return false;
        };
        rows.into_iter()
            .filter_map(|r| r.chassis_types)
            .flatten()
            .any(is_laptop_chassis_type)
    })
}

impl SuperIoManager {
    fn open_and_detect() -> Result<Self, String> {
        if is_laptop_chassis() {
            return Err(
                "SuperIO direct I/O skipped on laptop/mobile chassis (EC conflict safety guard)."
                    .into(),
            );
        }
        let blob = load_pawnio_blob("LpcIO.bin")?;
        let mut mgr = Self {
            chips: Vec::new(),
            saved_pwm: HashMap::new(),
        };
        let Some(_isa_lock) = IsaBusLock::acquire() else {
            return Err("ISA bus mutex busy".into());
        };
        for slot in 0..2u64 {
            // Each slot gets its own isolated PawnModule handle so LpcIO's internal `g_register_port`
            // and discovered `g_bars[]` persist permanently without `ioctl_select_slot` clearing them.
            let lpc = PawnModule::open(&blob)?;
            if lpc_select_slot(&lpc, slot).is_err() {
                continue;
            }

            // Try ITE IT86xx / IT87xx first.
            // Check whether config mode is already open before calling it87_enter, and retry once on 0xFFFF.
            let pre_open_ite = lpc_superio_inw(&lpc, 0x20)
                .ok()
                .and_then(ite_chip_name)
                .is_some();
            let entered = pre_open_ite || it87_enter(&lpc, slot).is_ok();
            if entered {
                let mut chip_id = lpc_superio_inw(&lpc, 0x20).unwrap_or(0xFFFF);
                if chip_id == 0xFFFF {
                    it87_exit(&lpc, slot);
                    if it87_enter(&lpc, slot).is_ok() {
                        chip_id = lpc_superio_inw(&lpc, 0x20).unwrap_or(0xFFFF);
                    }
                }
                if let Some(name) = ite_chip_name(chip_id) {
                    // CRITICAL: find_bars MUST run INSIDE SuperIO config mode while chip_id != 0xFF!
                    let bars_ok = lpc_find_bars(&lpc).is_ok();
                    let mut base = 0u16;
                    let mut active = false;
                    if bars_ok && lpc_superio_outb(&lpc, 0x07, 0x04).is_ok() {
                        active = (lpc_superio_inb(&lpc, 0x30).unwrap_or(0) & 1) != 0;
                        let candidate = lpc_superio_inw(&lpc, 0x60).unwrap_or(0) & 0xFFF8;
                        if (0x100..0xFF00).contains(&candidate) {
                            base = candidate;
                        }
                    }
                    it87_exit(&lpc, slot);
                    if base >= 0x100 {
                        let mut chip = DetectedChip {
                            lpc,
                            slot,
                            kind: SuperIoKind::Ite(chip_id),
                            name,
                            base,
                            disabled_fans: [false; 6],
                            has_ext_reg: ite_has_ext_reg(chip_id),
                            has_alt_6th: matches!(chip_id, 0x8625 | 0x8665),
                        };
                        let ec_live = active
                            || is_ite_secondary(chip_id)
                            || chip.read_ec(0x00).is_ok_and(|v| v != 0xFF);
                        if !ec_live {
                            continue;
                        }
                        if let Ok(modes) = chip.read_ec(0x0C) {
                            let fan_len = ite_fan_layout(chip_id).len();
                            if fan_len >= 5 {
                                chip.disabled_fans[3] = (modes & (1 << 4)) == 0;
                                chip.disabled_fans[4] = (modes & (1 << 5)) == 0;
                            }
                            if fan_len >= 6 {
                                if chip.has_alt_6th {
                                    if let Ok(alt) = chip.read_ec(0x0B) {
                                        chip.disabled_fans[5] = (alt & (1 << 3)) == 0;
                                    }
                                } else {
                                    chip.disabled_fans[5] = (modes & (1 << 2)) == 0;
                                }
                            }
                        }
                        mgr.chips.push(chip);
                        continue;
                    }
                } else {
                    it87_exit(&lpc, slot);
                }
            }

            // Try Nuvoton NCT677x / NCT679x on a clean PawnModule handle
            let lpc = PawnModule::open(&blob)?;
            if lpc_select_slot(&lpc, slot).is_err() {
                continue;
            }
            if nuvoton_enter(&lpc, slot).is_ok() {
                let chip_id = lpc_superio_inw(&lpc, 0x20).unwrap_or(0xFFFF);
                if let Some(name) = nuvoton_chip_name(chip_id) {
                    let bars_ok = lpc_find_bars(&lpc).is_ok();
                    let mut base = 0u16;
                    if bars_ok
                        && lpc_superio_outb(&lpc, 0x07, 0x0B).is_ok()
                        && (lpc_superio_inb(&lpc, 0x30).unwrap_or(0) & 1) != 0
                    {
                        base = lpc_superio_inw(&lpc, 0x60).unwrap_or(0) & 0xFFF8;
                    }
                    nuvoton_exit(&lpc, slot);
                    if (0x100..0xFF00).contains(&base) {
                        mgr.chips.push(DetectedChip {
                            lpc,
                            slot,
                            kind: SuperIoKind::Nuvoton(chip_id),
                            name,
                            base,
                            disabled_fans: [false; 6],
                            has_ext_reg: false,
                            has_alt_6th: false,
                        });
                    }
                } else {
                    nuvoton_exit(&lpc, slot);
                }
            }
        }
        Ok(mgr)
    }

    fn poll(&self) -> NativeSuperIoSnapshot {
        let mut snap = NativeSuperIoSnapshot::default();
        // MANDATORY ISA bus mutex — never touch LPC/EC ports without holding Global\Access_ISABus
        let Some(_lock) = IsaBusLock::acquire() else {
            return snap;
        };
        let multi_chip = self.chips.len() > 1;
        for (chip_idx, chip) in self.chips.iter().enumerate() {
            let slot_id = chip.slot as usize;
            snap.chips
                .push(format!("{} @ 0x{:04X}", chip.name, chip.base));
            match chip.kind {
                SuperIoKind::Ite(chip_id) => {
                    let fan_regs = ite_fan_layout(chip_id);
                    for (idx, &(lsb_r, msb_r, pwm_r, mode_r)) in fan_regs.iter().enumerate() {
                        let mut lsb = chip.read_ec(lsb_r).unwrap_or(0xFF);
                        let mut msb = chip.read_ec(msb_r).unwrap_or(0xFF);
                        let raw = (u32::from(msb) << 8) | u32::from(lsb);
                        if raw == 0xFFFF || raw == 0x0000 {
                            lsb = chip.read_ec(lsb_r).unwrap_or(0xFF);
                            msb = chip.read_ec(msb_r).unwrap_or(0xFF);
                        }
                        let rpm = decode_ite_16bit_rpm(lsb, msb);
                        let mode_byte = mode_r.and_then(|mr| chip.read_ec(mr).ok());
                        let controllable =
                            pwm_r.is_some() && mode_r.is_some() && mode_byte.is_some();
                        let pwm = match (mode_byte, pwm_r) {
                            // Bit 7 set = hardware BIOS SmartGuardian Auto mode (no fixed manual PWM readout)
                            (Some(m), Some(pr)) if (m & 0x80) == 0 => {
                                if chip.has_ext_reg {
                                    chip.read_ec(pr)
                                        .ok()
                                        .map(|v| ((f64::from(v) / 255.0) * 100.0).round())
                                } else {
                                    Some(((f64::from(m & 0x7F) / 127.0) * 100.0).round())
                                }
                            }
                            _ => None,
                        };
                        let enabled_header = idx < 3 || !chip.disabled_fans[idx];
                        if rpm > 0 || (controllable && enabled_header) {
                            let id = format!("native/sio/{slot_id}/fan/{}", idx + 1);
                            let control_id = controllable
                                .then(|| format!("native/sio/{slot_id}/ctrl/{}", idx + 1));
                            snap.fans.push(NativeFanReading {
                                id,
                                control_id,
                                name: if multi_chip {
                                    format!(
                                        "{} Fan #{}",
                                        chip.name.trim_start_matches("ITE "),
                                        idx + 1
                                    )
                                } else {
                                    format!("Fan #{}", idx + 1)
                                },
                                hardware: chip.name.into(),
                                category: "motherboard".into(),
                                rpm,
                                pwm_pct: pwm,
                                controllable,
                                min_pct: 0,
                                max_pct: 100,
                            });
                        }
                    }
                    let temp_count = if is_ite_secondary(chip_id) {
                        3u8
                    } else if chip_id == 0x8686 {
                        7u8
                    } else {
                        6u8
                    };
                    for idx in 0..temp_count {
                        if let Ok(raw) = chip.read_ec(0x29 + idx) {
                            let temp = raw as i8;
                            if (8..=118).contains(&temp) {
                                snap.temperatures.push(ProviderTemp {
                                    id: format!("native/sio/{slot_id}/temp/{}", idx + 1),
                                    name: if multi_chip {
                                        format!(
                                            "{} Temp #{}",
                                            chip.name.trim_start_matches("ITE "),
                                            idx + 1
                                        )
                                    } else {
                                        format!("Board Temp #{}", idx + 1)
                                    },
                                    hardware: chip.name.into(),
                                    category: "motherboard".into(),
                                    value_c: f64::from(temp),
                                    min_c: None,
                                    max_c: None,
                                });
                            }
                        }
                    }
                }
                SuperIoKind::Nuvoton(_) => {
                    // Nuvoton NCT679x: Bank 4 Fan RPMs (0xC0..0xCC), Banks 1..6 PWM controls (0x01 duty, 0x02 mode)
                    let rpm_regs: [(u8, u8); 6] = [
                        (0xC0, 0xC1),
                        (0xC2, 0xC3),
                        (0xC4, 0xC5),
                        (0xC6, 0xC7),
                        (0xC8, 0xC9),
                        (0xCA, 0xCB),
                    ];
                    for (idx, &(hi_r, lo_r)) in rpm_regs.iter().enumerate() {
                        let hi = chip.read_nuvoton_bank(4, hi_r).unwrap_or(0);
                        let lo = chip.read_nuvoton_bank(4, lo_r).unwrap_or(0);
                        let rpm = ((u32::from(hi) << 8) | u32::from(lo)).min(20_000);
                        let bank = (idx as u8) + 1;
                        let pwm = chip
                            .read_nuvoton_bank(bank, 0x01)
                            .ok()
                            .map(|v| ((f64::from(v) / 255.0) * 100.0).round());
                        let controllable = pwm.is_some();
                        if rpm > 0 || controllable {
                            let id = format!("native/sio/{slot_id}/fan/{}", idx + 1);
                            let control_id = controllable
                                .then(|| format!("native/sio/{slot_id}/ctrl/{}", idx + 1));
                            snap.fans.push(NativeFanReading {
                                id,
                                control_id,
                                name: if multi_chip {
                                    format!(
                                        "{} Fan #{}",
                                        chip.name.trim_start_matches("Nuvoton "),
                                        idx + 1
                                    )
                                } else {
                                    format!("Fan #{}", idx + 1)
                                },
                                hardware: chip.name.into(),
                                category: "motherboard".into(),
                                rpm,
                                pwm_pct: pwm,
                                controllable,
                                min_pct: 0,
                                max_pct: 100,
                            });
                        }
                    }
                    // Bank 4 temperature sensors (0x90..0x95)
                    for idx in 0..6u8 {
                        if let Ok(raw) = chip.read_nuvoton_bank(4, 0x90 + idx) {
                            let temp = raw as i8;
                            if (8..=118).contains(&temp) {
                                snap.temperatures.push(ProviderTemp {
                                    id: format!("native/sio/{slot_id}/temp/{}", idx + 1),
                                    name: if multi_chip {
                                        format!(
                                            "{} Temp #{}",
                                            chip.name.trim_start_matches("Nuvoton "),
                                            idx + 1
                                        )
                                    } else {
                                        format!("Board Temp #{}", idx + 1)
                                    },
                                    hardware: chip.name.into(),
                                    category: "motherboard".into(),
                                    value_c: f64::from(temp),
                                    min_c: None,
                                    max_c: None,
                                });
                            }
                        }
                    }
                    // Restore Nuvoton bank register back to Bank 0 so BIOS/ACPI reads aren't left on Bank 4.
                    let _ = chip.write_ec(0x4E, 0);
                }
            }
            let _ = chip_idx;
        }
        snap
    }

    fn parse_control_id(control_id: &str) -> Option<(usize, usize)> {
        let rest = control_id.strip_prefix("native/sio/")?;
        let (c_str, f_str) = rest.split_once("/ctrl/")?;
        let slot_id: usize = c_str.parse().ok()?;
        let fan_1based: usize = f_str.parse().ok()?;
        (fan_1based >= 1).then_some((slot_id, fan_1based - 1))
    }

    fn set_pwm(&mut self, control_id: &str, percent: u8) -> Result<(), String> {
        let (slot_id, fan_idx) = Self::parse_control_id(control_id)
            .ok_or_else(|| format!("Unknown native fan control ID: {control_id}"))?;
        let chip_idx = self
            .chips
            .iter()
            .position(|c| c.slot as usize == slot_id)
            .ok_or("SuperIO chip slot not detected")?;
        let chip_kind = self
            .chips
            .get(chip_idx)
            .map(|c| (c.kind, c.has_ext_reg))
            .ok_or("SuperIO chip index out of range")?;
        let duty = ((u16::from(percent.min(100)) * 255) / 100) as u8;
        let Some(_lock) = IsaBusLock::acquire() else {
            return Err("ISA bus busy — try again".into());
        };
        let chip = &self.chips[chip_idx];
        match chip_kind.0 {
            SuperIoKind::Ite(chip_id) => {
                let layout = ite_fan_layout(chip_id);
                let Some(&(_, _, Some(duty_reg), Some(mode_reg))) = layout.get(fan_idx) else {
                    return Err("Fan header does not support PWM write".into());
                };
                if !self.saved_pwm.contains_key(control_id) {
                    let orig_mode = chip.read_ec(mode_reg)?;
                    let orig_duty = if chip_kind.1 {
                        chip.read_ec(duty_reg)?
                    } else {
                        orig_mode
                    };
                    let orig_main_bit = if fan_idx < 3 {
                        chip.read_ec(0x13).ok().map(|v| (v & (1 << fan_idx)) != 0)
                    } else {
                        None
                    };
                    self.saved_pwm.insert(
                        control_id.to_owned(),
                        SavedPwmRegs {
                            chip_idx,
                            fan_idx,
                            orig_mode,
                            orig_duty,
                            orig_main_bit,
                        },
                    );
                }
                if fan_idx < 3
                    && let Ok(main_val) = chip.read_ec(0x13)
                    && (main_val & (1 << fan_idx)) == 0
                {
                    let _ = chip.write_ec(0x13, main_val | (1 << fan_idx));
                }
                let cur_mode = chip.read_ec(mode_reg)?;
                if chip_kind.1 {
                    let mode_out = if chip_id == 0x8689 {
                        0x7F
                    } else {
                        cur_mode & 0x7F
                    };
                    chip.write_ec(mode_reg, mode_out)?;
                    chip.write_ec(duty_reg, duty)?;
                } else {
                    chip.write_ec(mode_reg, duty >> 1)?;
                }
                Ok(())
            }
            SuperIoKind::Nuvoton(_) => {
                if fan_idx >= 6 {
                    return Err("Nuvoton fan channel out of range".into());
                }
                let bank = (fan_idx as u8) + 1;
                if !self.saved_pwm.contains_key(control_id) {
                    let orig_mode = chip.read_nuvoton_bank(bank, 0x02)?;
                    let orig_duty = chip.read_nuvoton_bank(bank, 0x09)?;
                    self.saved_pwm.insert(
                        control_id.to_owned(),
                        SavedPwmRegs {
                            chip_idx,
                            fan_idx,
                            orig_mode,
                            orig_duty,
                            orig_main_bit: None,
                        },
                    );
                }
                // Nuvoton Manual mode (bits 7..4 = 0x0) + target duty at reg 0x09
                let cur_mode = chip.read_nuvoton_bank(bank, 0x02)?;
                chip.write_nuvoton_bank(bank, 0x02, cur_mode & 0x0F)?;
                chip.write_nuvoton_bank(bank, 0x09, duty)?;
                let _ = chip.write_ec(0x4E, 0);
                Ok(())
            }
        }
    }

    fn restore_auto(&mut self, control_id: &str) -> Result<(), String> {
        let Some(saved) = self.saved_pwm.remove(control_id) else {
            return Ok(());
        };
        let Some(chip) = self.chips.get(saved.chip_idx) else {
            return Ok(());
        };
        let Some(_lock) = IsaBusLock::acquire() else {
            return Ok(());
        };
        match chip.kind {
            SuperIoKind::Ite(chip_id) => {
                let layout = ite_fan_layout(chip_id);
                if let Some(&(_, _, Some(duty_reg), Some(mode_reg))) = layout.get(saved.fan_idx) {
                    if chip.has_ext_reg {
                        let _ = chip.write_ec(duty_reg, saved.orig_duty);
                    }
                    let _ = chip.write_ec(mode_reg, saved.orig_mode);
                    if saved.fan_idx < 3
                        && let Some(was_enabled) = saved.orig_main_bit
                        && let Ok(val) = chip.read_ec(0x13)
                    {
                        let is_enabled = (val & (1 << saved.fan_idx)) != 0;
                        if is_enabled != was_enabled {
                            let _ = chip.write_ec(0x13, val ^ (1 << saved.fan_idx));
                        }
                    }
                }
            }
            SuperIoKind::Nuvoton(_) => {
                if saved.fan_idx < 6 {
                    let bank = (saved.fan_idx as u8) + 1;
                    let _ = chip.write_nuvoton_bank(bank, 0x09, saved.orig_duty);
                    let _ = chip.write_nuvoton_bank(bank, 0x02, saved.orig_mode);
                    let _ = chip.write_ec(0x4E, 0);
                }
            }
        }
        Ok(())
    }

    fn restore_all(&mut self) {
        let keys: Vec<String> = self.saved_pwm.keys().cloned().collect();
        for k in keys {
            let _ = self.restore_auto(&k);
        }
    }
}

impl Drop for SuperIoManager {
    fn drop(&mut self) {
        self.restore_all();
    }
}

pub fn read_native_superio() -> Result<Option<NativeSuperIoSnapshot>, String> {
    if !crate::native::elevated() {
        return Ok(None);
    }
    let lock = SUPERIO_MGR.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mgr = SuperIoManager::open_and_detect()?;
        if mgr.chips.is_empty() {
            return Ok(None);
        }
        *guard = Some(mgr);
    }
    Ok(guard.as_ref().map(SuperIoManager::poll))
}

pub fn set_native_fan_pwm(control_id: &str, percent: u8) -> Result<(), String> {
    if let Some(rest) = control_id.strip_prefix("nvml/gpu/0/control/") {
        let idx: u32 = rest.parse().map_err(|_| "Invalid GPU fan index")?;
        return crate::sensors::nvml_set_gpu_fan(idx, u32::from(percent));
    }
    let lock = SUPERIO_MGR.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mgr = guard
        .as_mut()
        .ok_or("Native SuperIO controller is not active (requires Admin + PawnIO).")?;
    mgr.set_pwm(control_id, percent)
}

pub fn reset_native_fan_auto(control_id: &str) -> Result<(), String> {
    if let Some(rest) = control_id.strip_prefix("nvml/gpu/0/control/") {
        let idx: u32 = rest.parse().map_err(|_| "Invalid GPU fan index")?;
        return crate::sensors::nvml_reset_gpu_fan(idx);
    }
    let lock = SUPERIO_MGR.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mgr) = guard.as_mut() {
        mgr.restore_auto(control_id)?;
    }
    Ok(())
}

pub fn reset_all_native_fans() {
    crate::sensors::nvml_reset_all_gpu_fans();
    if let Some(lock) = SUPERIO_MGR.get() {
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mgr) = guard.as_mut() {
            mgr.restore_all();
        }
    }
}

// =========================================================================
// 3. PURE-RUST NATIVE WIN32 NVME / SATA DRIVE TEMPERATURE ENGINE
//    Multi-tier probe:
//      A) IOCTL_STORAGE_QUERY_PROPERTY (Device & Adapter Temperature Property 14/15)
//      B) IOCTL_STORAGE_QUERY_PROPERTY (NVMe Health/SMART Log Page 0x02, Property 50/49)
//      C) IOCTL_ATA_PASS_THROUGH (SATA SMART Attribute 0xC2 / 0xBE)
//      D) WMI MSFT_DiskToStorageReliabilityCounter fallback
// =========================================================================

const GENERIC_READ_ACCESS: u32 = 0x8000_0000;
const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_ATA_PASS_THROUGH: u32 = 0x0004_D02C;
const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 14;
const STORAGE_ADAPTER_TEMPERATURE_PROPERTY: u32 = 15;
const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY: u32 = 49;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
const PROPERTY_STANDARD_QUERY: u32 = 0;
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
const BUS_TYPE_USB: u32 = 7;
const BUS_TYPE_NVME: u32 = 17;

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 4],
}

#[repr(C)]
struct AtaPassThroughEx {
    length: u16,
    ata_flags: u16,
    path_id: u8,
    target_id: u8,
    lun: u8,
    reserved_as_uchar: u8,
    data_transfer_length: u32,
    time_out_value: u32,
    reserved_as_ulong: u32,
    data_buffer_offset: usize,
    previous_task_file: [u8; 8],
    current_task_file: [u8; 8],
}

#[derive(Debug, Clone)]
pub struct NativeDriveTemp {
    pub id: String,
    pub name: String,
    pub hardware: String,
    pub value_c: f64,
    pub warn_c: Option<f64>,
    pub crit_c: Option<f64>,
}

fn read_drive_descriptor(handle: HANDLE, index: u32) -> (String, u32) {
    let query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut buf = [0u8; 1024];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            std::mem::size_of::<StoragePropertyQuery>() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < 36 {
        return (format!("PhysicalDrive{index}"), 0);
    }
    let read_cstr = |off: usize| -> String {
        if off == 0 || off >= buf.len() {
            return String::new();
        }
        let slice = &buf[off..];
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        String::from_utf8_lossy(&slice[..end]).trim().to_owned()
    };
    let vendor_off = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as usize;
    let prod_off = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]) as usize;
    let bus_type = u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]);
    let vendor = read_cstr(vendor_off);
    let prod = read_cstr(prod_off);
    let combined = if !vendor.is_empty()
        && !prod
            .to_ascii_lowercase()
            .contains(&vendor.to_ascii_lowercase())
    {
        format!("{vendor} {prod}")
    } else {
        prod
    };
    let model = if combined.trim().is_empty() {
        format!("PhysicalDrive{index}")
    } else {
        combined.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    (model, bus_type)
}

fn parse_storage_temp_descriptor(buf: &[u8], idx: u32, model: &str) -> Vec<NativeDriveTemp> {
    if buf.len() < 40 {
        return Vec::new();
    }
    let crit_global = i16::from_le_bytes([buf[8], buf[9]]);
    let warn_global = i16::from_le_bytes([buf[10], buf[11]]);
    let info_count = u16::from_le_bytes([buf[12], buf[13]]).min(8) as usize;
    let mut out = Vec::new();
    // STORAGE_TEMPERATURE_DATA_DESCRIPTOR header is 24 bytes; each STORAGE_TEMPERATURE_INFO is 16 bytes
    for s in 0..info_count {
        let off = 24 + s * 16;
        if off + 16 > buf.len() {
            break;
        }
        let temp_i16 = i16::from_le_bytes([buf[off + 2], buf[off + 3]]);
        let over_thresh = i16::from_le_bytes([buf[off + 4], buf[off + 5]]);
        if (5..=125).contains(&temp_i16) {
            let warn_c = if (45..=115).contains(&warn_global) {
                Some(f64::from(warn_global))
            } else if (45..=115).contains(&over_thresh) {
                Some(f64::from(over_thresh))
            } else {
                None
            };
            let crit_c = (50..=125)
                .contains(&crit_global)
                .then_some(f64::from(crit_global));
            let label = if info_count == 1 || s == 0 {
                "Composite Temperature".to_owned()
            } else {
                format!("Temperature #{s}")
            };
            out.push(NativeDriveTemp {
                id: format!("native/storage/{idx}/temp/{s}"),
                name: label,
                hardware: model.to_owned(),
                value_c: f64::from(temp_i16),
                warn_c,
                crit_c,
            });
        }
    }
    out
}

fn parse_nvme_health_log_temps(log: &[u8], idx: u32, model: &str) -> Vec<NativeDriveTemp> {
    if log.len() < 4 {
        return Vec::new();
    }
    let mut out = Vec::new();
    // NVMe SMART / Health Log Page 0x02: bytes 1..=2 hold Composite Temperature in Kelvin
    let kelvin = u16::from_le_bytes([log[1], log[2]]);
    if (278..=398).contains(&kelvin) {
        let c = f64::from(i32::from(kelvin) - 273);
        out.push(NativeDriveTemp {
            id: format!("native/storage/{idx}/temp/0"),
            name: "Composite Temperature".into(),
            hardware: model.to_owned(),
            value_c: c,
            warn_c: None,
            crit_c: None,
        });
    }
    // Optional Temperature Sensor 1..4 at byte offsets 200..208 (each u16 LE Kelvin, 0 = unused)
    if log.len() >= 208 {
        for s in 0..4usize {
            let off = 200 + s * 2;
            let sk = u16::from_le_bytes([log[off], log[off + 1]]);
            if (278..=398).contains(&sk) {
                let c = f64::from(i32::from(sk) - 273);
                if out.iter().all(|e| (e.value_c - c).abs() > 0.5 || s == 0) && out.len() <= s {
                    out.push(NativeDriveTemp {
                        id: format!("native/storage/{idx}/temp/{}", s + 1),
                        name: format!("Temperature Sensor #{}", s + 1),
                        hardware: model.to_owned(),
                        value_c: c,
                        warn_c: None,
                        crit_c: None,
                    });
                }
            }
        }
    }
    out
}

fn parse_ata_smart_temp(sector: &[u8]) -> Option<f64> {
    if sector.len() < 362 {
        return None;
    }
    let mut airflow: Option<f64> = None;
    for i in 0..30usize {
        let off = 2 + i * 12;
        let attr_id = sector[off];
        if attr_id == 0 {
            continue;
        }
        // Standard SATA SMART Temp (0xC2 = 194) or Airflow Temp (0xBE = 190): raw byte 0 is °C
        let raw_lo = sector[off + 5];
        if attr_id == 0xC2 && (5..=120).contains(&raw_lo) {
            return Some(f64::from(raw_lo));
        }
        if attr_id == 0xBE && (5..=115).contains(&raw_lo) && airflow.is_none() {
            airflow = Some(f64::from(raw_lo));
        }
    }
    airflow
}

fn query_storage_temp_property(
    handle: HANDLE,
    prop_id: u32,
    idx: u32,
    model: &str,
) -> Vec<NativeDriveTemp> {
    let query = StoragePropertyQuery {
        property_id: prop_id,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut buf = [0u8; 512];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            std::mem::size_of::<StoragePropertyQuery>() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok != 0 && (returned as usize) >= 40 {
        parse_storage_temp_descriptor(&buf[..returned as usize], idx, model)
    } else {
        Vec::new()
    }
}

fn query_nvme_health_log_temp(
    handle: HANDLE,
    prop_id: u32,
    idx: u32,
    model: &str,
) -> Vec<NativeDriveTemp> {
    // STORAGE_PROPERTY_QUERY (first 8 bytes before AdditionalParameters) + STORAGE_PROTOCOL_SPECIFIC_DATA (40 bytes) + 512 payload
    let mut buf = vec![0u8; 8 + 40 + 512];
    buf[0..4].copy_from_slice(&prop_id.to_le_bytes());
    buf[4..8].copy_from_slice(&PROPERTY_STANDARD_QUERY.to_le_bytes());
    buf[8..12].copy_from_slice(&PROTOCOL_TYPE_NVME.to_le_bytes());
    buf[12..16].copy_from_slice(&NVME_DATA_TYPE_LOG_PAGE.to_le_bytes());
    buf[16..20].copy_from_slice(&2u32.to_le_bytes()); // Log Page 0x02 (SMART / Health Info)
    buf[24..28].copy_from_slice(&40u32.to_le_bytes()); // ProtocolDataOffset from ProtocolSpecificData start
    buf[28..32].copy_from_slice(&512u32.to_le_bytes());

    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < 48 + 4 {
        return Vec::new();
    }
    let data_off_rel = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]) as usize;
    let data_len = u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]) as usize;
    let start = 8usize.saturating_add(data_off_rel);
    let end = start.saturating_add(data_len).min(returned as usize);
    if start < end {
        parse_nvme_health_log_temps(&buf[start..end], idx, model)
    } else {
        Vec::new()
    }
}

fn is_standby_power_mode_result(sector_count: u8) -> bool {
    // ATA CHECK POWER MODE (0xE5): 0x00 = Standby (spun down), 0x40/0x41 = NV Power Idle/Standby.
    matches!(sector_count, 0x00 | 0x01 | 0x40 | 0x41)
}

fn is_ata_drive_sleeping(handle: HANDLE) -> bool {
    let hdr_size = std::mem::size_of::<AtaPassThroughEx>();
    let mut hdr = AtaPassThroughEx {
        length: hdr_size as u16,
        ata_flags: 0,
        path_id: 0,
        target_id: 0,
        lun: 0,
        reserved_as_uchar: 0,
        data_transfer_length: 0,
        time_out_value: 2,
        reserved_as_ulong: 0,
        data_buffer_offset: hdr_size,
        previous_task_file: [0; 8],
        // Pre-seed SectorCount=0xFF so only an active ATA response returning 0x00/0x40/0x41 triggers standby skip.
        current_task_file: [0, 0xFF, 0, 0, 0, 0xA0, 0xE5, 0],
    };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_ATA_PASS_THROUGH,
            (&raw mut hdr).cast(),
            hdr_size as u32,
            (&raw mut hdr).cast(),
            hdr_size as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    ok != 0 && is_standby_power_mode_result(hdr.current_task_file[1])
}

fn query_ata_smart_temp(handle: HANDLE, idx: u32, model: &str) -> Vec<NativeDriveTemp> {
    let hdr_size = std::mem::size_of::<AtaPassThroughEx>();
    let mut buf = vec![0u8; hdr_size + 512];
    let header = AtaPassThroughEx {
        length: hdr_size as u16,
        ata_flags: 0x02, // ATA_FLAGS_DATA_IN
        path_id: 0,
        target_id: 0,
        lun: 0,
        reserved_as_uchar: 0,
        data_transfer_length: 512,
        time_out_value: 4,
        reserved_as_ulong: 0,
        data_buffer_offset: hdr_size,
        previous_task_file: [0; 8],
        // Features=0xD0 (SMART READ DATA), SectorCount=1, LBA_Mid=0x4F, LBA_High=0xC2, Dev=0xA0, Cmd=0xB0
        current_task_file: [0xD0, 1, 0, 0x4F, 0xC2, 0xA0, 0xB0, 0],
    };
    unsafe {
        ptr::copy_nonoverlapping((&raw const header).cast::<u8>(), buf.as_mut_ptr(), hdr_size);
    }
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_ATA_PASS_THROUGH,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok != 0
        && (returned as usize) >= hdr_size + 362
        && let Some(temp_c) = parse_ata_smart_temp(&buf[hdr_size..hdr_size + 512])
    {
        return vec![NativeDriveTemp {
            id: format!("native/storage/{idx}/temp/0"),
            name: "Drive Temperature".into(),
            hardware: model.to_owned(),
            value_c: temp_c,
            warn_c: None,
            crit_c: None,
        }];
    }
    Vec::new()
}

fn read_wmi_storage_temperatures(
    seen_disks: &std::collections::HashSet<u32>,
    out: &mut Vec<NativeDriveTemp>,
) {
    let Ok(conn) = wmi::WMIConnection::with_namespace_path(r"root\Microsoft\Windows\Storage")
    else {
        return;
    };
    let Ok(disks) = conn.exec_query("SELECT Number, FriendlyName, BusType FROM MSFT_Disk") else {
        return;
    };
    for disk_res in disks {
        let Ok(disk_obj) = disk_res else {
            continue;
        };
        let Ok(path) = disk_obj.path() else {
            continue;
        };
        let Ok(disk) = disk_obj.into_desr::<crate::details::Row>() else {
            continue;
        };
        let Some(disk_idx) =
            crate::details::number(&disk, "Number").and_then(|n| u32::try_from(n).ok())
        else {
            continue;
        };
        if seen_disks.contains(&disk_idx) {
            continue;
        }
        let bus = crate::details::number(&disk, "BusType").unwrap_or(0);
        if bus == u64::from(BUS_TYPE_USB) {
            continue;
        }
        let model = crate::details::text(&disk, "FriendlyName")
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("PhysicalDrive{disk_idx}"), str::to_owned);
        let query = format!(
            "ASSOCIATORS OF {{{path}}} WHERE AssocClass = MSFT_DiskToStorageReliabilityCounter"
        );
        for row in crate::details::rows(Some(&conn), &query) {
            if let Some(temp) =
                crate::details::number(&row, "Temperature").filter(|&t| (5..=125).contains(&t))
            {
                let warn_c = crate::details::number(&row, "TemperatureMax")
                    .filter(|&t| (45..=115).contains(&t))
                    .map(|t| t as f64);
                out.push(NativeDriveTemp {
                    id: format!("native/storage/{disk_idx}/temp/0"),
                    name: "Drive Temperature".into(),
                    hardware: model.clone(),
                    value_c: temp as f64,
                    warn_c,
                    crit_c: None,
                });
                break;
            }
        }
    }
}

pub fn read_native_storage_temperatures() -> Vec<NativeDriveTemp> {
    let mut out = Vec::new();
    let mut seen_disks = std::collections::HashSet::new();
    for idx in 0..16u32 {
        let path = crate::native::wide(&format!(r"\\.\PhysicalDrive{idx}"));
        let mut handle = INVALID_HANDLE_VALUE;
        for access in [
            GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS,
            GENERIC_READ_ACCESS,
            0,
        ] {
            let h = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    access,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    ptr::null(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE && !h.is_null() {
                handle = h;
                break;
            }
        }
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            continue;
        }
        let (model, bus_type) = read_drive_descriptor(handle, idx);
        let mut found =
            query_storage_temp_property(handle, STORAGE_DEVICE_TEMPERATURE_PROPERTY, idx, &model);
        if found.is_empty() {
            found = query_storage_temp_property(
                handle,
                STORAGE_ADAPTER_TEMPERATURE_PROPERTY,
                idx,
                &model,
            );
        }
        if found.is_empty() && bus_type == BUS_TYPE_NVME {
            found = query_nvme_health_log_temp(
                handle,
                STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY,
                idx,
                &model,
            );
            if found.is_empty() {
                found = query_nvme_health_log_temp(
                    handle,
                    STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY,
                    idx,
                    &model,
                );
            }
        }
        if found.is_empty()
            && bus_type != BUS_TYPE_NVME
            && bus_type != BUS_TYPE_USB
            && bus_type != 0
            && !is_ata_drive_sleeping(handle)
        {
            found = query_ata_smart_temp(handle, idx, &model);
        }
        unsafe { CloseHandle(handle) };
        if !found.is_empty() {
            seen_disks.insert(idx);
            out.extend(found);
        }
    }
    read_wmi_storage_temperatures(&seen_disks, &mut out);
    out
}

/// Convenience helper for Thermal Lab: builds a ProviderFrame from Pure-Rust CPU sensors.
pub fn cpu_provider_frame(reading: &CpuReading) -> ProviderFrame {
    let mut frame = ProviderFrame::default();
    if let Some(t) = reading.package_temp_c {
        frame.temperatures.push(ProviderTemp {
            id: "native/cpu/0/package".into(),
            name: if reading.sensor_label.is_empty() {
                "CPU Package".into()
            } else {
                reading.sensor_label.clone()
            },
            hardware: reading.hardware.clone(),
            category: "cpu".into(),
            value_c: t,
            min_c: None,
            max_c: None,
        });
    }
    for (idx, (label, val)) in reading.ccd_temps_c.iter().enumerate() {
        frame.temperatures.push(ProviderTemp {
            id: format!("native/cpu/0/ccd/{idx}"),
            name: label.clone(),
            hardware: reading.hardware.clone(),
            category: "cpu".into(),
            value_c: *val,
            min_c: None,
            max_c: None,
        });
    }
    if let Some(w) = reading.package_power_w {
        frame.powers.push(ProviderPower {
            id: "native/cpu/0/power".into(),
            name: "CPU Package".into(),
            hardware: reading.hardware.clone(),
            category: "cpu".into(),
            watts: w,
        });
    }
    frame.detail = format!(
        "Pure-Rust CPU ({}): {} temp(s)",
        reading.hardware,
        frame.temperatures.len()
    );
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_amd_ryzen_smn_temperature_and_offsets() {
        // 52.5°C -> raw = (52.5 / 0.125) << 21 = 420 << 21
        let raw_std = 420u32 << 21;
        assert_eq!(decode_amd_smn_tctl(raw_std, 0.0), Some(52.5));

        // With bit 19 range adjustment (-49°C): (420 + 392) = 812 -> 101.5 - 49.0 = 52.5°C
        let raw_adj = (812u32 << 21) | (1 << 19);
        assert_eq!(decode_amd_smn_tctl(raw_adj, 0.0), Some(52.5));

        assert_eq!(amd_tctl_offset("AMD Ryzen 7 5800X3D"), 0.0);
        assert_eq!(amd_tctl_offset("AMD Ryzen 7 2700X"), 10.0);
        assert_eq!(amd_tctl_offset("AMD Ryzen 7 1800X"), 20.0);
    }

    #[test]
    fn decodes_intel_msr_package_temperature() {
        // TjMax = 100°C in bits 23..16; digital readout = 38°C below TjMax + valid bit 31 => 62°C
        let target = 100u64 << 16;
        let status = (1u64 << 31) | (38u64 << 16);
        assert_eq!(decode_intel_pkg_temp(target, status), Some(62.0));
        assert_eq!(decode_intel_pkg_temp(target, 38u64 << 16), None);
    }

    #[test]
    fn recognizes_gigabyte_secondary_it8792e_chip_id_and_layout() {
        assert_eq!(ite_chip_name(0x8688), Some("ITE IT8688E"));
        assert_eq!(ite_chip_name(0x8733), Some("ITE IT8792E"));
        assert!(is_ite_secondary(0x8733));
        assert!(is_ite_secondary(0x8792));
        assert_eq!(ite_fan_layout(0x8688).len(), 6);
        assert_eq!(ite_fan_layout(0x8733).len(), 3);
    }

    #[test]
    fn decodes_ite_16bit_tachometer_rpm_accurately() {
        assert_eq!(decode_ite_16bit_rpm(0x46, 0x02), 1159);
        assert_eq!(decode_ite_16bit_rpm(0x28, 0x03), 835);
        assert_eq!(decode_ite_16bit_rpm(0x13, 0x03), 857);
        assert_eq!(decode_ite_16bit_rpm(0xFF, 0xFF), 0);
        assert_eq!(decode_ite_16bit_rpm(0x00, 0x00), 0);
        assert_eq!(decode_ite_16bit_rpm(0x3F, 0x00), 0);
    }

    #[test]
    fn parses_nvme_health_log_and_ata_smart_temperatures() {
        let mut nvme_log = vec![0u8; 512];
        let k = (273u16 + 44).to_le_bytes();
        nvme_log[1] = k[0];
        nvme_log[2] = k[1];
        let nvme = parse_nvme_health_log_temps(&nvme_log, 3, "Sabrent Rocket 4.0");
        assert_eq!(nvme.len(), 1);
        assert_eq!(nvme[0].value_c, 44.0);
        assert_eq!(nvme[0].hardware, "Sabrent Rocket 4.0");

        let mut ata_sector = vec![0u8; 512];
        ata_sector[2] = 0xC2; // SMART Attr 194 Temperature
        ata_sector[2 + 5] = 37;
        assert_eq!(parse_ata_smart_temp(&ata_sector), Some(37.0));
    }

    #[test]
    fn identifies_laptop_chassis_codes_for_superio_safety() {
        assert!(is_laptop_chassis_type(9)); // Laptop
        assert!(is_laptop_chassis_type(10)); // Notebook
        assert!(is_laptop_chassis_type(31)); // Convertible
        assert!(!is_laptop_chassis_type(3)); // Desktop
        assert!(!is_laptop_chassis_type(7)); // Tower
        assert!(is_standby_power_mode_result(0x00));
        assert!(is_standby_power_mode_result(0x40));
        assert!(!is_standby_power_mode_result(0xFF));
    }
}
