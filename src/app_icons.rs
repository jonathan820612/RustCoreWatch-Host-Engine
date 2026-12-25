//! Native Win32 Program Icon Extractor & Cached Tauri Protocol (`corewatch-icon`)
//!
//! Extracts real Windows shell icons (`SHGetFileInfoW`) from `.exe` / `.lnk` / `.ico` files
//! into a compact 32-bit alpha `.ico` byte buffer with zero external crates and zero GDI leaks.

use std::{
    collections::HashMap,
    ffi::c_void,
    path::Path,
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub const ICON_SCHEME: &str = "corewatch-icon";
const CACHE_LIMIT_NORMAL: usize = 128;
const CACHE_LIMIT_LOW_MEM: usize = 64;

static LOW_MEMORY: AtomicBool = AtomicBool::new(false);

pub fn set_low_memory(enabled: bool) {
    LOW_MEMORY.store(enabled, Ordering::Release);
    if enabled {
        clear_cache();
    }
}

fn cache_limit() -> usize {
    if LOW_MEMORY.load(Ordering::Acquire) {
        CACHE_LIMIT_LOW_MEM
    } else {
        CACHE_LIMIT_NORMAL
    }
}

/// Evicts cached extracted shell icons (called on tray minimize or Low-Memory reconfiguration).
pub fn clear_cache() {
    if let Some(cache) = ICON_CACHE.get()
        && let Ok(mut guard) = cache.lock()
    {
        guard.clear();
        guard.shrink_to_fit();
    }
}

#[repr(C)]
struct ShFileInfoW {
    hicon: *mut c_void,
    i_icon: i32,
    dw_attributes: u32,
    sz_display_name: [u16; 260],
    sz_type_name: [u16; 80],
}

#[repr(C)]
struct IconInfo {
    f_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    hbm_mask: *mut c_void,
    hbm_color: *mut c_void,
}

#[repr(C)]
struct Bitmap {
    bm_type: i32,
    bm_width: i32,
    bm_height: i32,
    bm_width_bytes: i32,
    bm_planes: u16,
    bm_bits_pixel: u16,
    bm_bits: *mut c_void,
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

const SHGFI_ICON: u32 = 0x0000_0100;
const SHGFI_SMALLICON: u32 = 0x0000_0001;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;

#[link(name = "shell32")]
unsafe extern "system" {
    fn ExtractIconExW(
        lpsz_file: *const u16,
        n_icon_index: i32,
        phicon_large: *mut *mut c_void,
        phicon_small: *mut *mut c_void,
        n_icons: u32,
    ) -> u32;
    fn SHGetFileInfoW(
        psz_path: *const u16,
        dw_file_attributes: u32,
        psfi: *mut ShFileInfoW,
        cb_file_info: u32,
        u_flags: u32,
    ) -> usize;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
    fn CoUninitialize();
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetIconInfo(hicon: *mut c_void, piconinfo: *mut IconInfo) -> i32;
    fn DestroyIcon(hicon: *mut c_void) -> i32;
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetObjectW(h: *mut c_void, c: i32, pv: *mut c_void) -> i32;
    fn GetDIBits(
        hdc: *mut c_void,
        hbm: *mut c_void,
        start: u32,
        c_lines: u32,
        lpv_bits: *mut c_void,
        lpbmi: *mut BitmapInfoHeader,
        usage: u32,
    ) -> i32;
    fn DeleteObject(ho: *mut c_void) -> i32;
}

static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = OnceLock::new();

pub fn extract_icon_ico(path: &Path) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    let wide = crate::native::wide(&path.to_string_lossy());
    unsafe {
        // Fast, zero-COM PE resource extraction first (avoids Windows Shell / DCOM / AV hooks on .exe files)
        let mut hicon: *mut c_void = ptr::null_mut();
        let is_exe_or_dll = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("dll"));
        if is_exe_or_dll {
            let mut small: *mut c_void = ptr::null_mut();
            if ExtractIconExW(wide.as_ptr(), 0, ptr::null_mut(), &mut small, 1) > 0
                && !small.is_null()
            {
                hicon = small;
            }
        }
        // Fallback to SHGetFileInfoW (for .lnk shortcuts or .ico) with proper STA COM initialization
        if hicon.is_null() {
            const COINIT_APARTMENTTHREADED: u32 = 0x2;
            let com_hr = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let mut sfi = ShFileInfoW {
                hicon: ptr::null_mut(),
                i_icon: 0,
                dw_attributes: 0,
                sz_display_name: [0; 260],
                sz_type_name: [0; 80],
            };
            let res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut sfi,
                std::mem::size_of::<ShFileInfoW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON,
            );
            if com_hr == 0 || com_hr == 1 {
                CoUninitialize();
            }
            if res == 0 || sfi.hicon.is_null() {
                return None;
            }
            hicon = sfi.hicon;
        }

        let mut ii = IconInfo {
            f_icon: 0,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask: ptr::null_mut(),
            hbm_color: ptr::null_mut(),
        };
        if GetIconInfo(hicon, &mut ii) == 0 {
            DestroyIcon(hicon);
            return None;
        }

        let ico_bytes = (|| -> Option<Vec<u8>> {
            if ii.hbm_color.is_null() {
                return None;
            }
            let mut bm = Bitmap {
                bm_type: 0,
                bm_width: 0,
                bm_height: 0,
                bm_width_bytes: 0,
                bm_planes: 0,
                bm_bits_pixel: 0,
                bm_bits: ptr::null_mut(),
            };
            if GetObjectW(
                ii.hbm_color,
                std::mem::size_of::<Bitmap>() as i32,
                (&raw mut bm).cast(),
            ) == 0
            {
                return None;
            }
            let w = bm.bm_width.clamp(1, 64) as u32;
            let h = bm.bm_height.clamp(1, 64) as u32;

            let hdc = GetDC(ptr::null_mut());
            if hdc.is_null() {
                return None;
            }

            let mut bmi = BitmapInfoHeader {
                bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: w as i32,
                bi_height: h as i32, // bottom-up DIB (required by ICO format)
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: w * h * 4,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            };
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(
                hdc,
                ii.hbm_color,
                0,
                h,
                pixels.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(ptr::null_mut(), hdc);
            if got == 0 {
                return None;
            }

            // If all alpha bytes are 0 (legacy non-alpha icon), force opaque alpha
            if pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
                for px in pixels.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
            }

            let and_row_bytes = (w.div_ceil(32)) * 4;
            let and_mask = vec![0u8; (and_row_bytes * h) as usize];
            let dib_size = 40u32 + pixels.len() as u32 + and_mask.len() as u32;

            let mut out = Vec::with_capacity(22 + dib_size as usize);
            // ICONDIR (6 bytes)
            out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
            // ICONDIRENTRY (16 bytes)
            out.push(if w >= 256 { 0 } else { w as u8 });
            out.push(if h >= 256 { 0 } else { h as u8 });
            out.push(0); // color count
            out.push(0); // reserved
            out.extend_from_slice(&1u16.to_le_bytes()); // planes
            out.extend_from_slice(&32u16.to_le_bytes()); // bpp
            out.extend_from_slice(&dib_size.to_le_bytes());
            out.extend_from_slice(&22u32.to_le_bytes()); // offset to DIB

            // BITMAPINFOHEADER (40 bytes) with biHeight = 2 * h per ICO spec
            out.extend_from_slice(&40u32.to_le_bytes());
            out.extend_from_slice(&(w as i32).to_le_bytes());
            out.extend_from_slice(&((h * 2) as i32).to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
            out.extend_from_slice(&((pixels.len() + and_mask.len()) as u32).to_le_bytes());
            out.extend_from_slice(&0i32.to_le_bytes());
            out.extend_from_slice(&0i32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());

            out.extend_from_slice(&pixels);
            out.extend_from_slice(&and_mask);
            Some(out)
        })();

        if !ii.hbm_color.is_null() {
            DeleteObject(ii.hbm_color);
        }
        if !ii.hbm_mask.is_null() {
            DeleteObject(ii.hbm_mask);
        }
        DestroyIcon(hicon);
        ico_bytes
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(val) = u8::from_str_radix(hex, 16)
            {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn serve_icon(request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let query = request.uri().query().unwrap_or("");
    let raw_path = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("path="))
        .map(percent_decode)
        .unwrap_or_default();
    let key = raw_path.trim().to_ascii_lowercase();
    if key.is_empty() {
        return tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap();
    }

    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return match cached {
            Some(bytes) => tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", "image/x-icon")
                .header("Cache-Control", "no-store")
                .body(bytes.clone())
                .unwrap(),
            None => tauri::http::Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap(),
        };
    }

    let extracted = extract_icon_ico(Path::new(raw_path.trim()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= cache_limit() {
            guard.clear();
        }
        guard.insert(key, extracted.clone());
    }

    match extracted {
        Some(bytes) => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", "image/x-icon")
            .header("Cache-Control", "no-store")
            .body(bytes)
            .unwrap(),
        None => tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_valid_ico_from_windows_executable() {
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        if notepad.is_file() {
            let ico = extract_icon_ico(notepad).expect("notepad.exe icon");
            assert!(ico.len() > 64);
            assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
        }
    }

    #[test]
    fn low_memory_mode_tightens_icon_cache_limit() {
        let prev = LOW_MEMORY.load(Ordering::Acquire);
        set_low_memory(false);
        assert_eq!(cache_limit(), CACHE_LIMIT_NORMAL);
        set_low_memory(true);
        assert_eq!(cache_limit(), CACHE_LIMIT_LOW_MEM);
        set_low_memory(prev);
    }
}
