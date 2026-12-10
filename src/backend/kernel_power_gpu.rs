use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::backend::registry_tweaks::GpuVendorKind;
#[cfg(target_os = "windows")]
use crate::backend::config::resolve_system32_binary;
#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;

pub const ULTIMATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
pub const HIGH_PERF_GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

pub const DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
pub const CPMINCORES: &str = "0cc5b647-c1df-4637-891a-dec35c318583";
pub const PROCTHROTTLEMIN: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";
pub const PROCTHROTTLEMAX: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";

/// (name, sub_guid, setting_guid, gaming_val)
pub const POWER_LATENCY_SETTINGS: &[(&str, &str, &str, u32)] = &[
    (
        "USB Selective Suspend",
        "2a737441-1930-4402-8d77-b2bebba308a3",
        "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
        0,
    ),
    (
        "USB 3 Link Power Mgmt",
        "2a737441-1930-4402-8d77-b2bebba308a3",
        "d4e98f31-5ffe-4ce1-be31-1b38b384c009",
        0,
    ),
    (
        "NVMe Primary Idle Timeout",
        "0012ee47-9041-4b5d-9b77-535fba8b1442",
        "d639518a-e56d-4345-8af2-b9f32fb26109",
        0,
    ),
    (
        "NVMe Secondary Idle Timeout",
        "0012ee47-9041-4b5d-9b77-535fba8b1442",
        "d3d55efd-c1ff-424e-9dc3-441be7833010",
        0,
    ),
    (
        "Processor EPP",
        "54533251-82be-4824-96c1-47b60b740d00",
        "36687f9e-e3a5-4dbf-b1dc-15eb381c6863",
        0,
    ),
    (
        "Processor Throttle Max",
        "54533251-82be-4824-96c1-47b60b740d00",
        "bc5038f7-23e0-4960-96da-33abaf5935ec",
        100,
    ),
    (
        "Processor Idle Demote",
        "54533251-82be-4824-96c1-47b60b740d00",
        "4b92d758-5a24-4851-a470-815d78aee119",
        100,
    ),
    (
        "Processor Idle Promote",
        "54533251-82be-4824-96c1-47b60b740d00",
        "7b224883-b3cc-4d79-819f-8374152cbe7c",
        100,
    ),
    (
        "PCIe Link State Power Mgmt",
        "501a4d13-42af-4429-9fd1-a8218c268e20",
        "ee12f906-d277-404b-b6da-e5fa1a576df5",
        0,
    ),
];
// ---------------------------------------------------------------------------
// active_state.json compatible snapshot structs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MultimediaSnapshot {
    #[serde(rename = "SystemProfile", default)]
    pub system_profile: BTreeMap<String, Option<u32>>,
    #[serde(rename = "GamesTask", default)]
    pub games_task: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NtfsSnapshot {
    #[serde(rename = "NtfsDisableLastAccessUpdate")]
    pub ntfs_disable_last_access_update: Option<u32>,
    #[serde(rename = "NtfsDisable8dot3NameCreation")]
    pub ntfs_disable_8dot3_name_creation: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KernelDpcSnapshot {
    #[serde(rename = "DisablePagingExecutive")]
    pub disable_paging_executive: Option<u32>,
    #[serde(rename = "ThreadDpcEnable")]
    pub thread_dpc_enable: Option<u32>,
    #[serde(rename = "Win32PrioritySeparation")]
    pub win32_priority_separation: Option<u32>,
    #[serde(rename = "PowerThrottlingOff")]
    pub power_throttling_off: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputBufferSnapshot {
    #[serde(rename = "MouseDataQueueSize")]
    pub mouse_data_queue_size: Option<u32>,
    #[serde(rename = "KeyboardDataQueueSize")]
    pub keyboard_data_queue_size: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BcdeditSnapshot {
    #[serde(rename = "DynamicTick")]
    pub dynamic_tick: Option<String>,
    #[serde(rename = "TscSyncPolicy")]
    pub tsc_sync_policy: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuMsiSnapshot {
    #[serde(rename = "PNPDeviceID")]
    pub pnp_device_id: String,
    #[serde(rename = "DeviceName")]
    pub device_name: String,
    #[serde(rename = "Vendor")]
    pub vendor: String,
    #[serde(rename = "BasePath")]
    pub base_path: String,
    #[serde(rename = "MSISupported")]
    pub msi_supported: Option<u32>,
    #[serde(rename = "DevicePriority")]
    pub device_priority: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmdUlpsEntry {
    #[serde(rename = "SubKeyName")]
    pub sub_key_name: String,
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "DriverDesc")]
    pub driver_desc: Option<String>,
    #[serde(rename = "EnableUlps")]
    pub enable_ulps: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PowerLatencySettingEntry {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Sub")]
    pub sub: String,
    #[serde(rename = "Setting")]
    pub setting: String,
    #[serde(rename = "Original")]
    pub original: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PowerLatencySnapshot {
    #[serde(rename = "SchemeGuid")]
    pub scheme_guid: String,
    #[serde(rename = "Settings")]
    pub settings: Vec<PowerLatencySettingEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KernelPowerGpuBundle {
    #[serde(default)]
    pub power_scheme: Option<String>,
    #[serde(default)]
    pub core_parking_min: Option<u32>,
    #[serde(default)]
    pub proc_throttle_min: Option<u32>,
    #[serde(default)]
    pub power_latency: Option<PowerLatencySnapshot>,
    #[serde(default)]
    pub multimedia: MultimediaSnapshot,
    #[serde(default)]
    pub ntfs: NtfsSnapshot,
    #[serde(default)]
    pub kernel_dpc: KernelDpcSnapshot,
    #[serde(default)]
    pub input_buffer: InputBufferSnapshot,
    #[serde(default)]
    pub bcdedit: BcdeditSnapshot,
    #[serde(default)]
    pub hags: HagsSnapshot,
    #[serde(default)]
    pub gpu_msi: Option<GpuMsiSnapshot>,
    #[serde(default)]
    pub amd_ulps: Vec<AmdUlpsEntry>,
}

// ---------------------------------------------------------------------------
// Pure, testable helpers
// ---------------------------------------------------------------------------

fn is_hex_digit(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn try_guid_at(bytes: &[u8], start: usize) -> Option<String> {
    // Reject matches embedded in longer hex words.
    if start > 0 && is_hex_digit(bytes[start - 1]) {
        return None;
    }
    let end = start.checked_add(36)?;
    if end > bytes.len() || (end < bytes.len() && is_hex_digit(bytes[end])) {
        return None;
    }
    // Layout: 8-4-4-4-12 hex digits separated by '-'.
    let mut pos = start;
    for (idx, group) in [8usize, 4, 4, 4, 12].iter().enumerate() {
        for _ in 0..*group {
            if pos >= end || !is_hex_digit(bytes[pos]) {
                return None;
            }
            pos += 1;
        }
        // A '-' separator follows every group except the last one.
        if idx < 4 {
            if pos >= end || bytes[pos] != b'-' {
                return None;
            }
            pos += 1;
        }
    }
    let raw = std::str::from_utf8(&bytes[start..end]).ok()?;
    Some(raw.to_ascii_lowercase())
}

/// Extract the first lowercase `8-4-4-4-12` GUID found in `powercfg` output.
pub fn extract_first_guid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if let Some(guid) = try_guid_at(bytes, i) {
            return Some(guid);
        }
    }
    None
}

/// Detect whether the active scheme is already a high-performance scheme.
pub fn is_already_high_perf_scheme(guid: Option<&str>, raw_line: &str) -> bool {
    if let Some(g) = guid {
        let g = g.trim().to_ascii_lowercase();
        if g == ULTIMATE_GUID || g == HIGH_PERF_GUID {
            return true;
        }
    }
    const NEEDLES: &[&str] = &[
        "ultimate",
        "high performance",
        "bitsum",
        "revision",
        "atlas",
        "revi",
        "ultra",
        "gaming",
        "максимальная",
        "высокая производительность",
    ];
    let lower = raw_line.to_lowercase();
    NEEDLES.iter().any(|n| lower.contains(n))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HagsSnapshot {
    #[serde(rename = "HwSchMode", default)]
    pub hw_sch_mode: Option<u32>,
}
/// Parse `bcdedit` output for the dynamic tick / TSC sync policy values.
pub fn parse_bcdedit_timers(output: &str) -> BcdeditSnapshot {
    let mut snap = BcdeditSnapshot::default();
    for line in output.lines() {
        let lower = line.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("disabledynamictick") {
            let val = rest.trim().to_string();
            if !val.is_empty() {
                snap.dynamic_tick = Some(val);
            }
        } else if let Some(rest) = lower.strip_prefix("tscsyncpolicy") {
            let val = rest.trim().to_string();
            if !val.is_empty() {
                snap.tsc_sync_policy = Some(val);
            }
        }
    }
    snap
}

/// CRITICAL RYZEN/QPC GUARD: never re-inflict harmful timer settings from an
/// old poisoned snapshot. Returns the safe values to re-apply (or `None` when
/// the caller must run `bcdedit /deletevalue <name>` instead).
pub fn sanitize_bcdedit_restore(snap: &BcdeditSnapshot) -> (Option<&'static str>, Option<&'static str>) {
    let dynamic_tick = match snap.dynamic_tick.as_deref() {
        Some(v) if v.trim().eq_ignore_ascii_case("no") => Some("no"),
        _ => None,
    };
    let tsc_sync_policy = match snap.tsc_sync_policy.as_deref() {
        Some(v) if v.trim().eq_ignore_ascii_case("default") => Some("Default"),
        Some(v) if v.trim().eq_ignore_ascii_case("legacy") => Some("Legacy"),
        _ => None,
    };
    (dynamic_tick, tsc_sync_policy)
}

/// CRITICAL AMD RDNA2/CS2 STUTTER GUARD: on AMD GPUs never force HAGS to `2`.
/// A stale forced `2` is actively turned back to `1`; otherwise leave it alone.
pub fn compute_hags_target_dword(vendor: GpuVendorKind, current_hw_sch_mode: Option<u32>) -> Option<u32> {
    match vendor {
        GpuVendorKind::Amd => {
            if current_hw_sch_mode == Some(2) {
                Some(1)
            } else {
                None
            }
        }
        GpuVendorKind::Nvidia => Some(2),
        GpuVendorKind::Intel | GpuVendorKind::Unknown => None,
    }
}

/// Never restore a poisoned HAGS value (`2`) on AMD GPUs — fall back to `1`.
pub fn sanitize_hags_restore_dword(vendor: GpuVendorKind, snap_hw_sch_mode: Option<u32>) -> Option<u32> {
    if vendor == GpuVendorKind::Amd && snap_hw_sch_mode == Some(2) {
        return Some(1);
    }
    snap_hw_sch_mode
}
// ---------------------------------------------------------------------------
// Native Windows implementation (advapi32 + powercfg.exe / bcdedit.exe)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_WRITE: u32 = 0x0002_0006;
    const KEY_WOW64_64KEY: u32 = 0x0000_0100;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;
    const ERROR_SUCCESS: i32 = 0;

    const POWER_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
    const POWER_SETTINGS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings";
    const SYSTEM_PROFILE_ROOT: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const FILESYSTEM_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\FileSystem";
    const MEM_MGMT_ROOT: &str =
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    const PRIORITY_CONTROL_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
    const CONTROL_POWER_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power";
    const GRAPHICS_DRIVERS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    const PCI_ENUM_ROOT: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
    const CLASS_GUID_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Class";
    const MSI_REL_SUFFIX: &str =
        r"Device Parameters\Interrupt Management\MessageSignaledInterruptProperties";

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
        ) -> i32;
        fn RegCreateKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            Reserved: u32,
            lpClass: *const u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const std::ffi::c_void,
            phkResult: *mut usize,
            lpdwDisposition: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            hKey: usize,
            lpValueName: *const u16,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            hKey: usize,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        fn RegDeleteValueW(hKey: usize, lpValueName: *const u16) -> i32;
        fn RegEnumKeyExW(
            hKey: usize,
            dwIndex: u32,
            lpName: *mut u16,
            lpcchName: *mut u32,
            lpReserved: *const u32,
            lpClass: *mut u16,
            lpcchClass: *mut u32,
            lpftLastWriteTime: *mut std::ffi::c_void,
        ) -> i32;
        fn RegCloseKey(hKey: usize) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_key(path: &str, write: bool) -> Option<usize> {
        let wide = to_wide(path);
        let sam = (if write { KEY_WRITE } else { KEY_READ }) | KEY_WOW64_64KEY;
        let mut hkey: usize = 0;
        let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide.as_ptr(), 0, sam, &mut hkey) };
        if status == ERROR_SUCCESS {
            Some(hkey)
        } else {
            None
        }
    }

    fn open_key_writable(path: &str) -> Option<usize> {
        let wide = to_wide(path);
        let mut hkey: usize = 0;
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                wide.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_SUCCESS {
            Some(hkey)
        } else {
            None
        }
    }

    fn read_dword(path: &str, name: &str) -> Option<u32> {
        let hkey = open_key(path, false)?;
        let wname = to_wide(name);
        let result = unsafe {
            let mut data_type = 0u32;
            let mut size = 0u32;
            let status = RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                std::ptr::null_mut(),
                &mut size,
            );
            if status != ERROR_SUCCESS {
                RegCloseKey(hkey);
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            let status = RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                buf.as_mut_ptr(),
                &mut size,
            );
            RegCloseKey(hkey);
            if status != ERROR_SUCCESS || data_type != REG_DWORD || size < 4 {
                return None;
            }
            u32::from_le_bytes(buf[..4].try_into().ok()?)
        };
        Some(result)
    }

    fn write_dword(path: &str, name: &str, value: u32) -> bool {
        let hkey = match open_key_writable(path) {
            Some(h) => h,
            None => return false,
        };
        let wname = to_wide(name);
        let bytes = value.to_le_bytes();
        let status = unsafe {
            RegSetValueExW(
                hkey,
                wname.as_ptr(),
                0,
                REG_DWORD,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        unsafe { RegCloseKey(hkey) };
        status == ERROR_SUCCESS
    }

    fn read_sz(path: &str, name: &str) -> Option<String> {
        let hkey = open_key(path, false)?;
        let wname = to_wide(name);
        unsafe {
            let mut data_type = 0u32;
            let mut size = 0u32;
            let status = RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                std::ptr::null_mut(),
                &mut size,
            );
            if status != ERROR_SUCCESS {
                RegCloseKey(hkey);
                return None;
            }
            let mut buf = vec![0u8; (size as usize).max(2)];
            let status = RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut data_type,
                buf.as_mut_ptr(),
                &mut size,
            );
            RegCloseKey(hkey);
            if status != ERROR_SUCCESS || data_type != REG_SZ {
                return None;
            }
            let units = size as usize / 2;
            let words = std::slice::from_raw_parts(buf.as_ptr() as *const u16, units);
            let end = words.iter().position(|&c| c == 0).unwrap_or(words.len());
            Some(String::from_utf16_lossy(&words[..end]))
        }
    }

    fn write_sz(path: &str, name: &str, value: &str) -> bool {
        let hkey = match open_key_writable(path) {
            Some(h) => h,
            None => return false,
        };
        let wname = to_wide(name);
        let wvalue: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let status = unsafe {
            RegSetValueExW(
                hkey,
                wname.as_ptr(),
                0,
                REG_SZ,
                wvalue.as_ptr() as *const u8,
                (wvalue.len() * 2) as u32,
            )
        };
        unsafe { RegCloseKey(hkey) };
        status == ERROR_SUCCESS
    }

    fn delete_value(path: &str, name: &str) -> bool {
        let hkey = match open_key_writable(path) {
            Some(h) => h,
            None => return false,
        };
        let wname = to_wide(name);
        let status = unsafe { RegDeleteValueW(hkey, wname.as_ptr()) };
        unsafe { RegCloseKey(hkey) };
        status == ERROR_SUCCESS
    }

    fn has_subkey(path: &str) -> bool {
        open_key(path, false).is_some()
    }

    fn enum_subkeys(path: &str) -> Vec<String> {
        let mut out = Vec::new();
        let hkey = match open_key(path, false) {
            Some(h) => h,
            None => return out,
        };
        let mut index = 0u32;
        loop {
            let mut name = vec![0u16; 260];
            let mut name_len = name.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            let end = name[..name_len as usize]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(name_len as usize);
            out.push(String::from_utf16_lossy(&name[..end]));
            index += 1;
        }
        unsafe { RegCloseKey(hkey) };
        out
    }

    fn run_hidden(program: &str, args: &[&str]) -> Option<String> {
        let path = resolve_system32_binary(program)?;
        let mut cmd = Command::new(path);
        cmd.args(args);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().ok()?;
        if out.status.success() {
            Some(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            None
        }
    }

    fn read_active_scheme_guid() -> Option<String> {
        if let Some(raw) = read_sz(POWER_ROOT, "ActivePowerScheme") {
            if let Some(g) = extract_first_guid(&raw) {
                return Some(g);
            }
        }
        let line = run_hidden("powercfg.exe", &["/getactivescheme"])?;
        extract_first_guid(&line)
    }

    fn active_scheme_line() -> String {
        run_hidden("powercfg.exe", &["/getactivescheme"]).unwrap_or_default()
    }

    fn set_active_scheme(guid: &str) -> bool {
        run_hidden("powercfg.exe", &["/setactive", guid]).is_some()
    }

    fn read_ac_index(scheme: &str, sub: &str, setting: &str) -> Option<u32> {
        let direct = format!(r"{}\{}\{}\{}", POWER_ROOT, scheme, sub, setting);
        if let Some(v) = read_dword(&direct, "ACSettingIndex") {
            return Some(v);
        }
        let fallback = format!(
            r"{}\{}\{}\DefaultPowerSchemeValues\{}",
            POWER_SETTINGS_ROOT, sub, setting, scheme
        );
        read_dword(&fallback, "ACSettingIndex")
    }

    fn set_ac_index(scheme: &str, sub: &str, setting: &str, value: u32) -> bool {
        let direct = format!(r"{}\{}\{}\{}", POWER_ROOT, scheme, sub, setting);
        write_dword(&direct, "ACSettingIndex", value)
    }

    fn vendor_rank(dev: &str) -> u8 {
        let upper = dev.to_ascii_uppercase();
        if upper.contains("VEN_10DE") {
            3
        } else if upper.contains("VEN_1002") {
            2
        } else if upper.contains("VEN_8086") {
            1
        } else {
            0
        }
    }

    fn vendor_kind_for_dev(dev: &str) -> GpuVendorKind {
        let upper = dev.to_ascii_uppercase();
        if upper.contains("VEN_10DE") {
            GpuVendorKind::Nvidia
        } else if upper.contains("VEN_1002") {
            GpuVendorKind::Amd
        } else if upper.contains("VEN_8086") {
            GpuVendorKind::Intel
        } else {
            GpuVendorKind::Unknown
        }
    }

    fn strip_device_desc(desc: &str) -> String {
        let trimmed = desc.trim();
        if trimmed.starts_with('@') {
            if let Some(pos) = trimmed.find(';') {
                return trimmed[pos + 1..].trim().to_string();
            }
        }
        trimmed.to_string()
    }

    /// Walk `Enum\PCI` for the active display adapter: `ClassGUID` match plus
    /// an existing `Control` subkey (currently connected device). NVIDIA and
    /// AMD rank above Intel iGPU.
    fn discover_primary_gpu() -> Option<(String, String, GpuVendorKind)> {
        let mut best: Option<(u8, String)> = None;
        for dev in enum_subkeys(PCI_ENUM_ROOT) {
            let dev_path = format!(r"{}\{}", PCI_ENUM_ROOT, dev);
            let rank = vendor_rank(&dev);
            for inst in enum_subkeys(&dev_path) {
                let inst_path = format!(r"{}\{}", dev_path, inst);
                let class_guid = match read_sz(&inst_path, "ClassGUID") {
                    Some(g) => g,
                    None => continue,
                };
                if !class_guid.eq_ignore_ascii_case(DISPLAY_CLASS_GUID) {
                    continue;
                }
                if !has_subkey(&format!(r"{}\Control", inst_path)) {
                    continue;
                }
                let better = match &best {
                    Some((r, _)) => rank > *r,
                    None => true,
                };
                if better {
                    best = Some((rank, inst_path));
                }
            }
        }
        best.map(|(_, base_path)| {
            let tail = base_path
                .strip_prefix(PCI_ENUM_ROOT)
                .unwrap_or(base_path.as_str())
                .trim_start_matches('\\');
            let pnp_id = format!("PCI\\{}", tail);
            let dev_part = tail.split('\\').next().unwrap_or("");
            let vendor = vendor_kind_for_dev(dev_part);
            (pnp_id, base_path, vendor)
        })
    }

    fn msi_key_for(base_path: &str) -> String {
        format!(r"{}\{}", base_path, MSI_REL_SUFFIX)
    }

    /// Validate an Enum\PCI base path coming from a snapshot (no traversal).
    fn validated_enum_base_path(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        let mut p = trimmed.to_string();
        if p.len() >= 5 && p[..5].eq_ignore_ascii_case("HKLM:") {
            p = p[5..].trim_start_matches('\\').to_string();
        }
        if p.contains("..") {
            return None;
        }
        let prefix = r"SYSTEM\CurrentControlSet\Enum\PCI\";
        if p.len() < prefix.len() || !p[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return None;
        }
        Some(p)
    }

    fn snapshot_multimedia() -> MultimediaSnapshot {
        let mut snap = MultimediaSnapshot::default();
        for key in ["SystemResponsiveness", "NetworkThrottlingIndex"] {
            snap.system_profile
                .insert(key.to_string(), read_dword(SYSTEM_PROFILE_ROOT, key));
        }
        let games_root = format!(r"{}\Tasks\Games", SYSTEM_PROFILE_ROOT);
        for key in ["Priority", "Scheduling Category", "SFIO Priority", "Affinity"] {
            if let Some(v) = read_dword(&games_root, key) {
                snap.games_task
                    .insert(key.to_string(), serde_json::Value::Number(v.into()));
            } else if let Some(s) = read_sz(&games_root, key) {
                snap.games_task
                    .insert(key.to_string(), serde_json::Value::String(s));
            }
        }
        snap
    }

    fn snapshot_amd_ulps() -> Vec<AmdUlpsEntry> {
        let mut out = Vec::new();
        let class_root = format!(r"{}\{}", CLASS_GUID_ROOT, DISPLAY_CLASS_GUID);
        for sub in enum_subkeys(&class_root) {
            if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let sub_path = format!(r"{}\{}", class_root, sub);
            let enable_ulps = read_dword(&sub_path, "EnableUlps");
            if enable_ulps.is_none() {
                continue;
            }
            let driver_desc = read_sz(&sub_path, "DriverDesc");
            out.push(AmdUlpsEntry {
                sub_key_name: sub,
                path: sub_path,
                driver_desc,
                enable_ulps,
            });
        }
        out
    }

    fn snapshot_gpu_msi() -> Option<GpuMsiSnapshot> {
        let (pnp_id, base_path, vendor) = discover_primary_gpu()?;
        let vendor_str = match vendor {
            GpuVendorKind::Nvidia => "NVIDIA",
            GpuVendorKind::Amd => "AMD",
            GpuVendorKind::Intel => "Intel",
            GpuVendorKind::Unknown => "Unknown",
        };
        let device_name = read_sz(&base_path, "DeviceDesc")
            .map(|d| strip_device_desc(&d))
            .unwrap_or_default();
        let msi_key = msi_key_for(&base_path);
        Some(GpuMsiSnapshot {
            pnp_device_id: pnp_id,
            device_name,
            vendor: vendor_str.to_string(),
            base_path,
            msi_supported: read_dword(&msi_key, "MSISupported"),
            device_priority: read_dword(&msi_key, "DevicePriority"),
        })
    }

    fn snapshot_ntfs() -> NtfsSnapshot {
        NtfsSnapshot {
            ntfs_disable_last_access_update: read_dword(FILESYSTEM_ROOT, "NtfsDisableLastAccessUpdate"),
            ntfs_disable_8dot3_name_creation: read_dword(FILESYSTEM_ROOT, "NtfsDisable8dot3NameCreation"),
        }
    }

    fn snapshot_kernel_dpc() -> KernelDpcSnapshot {
        KernelDpcSnapshot {
            disable_paging_executive: read_dword(MEM_MGMT_ROOT, "DisablePagingExecutive"),
            thread_dpc_enable: read_dword(PRIORITY_CONTROL_ROOT, "ThreadDpcEnable"),
            win32_priority_separation: read_dword(PRIORITY_CONTROL_ROOT, "Win32PrioritySeparation"),
            power_throttling_off: read_dword(CONTROL_POWER_ROOT, "PowerThrottlingOff"),
        }
    }

    fn snapshot_input_buffer() -> InputBufferSnapshot {
        InputBufferSnapshot {
            mouse_data_queue_size: read_dword(
                r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
                "MouseDataQueueSize",
            ),
            keyboard_data_queue_size: read_dword(
                r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
                "KeyboardDataQueueSize",
            ),
        }
    }

    pub fn snapshot_kernel_power_gpu_native() -> KernelPowerGpuBundle {
        let scheme = read_active_scheme_guid();
        let mut core_parking_min = None;
        let mut proc_throttle_min = None;
        let mut power_latency = None;
        if let Some(scheme_guid) = scheme.as_deref() {
            core_parking_min = read_ac_index(scheme_guid, SUB_PROCESSOR, CPMINCORES);
            proc_throttle_min = read_ac_index(scheme_guid, SUB_PROCESSOR, PROCTHROTTLEMIN);
            let mut settings = Vec::new();
            for (name, sub, setting, _gaming) in POWER_LATENCY_SETTINGS {
                settings.push(PowerLatencySettingEntry {
                    name: (*name).to_string(),
                    sub: (*sub).to_string(),
                    setting: (*setting).to_string(),
                    original: read_ac_index(scheme_guid, sub, setting),
                });
            }
            power_latency = Some(PowerLatencySnapshot {
                scheme_guid: scheme_guid.to_string(),
                settings,
            });
        }
        let bcdedit = run_hidden("bcdedit.exe", &[])
            .as_deref()
            .map(parse_bcdedit_timers)
            .unwrap_or_default();
        KernelPowerGpuBundle {
            power_scheme: scheme,
            core_parking_min,
            proc_throttle_min,
            power_latency,
            multimedia: snapshot_multimedia(),
            ntfs: snapshot_ntfs(),
            kernel_dpc: snapshot_kernel_dpc(),
            input_buffer: snapshot_input_buffer(),
            bcdedit,
            hags: HagsSnapshot {
                hw_sch_mode: read_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode"),
            },
            gpu_msi: snapshot_gpu_msi(),
            amd_ulps: snapshot_amd_ulps(),
        }
    }

    pub fn apply_kernel_power_gpu_gaming_native(
        gpu_vendor: GpuVendorKind,
        low_ram_profile: bool,
        input_queue_size: u32,
        snap: &KernelPowerGpuBundle,
    ) {
        // 1. Activate Ultimate / High Performance scheme when needed.
        let current = read_active_scheme_guid();
        if !is_already_high_perf_scheme(current.as_deref(), &active_scheme_line()) {
            if !set_active_scheme(ULTIMATE_GUID) {
                let _ = set_active_scheme(HIGH_PERF_GUID);
            }
        }

        // 2. Unpark CPU cores + gaming power-latency settings on the active scheme.
        if let Some(scheme) = read_active_scheme_guid() {
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, CPMINCORES, 100);
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, PROCTHROTTLEMIN, 100);
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, PROCTHROTTLEMAX, 100);
            for (_name, sub, setting, gaming_val) in POWER_LATENCY_SETTINGS {
                let original = snap
                    .power_latency
                    .as_ref()
                    .and_then(|ps| ps.settings.iter().find(|e| e.sub == *sub && e.setting == *setting))
                    .and_then(|e| e.original);
                if original.is_some() {
                    let _ = set_ac_index(&scheme, sub, setting, *gaming_val);
                }
            }
        }
        let _ = run_hidden("powercfg.exe", &["/setactive", "SCHEME_CURRENT"]);

        // 3. MMCSS.
        let _ = write_dword(SYSTEM_PROFILE_ROOT, "NetworkThrottlingIndex", 0xFFFF_FFFF);
        let _ = write_dword(SYSTEM_PROFILE_ROOT, "SystemResponsiveness", 10);
        let games_root = format!(r"{}\Tasks\Games", SYSTEM_PROFILE_ROOT);
        let _ = delete_value(&games_root, "Affinity");
        let _ = write_dword(&games_root, "Priority", 6);
        let _ = write_sz(&games_root, "Scheduling Category", "Medium");
        let _ = write_sz(&games_root, "SFIO Priority", "Normal");

        // 4. NTFS.
        let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisableLastAccessUpdate", 1);
        let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisable8dot3NameCreation", 1);

        // 5. Kernel / DPC.
        if !low_ram_profile {
            let _ = write_dword(MEM_MGMT_ROOT, "DisablePagingExecutive", 1);
        }
        if read_dword(PRIORITY_CONTROL_ROOT, "ThreadDpcEnable") == Some(0) {
            let _ = delete_value(PRIORITY_CONTROL_ROOT, "ThreadDpcEnable");
        }
        let _ = write_dword(PRIORITY_CONTROL_ROOT, "Win32PrioritySeparation", 38);
        let _ = write_dword(CONTROL_POWER_ROOT, "PowerThrottlingOff", 1);

        // 6. Input buffers.
        let queue = input_queue_size.max(32);
        let _ = write_dword(
            r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
            "MouseDataQueueSize",
            queue,
        );
        let _ = write_dword(
            r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
            "KeyboardDataQueueSize",
            queue,
        );

        // 7. bcdedit timer hardening (remove poisoned dynamic tick / TSC policy).
        let _ = run_hidden("bcdedit.exe", &["/deletevalue", "disabledynamictick"]);
        let _ = run_hidden("bcdedit.exe", &["/deletevalue", "tscsyncpolicy"]);

        // 8. HAGS (AMD RDNA2/CS2 stutter guard inside compute_hags_target_dword).
        let live_hags = read_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode");
        if let Some(target) = compute_hags_target_dword(gpu_vendor, live_hags) {
            let _ = write_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode", target);
        }

        // 9. GPU MSI + AMD ULPS.
        if let Some((_, base_path, _)) = discover_primary_gpu() {
            let msi_key = msi_key_for(&base_path);
            let _ = write_dword(&msi_key, "MSISupported", 1);
            let _ = write_dword(&msi_key, "DevicePriority", 3);
        }
        for entry in &snap.amd_ulps {
            if entry.enable_ulps != Some(0) {
                let _ = write_dword(&entry.path, "EnableUlps", 0);
            }
        }
    }

    pub fn restore_kernel_power_gpu_native(gpu_vendor: GpuVendorKind, snap: &KernelPowerGpuBundle) {
        // 1. Power scheme + AC indices.
        if let Some(guid) = snap.power_scheme.as_deref().and_then(extract_first_guid) {
            let _ = set_active_scheme(&guid);
        }
        if let Some(scheme) = snap.power_scheme.as_deref() {
            if let Some(v) = snap.core_parking_min {
                let _ = set_ac_index(scheme, SUB_PROCESSOR, CPMINCORES, v);
            }
            if let Some(v) = snap.proc_throttle_min {
                let _ = set_ac_index(scheme, SUB_PROCESSOR, PROCTHROTTLEMIN, v);
            }
            for (_name, sub, setting, _gaming) in POWER_LATENCY_SETTINGS {
                let original = snap
                    .power_latency
                    .as_ref()
                    .and_then(|ps| ps.settings.iter().find(|e| e.sub == *sub && e.setting == *setting))
                    .and_then(|e| e.original);
                if let Some(v) = original {
                    let _ = set_ac_index(scheme, sub, setting, v);
                }
            }
        }
        let _ = run_hidden("powercfg.exe", &["/setactive", "SCHEME_CURRENT"]);

        // 2. MMCSS (always drop the gaming Affinity override).
        for (key, original) in &snap.multimedia.system_profile {
            match original {
                Some(v) => {
                    let _ = write_dword(SYSTEM_PROFILE_ROOT, key, *v);
                }
                None => {
                    let _ = delete_value(SYSTEM_PROFILE_ROOT, key);
                }
            }
        }
        let games_root = format!(r"{}\Tasks\Games", SYSTEM_PROFILE_ROOT);
        let _ = delete_value(&games_root, "Affinity");
        for key in ["Priority", "Scheduling Category", "SFIO Priority"] {
            match snap.multimedia.games_task.get(key) {
                Some(serde_json::Value::Number(n)) => {
                    if let Some(u) = n.as_u64() {
                        let _ = write_dword(&games_root, key, u as u32);
                    }
                }
                Some(serde_json::Value::String(s)) => {
                    let _ = write_sz(&games_root, key, s);
                }
                _ => {
                    let _ = delete_value(&games_root, key);
                }
            }
        }

        // 3. NTFS.
        match snap.ntfs.ntfs_disable_last_access_update {
            Some(v) => {
                let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisableLastAccessUpdate", v);
            }
            None => {
                let _ = delete_value(FILESYSTEM_ROOT, "NtfsDisableLastAccessUpdate");
            }
        }
        match snap.ntfs.ntfs_disable_8dot3_name_creation {
            Some(v) => {
                let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisable8dot3NameCreation", v);
            }
            None => {
                let _ = delete_value(FILESYSTEM_ROOT, "NtfsDisable8dot3NameCreation");
            }
        }

        // 4. Kernel / DPC.
        match snap.kernel_dpc.disable_paging_executive {
            Some(v) => {
                let _ = write_dword(MEM_MGMT_ROOT, "DisablePagingExecutive", v);
            }
            None => {
                let _ = delete_value(MEM_MGMT_ROOT, "DisablePagingExecutive");
            }
        }
        match snap.kernel_dpc.thread_dpc_enable {
            Some(v) => {
                let _ = write_dword(PRIORITY_CONTROL_ROOT, "ThreadDpcEnable", v);
            }
            None => {
                let _ = delete_value(PRIORITY_CONTROL_ROOT, "ThreadDpcEnable");
            }
        }
        match snap.kernel_dpc.win32_priority_separation {
            Some(v) => {
                let _ = write_dword(PRIORITY_CONTROL_ROOT, "Win32PrioritySeparation", v);
            }
            None => {
                let _ = delete_value(PRIORITY_CONTROL_ROOT, "Win32PrioritySeparation");
            }
        }
        match snap.kernel_dpc.power_throttling_off {
            Some(v) => {
                let _ = write_dword(CONTROL_POWER_ROOT, "PowerThrottlingOff", v);
            }
            None => {
                let _ = delete_value(CONTROL_POWER_ROOT, "PowerThrottlingOff");
            }
        }

        // 5. Input buffers.
        match snap.input_buffer.mouse_data_queue_size {
            Some(v) => {
                let _ = write_dword(
                    r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
                    "MouseDataQueueSize",
                    v,
                );
            }
            None => {
                let _ = delete_value(
                    r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
                    "MouseDataQueueSize",
                );
            }
        }
        match snap.input_buffer.keyboard_data_queue_size {
            Some(v) => {
                let _ = write_dword(
                    r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
                    "KeyboardDataQueueSize",
                    v,
                );
            }
            None => {
                let _ = delete_value(
                    r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
                    "KeyboardDataQueueSize",
                );
            }
        }

        // 6. bcdedit (Ryzen/QPC guard: never re-inflict poisoned timer values).
        let (dynamic_tick, tsc_sync_policy) = sanitize_bcdedit_restore(&snap.bcdedit);
        match dynamic_tick {
            Some(v) => {
                let _ = run_hidden("bcdedit.exe", &["/set", "disabledynamictick", v]);
            }
            None => {
                let _ = run_hidden("bcdedit.exe", &["/deletevalue", "disabledynamictick"]);
            }
        }
        match tsc_sync_policy {
            Some(v) => {
                let _ = run_hidden("bcdedit.exe", &["/set", "tscsyncpolicy", v]);
            }
            None => {
                let _ = run_hidden("bcdedit.exe", &["/deletevalue", "tscsyncpolicy"]);
            }
        }

        // 7. HAGS (AMD guard: never restore a poisoned `2`).
        match sanitize_hags_restore_dword(gpu_vendor, snap.hags.hw_sch_mode) {
            Some(v) => {
                let _ = write_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode", v);
            }
            None => {
                let _ = delete_value(GRAPHICS_DRIVERS_ROOT, "HwSchMode");
            }
        }

        // 8. GPU MSI (validated Enum\PCI base path only).
        if let Some(m) = snap.gpu_msi.as_ref() {
            if let Some(base) = validated_enum_base_path(&m.base_path) {
                let msi_key = msi_key_for(&base);
                match m.msi_supported {
                    Some(v) => {
                        let _ = write_dword(&msi_key, "MSISupported", v);
                    }
                    None => {
                        let _ = delete_value(&msi_key, "MSISupported");
                    }
                }
                match m.device_priority {
                    Some(v) => {
                        let _ = write_dword(&msi_key, "DevicePriority", v);
                    }
                    None => {
                        let _ = delete_value(&msi_key, "DevicePriority");
                    }
                }
            }
        }

        // 9. AMD ULPS.
        for entry in &snap.amd_ulps {
            match entry.enable_ulps {
                Some(v) => {
                    let _ = write_dword(&entry.path, "EnableUlps", v);
                }
                None => {
                    let _ = delete_value(&entry.path, "EnableUlps");
                }
            }
        }
    }
}
#[cfg(target_os = "windows")]
pub use native::{
    apply_kernel_power_gpu_gaming_native, restore_kernel_power_gpu_native,
    snapshot_kernel_power_gpu_native,
};

#[cfg(not(target_os = "windows"))]
pub fn snapshot_kernel_power_gpu_native() -> KernelPowerGpuBundle {
    KernelPowerGpuBundle::default()
}

#[cfg(not(target_os = "windows"))]
pub fn apply_kernel_power_gpu_gaming_native(
    _gpu_vendor: GpuVendorKind,
    _low_ram_profile: bool,
    _input_queue_size: u32,
    _snap: &KernelPowerGpuBundle,
) {
}

#[cfg(not(target_os = "windows"))]
pub fn restore_kernel_power_gpu_native(_gpu_vendor: GpuVendorKind, _snap: &KernelPowerGpuBundle) {
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_amd_hags_and_ryzen_bcdedit_safety_guards() {
        // AMD RDNA2/CS2 stutter guard: never force HAGS to 2 on AMD.
        assert_eq!(
            compute_hags_target_dword(GpuVendorKind::Amd, Some(2)),
            Some(1)
        );
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Amd, None), None);
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Amd, Some(1)), None);
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Nvidia, None), Some(2));
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Nvidia, Some(2)), Some(2));
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Intel, None), None);
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Unknown, Some(2)), None);
        assert_eq!(
            sanitize_hags_restore_dword(GpuVendorKind::Amd, Some(2)),
            Some(1)
        );
        assert_eq!(
            sanitize_hags_restore_dword(GpuVendorKind::Amd, Some(1)),
            Some(1)
        );
        assert_eq!(
            sanitize_hags_restore_dword(GpuVendorKind::Nvidia, Some(2)),
            Some(2)
        );
        assert_eq!(sanitize_hags_restore_dword(GpuVendorKind::Amd, None), None);

        // Ryzen/QPC guard: never re-inflict poisoned bcdedit timer values.
        let poisoned = BcdeditSnapshot {
            dynamic_tick: Some("yes".to_string()),
            tsc_sync_policy: Some("Enhanced".to_string()),
        };
        assert_eq!(sanitize_bcdedit_restore(&poisoned), (None, None));
        let safe = BcdeditSnapshot {
            dynamic_tick: Some("no".to_string()),
            tsc_sync_policy: Some("Default".to_string()),
        };
        assert_eq!(sanitize_bcdedit_restore(&safe), (Some("no"), Some("Default")));
        let legacy = BcdeditSnapshot {
            dynamic_tick: None,
            tsc_sync_policy: Some("legacy".to_string()),
        };
        assert_eq!(sanitize_bcdedit_restore(&legacy), (None, Some("Legacy")));
        assert_eq!(
            sanitize_bcdedit_restore(&BcdeditSnapshot::default()),
            (None, None)
        );
    }

    #[test]
    fn test_powercfg_guid_and_high_perf_detection() {
        assert_eq!(
            extract_first_guid(
                "Power scheme GUID: E9A42B02-D5DF-448D-AA00-03F14749EB61 (Ultimate Performance)"
            ),
            Some(ULTIMATE_GUID.to_string())
        );
        assert_eq!(extract_first_guid("no guid here"), None);
        assert_eq!(
            extract_first_guid("scheme 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c active"),
            Some(HIGH_PERF_GUID.to_string())
        );
        assert_eq!(
            extract_first_guid("12345678-1234-1234-1234-123456789abc"),
            Some("12345678-1234-1234-1234-123456789abc".to_string())
        );
        // Must not match GUIDs embedded in longer hex words.
        assert_eq!(
            extract_first_guid("0e9a42b02-d5df-448d-aa00-03f14749eb610"),
            None
        );

        assert!(is_already_high_perf_scheme(Some(ULTIMATE_GUID), "whatever"));
        assert!(is_already_high_perf_scheme(Some(HIGH_PERF_GUID), ""));
        assert!(is_already_high_perf_scheme(
            None,
            "Power scheme GUID: xxx (Ultimate Performance)"
        ));
        assert!(is_already_high_perf_scheme(None, "(High performance)"));
        assert!(is_already_high_perf_scheme(None, "Bitsum PerfMode scheme"));
        assert!(is_already_high_perf_scheme(
            None,
            "Схема: Максимальная производительность"
        ));
        assert!(is_already_high_perf_scheme(
            None,
            "установлена схема: высокая производительность"
        ));
        assert!(is_already_high_perf_scheme(None, "AtlasOS tuned scheme"));
        assert!(!is_already_high_perf_scheme(
            Some("381b4222-f694-41f0-9685-ff5bb260df2e"),
            "Balanced"
        ));
        assert!(!is_already_high_perf_scheme(None, "Balanced"));

        let snap = parse_bcdedit_timers(
            "disabledynamictick    Yes\ntscsyncpolicy    Enhanced\nother value",
        );
        assert_eq!(snap.dynamic_tick.as_deref(), Some("yes"));
        assert_eq!(snap.tsc_sync_policy.as_deref(), Some("enhanced"));
        let empty = parse_bcdedit_timers("");
        assert_eq!(empty.dynamic_tick, None);
        assert_eq!(empty.tsc_sync_policy, None);
    }

    #[test]
    fn test_active_state_kernel_power_gpu_json_compat() {
        let multimedia_json = r#"{
            "SystemProfile": { "SystemResponsiveness": 10, "NetworkThrottlingIndex": 4294967295 },
            "GamesTask": { "Priority": 6, "Scheduling Category": "Medium", "SFIO Priority": "Normal", "Affinity": 255 }
        }"#;
        let mm: MultimediaSnapshot = serde_json::from_str(multimedia_json).expect("multimedia json");
        assert_eq!(
            mm.system_profile.get("SystemResponsiveness"),
            Some(&Some(10))
        );
        assert_eq!(
            mm.system_profile.get("NetworkThrottlingIndex"),
            Some(&Some(0xFFFF_FFFF))
        );
        assert_eq!(mm.games_task.get("Priority"), Some(&serde_json::json!(6)));
        assert_eq!(
            mm.games_task.get("Scheduling Category"),
            Some(&serde_json::json!("Medium"))
        );
        let re = serde_json::to_string(&mm).expect("serialize multimedia");
        let mm2: MultimediaSnapshot = serde_json::from_str(&re).expect("multimedia roundtrip");
        assert_eq!(mm2.system_profile, mm.system_profile);
        assert_eq!(mm2.games_task, mm.games_task);

        let dpc_json = r#"{ "DisablePagingExecutive": 1, "ThreadDpcEnable": 0, "Win32PrioritySeparation": 38, "PowerThrottlingOff": 1 }"#;
        let dpc: KernelDpcSnapshot = serde_json::from_str(dpc_json).expect("dpc json");
        assert_eq!(dpc.disable_paging_executive, Some(1));
        assert_eq!(dpc.thread_dpc_enable, Some(0));
        assert_eq!(dpc.win32_priority_separation, Some(38));
        assert_eq!(dpc.power_throttling_off, Some(1));
        let re = serde_json::to_string(&dpc).expect("serialize dpc");
        assert!(re.contains("\"DisablePagingExecutive\":1"));
        let dpc2: KernelDpcSnapshot = serde_json::from_str(&re).expect("dpc roundtrip");
        assert_eq!(dpc2.win32_priority_separation, dpc.win32_priority_separation);

        let msi_json = r#"{
            "PNPDeviceID": "PCI\\VEN_10DE&DEV_2204&SUBSYS_146210DE&REV_A1\\4&1a2b3c4d&0&0008",
            "DeviceName": "NVIDIA GeForce RTX 3070",
            "Vendor": "NVIDIA",
            "BasePath": "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10DE&DEV_2204&SUBSYS_146210DE&REV_A1\\4&1a2b3c4d&0&0008",
            "MSISupported": 1,
            "DevicePriority": 3
        }"#;
        let msi: GpuMsiSnapshot = serde_json::from_str(msi_json).expect("msi json");
        assert_eq!(msi.vendor, "NVIDIA");
        assert_eq!(msi.msi_supported, Some(1));
        assert_eq!(msi.device_priority, Some(3));
        let re = serde_json::to_string(&msi).expect("serialize msi");
        let msi2: GpuMsiSnapshot = serde_json::from_str(&re).expect("msi roundtrip");
        assert_eq!(msi2.base_path, msi.base_path);
        assert_eq!(msi2.pnp_device_id, msi.pnp_device_id);

        let pl_json = r#"{
            "SchemeGuid": "e9a42b02-d5df-448d-aa00-03f14749eb61",
            "Settings": [
                { "Name": "USB Selective Suspend", "Sub": "2a737441-1930-4402-8d77-b2bebba308a3", "Setting": "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", "Original": 1 },
                { "Name": "Processor EPP", "Sub": "54533251-82be-4824-96c1-47b60b740d00", "Setting": "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", "Original": null }
            ]
        }"#;
        let pl: PowerLatencySnapshot = serde_json::from_str(pl_json).expect("power latency json");
        assert_eq!(pl.settings.len(), 2);
        assert_eq!(pl.settings[0].original, Some(1));
        assert_eq!(pl.settings[1].original, None);
        let re = serde_json::to_string(&pl).expect("serialize power latency");
        let pl2: PowerLatencySnapshot = serde_json::from_str(&re).expect("power latency roundtrip");
        assert_eq!(pl2.scheme_guid, pl.scheme_guid);
        assert_eq!(pl2.settings.len(), pl.settings.len());
        assert_eq!(pl2.settings[0].name, pl.settings[0].name);
    }
}