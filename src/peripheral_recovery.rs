use crate::{
    details::{number, rows, text},
    devices::{self, ComApartment},
    native,
    system_controls::Service,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use windows_sys::Win32::System::Services::{
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STOP,
};
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_READ},
};
use wmi::WMIConnection;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PRINTER_CONTROL_PURGE: u32 = 3;
const JOB_CONTROL_DELETE: u32 = 5;

#[link(name = "winspool")]
unsafe extern "system" {
    fn OpenPrinterW(
        p_printer_name: *const u16,
        ph_printer: *mut *mut core::ffi::c_void,
        p_default: *const core::ffi::c_void,
    ) -> i32;
    fn ClosePrinter(h_printer: *mut core::ffi::c_void) -> i32;
    fn SetPrinterW(
        h_printer: *mut core::ffi::c_void,
        level: u32,
        p_printer: *const u8,
        command: u32,
    ) -> i32;
    fn SetJobW(
        h_printer: *mut core::ffi::c_void,
        job_id: u32,
        level: u32,
        p_job: *const u8,
        command: u32,
    ) -> i32;
}

struct PrinterHandle(*mut core::ffi::c_void);

impl Drop for PrinterHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = ClosePrinter(self.0);
            }
        }
    }
}

impl PrinterHandle {
    fn open(name: &str) -> Result<Self, String> {
        let mut handle: *mut core::ffi::c_void = ptr::null_mut();
        let wide_name = native::wide(name);
        let ok = unsafe { OpenPrinterW(wide_name.as_ptr(), &mut handle, ptr::null()) };
        if ok == 0 || handle.is_null() {
            return Err(format!(
                "Could not open printer '{name}': {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }

    fn purge(&self) -> Result<(), String> {
        let ok = unsafe { SetPrinterW(self.0, 0, ptr::null(), PRINTER_CONTROL_PURGE) };
        if ok == 0 {
            return Err(format!(
                "Failed to purge printer queue: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn delete_job(&self, job_id: u32) -> Result<(), String> {
        let ok = unsafe { SetJobW(self.0, job_id, 0, ptr::null(), JOB_CONTROL_DELETE) };
        if ok == 0 {
            return Err(format!(
                "Failed to cancel print job #{job_id}: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryServiceState {
    pub service_name: String,
    pub display_name: String,
    pub running: bool,
    pub start_type: String,
    pub status_text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSinkItem {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrinterInfo {
    pub name: String,
    pub driver_name: String,
    pub port_name: String,
    pub status_text: String,
    pub is_default: bool,
    pub offline: bool,
    pub job_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintJobInfo {
    pub job_id: u32,
    pub printer_name: String,
    pub document: String,
    pub owner: String,
    pub status: String,
    pub pages: u32,
    pub size_kb: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralRecoverySnapshot {
    pub is_admin: bool,
    pub services: Vec<RecoveryServiceState>,
    pub audio_sinks: Vec<AudioSinkItem>,
    pub printers: Vec<PrinterInfo>,
    pub print_jobs: Vec<PrintJobInfo>,
    pub spool_stuck_files: usize,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PeripheralRecoveryAction {
    SetDefaultAudio { endpoint_id: String },
    RestartAudioStack,
    RestartBluetoothStack,
    RestartSpooler { clear_stuck_files: bool },
    CancelPrintJob { printer_name: String, job_id: u32 },
    PurgePrinterQueue { printer_name: String },
    RescanPnpHardware,
}

pub fn is_spool_queue_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("spl") || ext.eq_ignore_ascii_case("shd"))
}

pub fn map_printer_status(work_offline: bool, status_code: Option<u64>) -> (bool, String) {
    if work_offline {
        return (true, "Offline".into());
    }
    match status_code.unwrap_or(0) {
        0 | 3 => (false, "Ready".into()),
        4 => (false, "Printing".into()),
        5 => (false, "Warmup".into()),
        6 => (true, "Stopped".into()),
        7 => (true, "Offline".into()),
        _ => (false, "Online".into()),
    }
}

fn spool_dir() -> Option<PathBuf> {
    std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("System32").join("spool").join("PRINTERS"))
}

fn count_stuck_spool_files() -> usize {
    let Some(dir) = spool_dir() else {
        return 0;
    };
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| e.path().is_file() && is_spool_queue_file(&e.path()))
        .count()
}

fn service_start_label(name: &str) -> String {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let path = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
    let start: Option<u32> = hklm
        .open_subkey_with_flags(path, KEY_READ)
        .ok()
        .and_then(|k| k.get_value("Start").ok());
    match start {
        Some(2) => "Automatic".into(),
        Some(3) => "Manual".into(),
        Some(4) => "Disabled".into(),
        _ => "Unknown".into(),
    }
}

fn inspect_service(service_name: &str, display_name: &str) -> RecoveryServiceState {
    let start_type = service_start_label(service_name);
    let running = Service::manager()
        .and_then(|mgr| mgr.open(service_name, SERVICE_QUERY_STATUS))
        .and_then(|svc| svc.status())
        .is_ok_and(|st| st == SERVICE_RUNNING);
    RecoveryServiceState {
        service_name: service_name.to_owned(),
        display_name: display_name.to_owned(),
        running,
        start_type,
        status_text: if running {
            "Running".into()
        } else {
            "Stopped".into()
        },
    }
}

fn restart_service_list(names: &[&str]) -> Result<(), String> {
    if !native::elevated() {
        return Err("Restart CoreWatch as Administrator to restart Windows services.".into());
    }
    let mgr = Service::manager()?;
    for name in names.iter().rev() {
        if let Ok(svc) = mgr.open(name, SERVICE_STOP | SERVICE_QUERY_STATUS) {
            let _ = svc.stop();
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
    for name in names {
        let svc = mgr.open(name, SERVICE_START | SERVICE_QUERY_STATUS)?;
        svc.start()?;
    }
    Ok(())
}

pub fn snapshot() -> PeripheralRecoverySnapshot {
    let _com = ComApartment::enter();
    let is_admin = native::elevated();

    let services = vec![
        inspect_service("Spooler", "Print Spooler"),
        inspect_service("Audiosrv", "Windows Audio"),
        inspect_service("AudioEndpointBuilder", "Audio Endpoint Builder"),
        inspect_service("bthserv", "Bluetooth Support"),
    ];

    let audio_sinks = devices::audio_devices()
        .map(|list| {
            list.outputs
                .into_iter()
                .map(|o| AudioSinkItem {
                    id: o.id,
                    name: o.name,
                    is_default: o.default,
                })
                .collect()
        })
        .unwrap_or_default();

    let cimv2 = WMIConnection::new().ok();
    let raw_jobs = rows(
        cimv2.as_ref(),
        "SELECT Name, JobId, Document, Owner, JobStatus, TotalPages, Size FROM Win32_PrintJob",
    );
    let mut jobs_by_printer: HashMap<String, usize> = HashMap::new();
    let mut print_jobs = Vec::new();
    for r in raw_jobs {
        let full_name = text(&r, "Name").unwrap_or_default();
        let printer_name = full_name
            .split(',')
            .next()
            .unwrap_or(full_name)
            .trim()
            .to_owned();
        let job_id = number(&r, "JobId").unwrap_or(0) as u32;
        if job_id == 0 || printer_name.is_empty() {
            continue;
        }
        *jobs_by_printer.entry(printer_name.clone()).or_insert(0) += 1;
        print_jobs.push(PrintJobInfo {
            job_id,
            printer_name,
            document: text(&r, "Document").unwrap_or("Untitled document").to_owned(),
            owner: text(&r, "Owner").unwrap_or("—").to_owned(),
            status: text(&r, "JobStatus").unwrap_or("Queued").to_owned(),
            pages: number(&r, "TotalPages").unwrap_or(0) as u32,
            size_kb: number(&r, "Size").unwrap_or(0) / 1024,
        });
    }

    let raw_printers = rows(
        cimv2.as_ref(),
        "SELECT Name, DriverName, PortName, Default, WorkOffline, PrinterStatus FROM Win32_Printer",
    );
    let mut printers = Vec::new();
    for r in raw_printers {
        let Some(name) = text(&r, "Name") else {
            continue;
        };
        let is_default = matches!(r.get("Default"), Some(wmi::Variant::Bool(true)));
        let work_offline = matches!(r.get("WorkOffline"), Some(wmi::Variant::Bool(true)));
        let (offline, status_text) = map_printer_status(work_offline, number(&r, "PrinterStatus"));
        let job_count = jobs_by_printer.get(name).copied().unwrap_or(0);
        printers.push(PrinterInfo {
            name: name.to_owned(),
            driver_name: text(&r, "DriverName").unwrap_or("—").to_owned(),
            port_name: text(&r, "PortName").unwrap_or("—").to_owned(),
            status_text,
            is_default,
            offline,
            job_count,
        });
    }
    printers.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));

    PeripheralRecoverySnapshot {
        is_admin,
        services,
        audio_sinks,
        printers,
        print_jobs,
        spool_stuck_files: count_stuck_spool_files(),
    }
}

pub fn execute(action: PeripheralRecoveryAction) -> Result<String, String> {
    match action {
        PeripheralRecoveryAction::SetDefaultAudio { endpoint_id } => {
            devices::set_default_audio_output(&endpoint_id)?;
            Ok("Switched Windows default audio output device.".into())
        }
        PeripheralRecoveryAction::RestartAudioStack => {
            restart_service_list(&["AudioEndpointBuilder", "Audiosrv"])?;
            Ok("Restarted Audio Endpoint Builder and Windows Audio services.".into())
        }
        PeripheralRecoveryAction::RestartBluetoothStack => {
            restart_service_list(&["bthserv"])?;
            Ok("Restarted Windows Bluetooth Support Service (bthserv).".into())
        }
        PeripheralRecoveryAction::RestartSpooler { clear_stuck_files } => {
            if !native::elevated() {
                return Err("Restart CoreWatch as Administrator to manage Print Spooler.".into());
            }
            let mgr = Service::manager()?;
            if let Ok(svc) = mgr.open("Spooler", SERVICE_STOP | SERVICE_QUERY_STATUS) {
                let _ = svc.stop();
            }
            std::thread::sleep(std::time::Duration::from_millis(700));
            let mut removed = 0usize;
            if clear_stuck_files
                && let Some(dir) = spool_dir()
                && let Ok(rd) = fs::read_dir(dir)
            {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if path.is_file() && is_spool_queue_file(&path) && fs::remove_file(&path).is_ok()
                    {
                        removed += 1;
                    }
                }
            }
            let svc = mgr.open("Spooler", SERVICE_START | SERVICE_QUERY_STATUS)?;
            svc.start()?;
            if clear_stuck_files {
                Ok(format!(
                    "Cleared {removed} stuck spool file(s) and restarted Print Spooler."
                ))
            } else {
                Ok("Restarted Print Spooler service.".into())
            }
        }
        PeripheralRecoveryAction::CancelPrintJob {
            printer_name,
            job_id,
        } => {
            let handle = PrinterHandle::open(&printer_name)?;
            handle.delete_job(job_id)?;
            Ok(format!("Cancelled print job #{job_id} on '{printer_name}'."))
        }
        PeripheralRecoveryAction::PurgePrinterQueue { printer_name } => {
            let handle = PrinterHandle::open(&printer_name)?;
            handle.purge()?;
            Ok(format!("Purged all queued jobs on '{printer_name}'."))
        }
        PeripheralRecoveryAction::RescanPnpHardware => {
            if !native::elevated() {
                return Err("Restart CoreWatch as Administrator to rescan PnP hardware.".into());
            }
            let out = Command::new("pnputil.exe")
                .args(["/scan-devices"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed to run pnputil: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                return Err(format!(
                    "Hardware rescan failed: {}",
                    if !err.is_empty() { err } else { stdout }
                ));
            }
            Ok("Triggered Windows Plug and Play hardware rescan.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_spool_file_extensions() {
        assert!(is_spool_queue_file(Path::new("FP00001.SPL")));
        assert!(is_spool_queue_file(Path::new("00002.shd")));
        assert!(!is_spool_queue_file(Path::new("notes.txt")));
        assert!(!is_spool_queue_file(Path::new("spool.dll")));
    }

    #[test]
    fn maps_printer_state_flags_cleanly() {
        assert_eq!(map_printer_status(true, Some(3)), (true, "Offline".into()));
        assert_eq!(map_printer_status(false, Some(3)), (false, "Ready".into()));
        assert_eq!(map_printer_status(false, Some(4)), (false, "Printing".into()));
        assert_eq!(map_printer_status(false, Some(7)), (true, "Offline".into()));
    }
}
