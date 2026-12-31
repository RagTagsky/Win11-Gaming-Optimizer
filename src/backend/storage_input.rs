//! Native storage, USB 8000 Hz power, memory compression (>= 32 GB), shader cache,
//! and gaming state-engine input tuning.
//!
//! Pure Rust + Win32 FFI (`advapi32` with `HKEY = usize`, dynamic `user32`/`kernel32`
//! symbol loading, and System32 `powercfg.exe` with `CREATE_NO_WINDOW`). Zero PowerShell/WMI.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::backend::startup_quarantine::RestoreScope;
use crate::backend::types::{tr, ActionResult};
use crate::themes::AppLanguage;

/// Minimum physical RAM threshold (30 GiB) for safely disabling Memory Compression.
/// Covers 32 GB class desktops (where hardware-reserved RAM leaves ~31.8-31.9 GiB usable)
/// while strictly excluding 8 GB / 16 GB / 24 GB systems.
pub const MEMORY_COMPRESSION_DISABLE_MIN_RAM_BYTES: u64 = 30 * 1024 * 1024 * 1024;

pub const SUB_USB_GUID: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
pub const USB_SELECTIVE_SUSPEND_GUID: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";
pub const USB3_LINK_PM_GUID: &str = "d4e98f31-5ffe-4ce1-be31-1b38b384c009";

pub const SUB_DISK_GUID: &str = "0012ee47-9041-4b5d-9b77-535fba8b1442";

/// Disk / NVMe power-management GUIDs tuned to 0 ms idle / 0 latency tolerance in Gaming Mode.
/// Tuple: `(label, setting_guid, target_value)`.
pub const NVME_POWER_SETTINGS: &[(&str, &str, u32)] = &[
    (
        "Primary NVMe Idle Timeout",
        "d639518a-e56d-4345-8af2-b9f32fb26109",
        0,
    ),
    (
        "Primary NVMe Power State Transition Latency Tolerance",
        "fc95af4d-40e7-4b6d-835a-56d131dbc80e",
        0,
    ),
    (
        "Secondary NVMe Idle Timeout",
        "d3d55efd-c1ff-424e-9dc3-441be7833010",
        0,
    ),
    (
        "Secondary NVMe Transition Latency Tolerance",
        "dbc9e238-6de9-49e3-92cd-8c2b4946b472",
        0,
    ),
    (
        "AHCI/Disk Idle Timeout",
        "6738e2c4-e8a5-4a42-b16a-e040e769756e",
        0,
    ),
];

pub const USB_POWER_REG_VALUES: &[&str] = &[
    "EnhancedPowerManagementEnabled",
    "AllowIdleIrpInD3",
    "DeviceSelectiveSuspended",
    "SelectiveSuspendEnabled",
    "SelectiveSuspendOn",
];

const USB_ENUM_ROOT_HUB30_PREFIX: &str = r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\";
const USB_CLASS_PREFIX: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{36fc9e60-c465-11cf-8056-444553540000}\";
const NVIDIA_NVTWEAK_SERVICES_KEY: &str =
    r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Global\NVTweak";
const NVIDIA_NVTWEAK_SOFTWARE_KEY: &str = r"SOFTWARE\NVIDIA Corporation\Global\NVTweak";
const POWER_SCHEMES_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const PREFETCH_PARAMS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
const SYSMAIN_SERVICE_KEY: &str = r"SYSTEM\CurrentControlSet\Services\SysMain";
const HKCU_MOUSE_KEY: &str = r"Control Panel\Mouse";

fn default_true() -> bool {
    true
}

// ---------------------------------------------------------------------------
// Public data structures (serde-compatible for active_state.json)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbPowerRegBackup {
    #[serde(default)]
    pub subkey: String,
    #[serde(default)]
    pub value_name: String,
    #[serde(default)]
    pub prev_value: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PowerSettingPairBackup {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub scheme_guid: String,
    #[serde(default)]
    pub subgroup_guid: String,
    #[serde(default)]
    pub setting_guid: String,
    #[serde(default)]
    pub prev_ac: Option<u32>,
    #[serde(default)]
    pub prev_dc: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NvidiaShaderRegBackup {
    #[serde(default)]
    pub is_nvidia: bool,
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub is_hklm: bool,
    #[serde(default)]
    pub subkey: String,
    #[serde(default)]
    pub value_name: String,
    #[serde(default)]
    pub prev_value: Option<u32>,
    #[serde(default)]
    pub cache_dir_path: Option<String>,
    #[serde(default)]
    pub cache_size_mb: Option<u64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct RawMouseBackup {
    #[serde(default)]
    pub mouse_speed: Option<String>,
    #[serde(default)]
    pub mouse_threshold1: Option<String>,
    #[serde(default)]
    pub mouse_threshold2: Option<String>,
}

/// Reversible snapshot embedded into `active_state.json` for storage, USB, memory,
/// shader cache, and raw mouse gaming adjustments.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageInputSnapshot {
    #[serde(default)]
    pub power_scheme_guid: Option<String>,
    #[serde(default)]
    pub usb_power_applied: bool,
    #[serde(default)]
    pub usb_power_ac_prev: Option<u32>,
    #[serde(default)]
    pub usb_power_dc_prev: Option<u32>,
    #[serde(default)]
    pub usb3_link_pm_ac_prev: Option<u32>,
    #[serde(default)]
    pub usb3_link_pm_dc_prev: Option<u32>,
    #[serde(default)]
    pub usb_reg_entries: Vec<UsbPowerRegBackup>,
    #[serde(default)]
    pub nvme_power_entries: Vec<PowerSettingPairBackup>,
    #[serde(default)]
    pub nvidia_shader_cache_prev: Option<NvidiaShaderRegBackup>,
    #[serde(default)]
    pub memory_compression_applied: bool,
    #[serde(default)]
    pub memory_compression_prev_sysmain_start: Option<u32>,
    #[serde(default)]
    pub mm_prefetch_prev: Option<u32>,
    #[serde(default)]
    pub raw_mouse_applied: bool,
    #[serde(default)]
    pub raw_mouse_prev: Option<RawMouseBackup>,
}

/// Per-feature toggles for Gaming Mode storage & input tuning.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageInputApplyOptions {
    #[serde(default = "default_true")]
    pub usb_selective_suspend_off: bool,
    #[serde(default = "default_true")]
    pub nvme_latency_off: bool,
    #[serde(default = "default_true")]
    pub memory_compression_off_32gb: bool,
    #[serde(default = "default_true")]
    pub nvidia_shader_cache_10gb: bool,
    #[serde(default)]
    pub raw_mouse_1to1: bool,
}

impl Default for StorageInputApplyOptions {
    fn default() -> Self {
        Self {
            usb_selective_suspend_off: true,
            nvme_latency_off: true,
            memory_compression_off_32gb: true,
            nvidia_shader_cache_10gb: true,
            raw_mouse_1to1: false,
        }
    }
}

/// Pure baseline merger: strictly preserves pre-mutation `prev_*` / `power_scheme_guid`
/// fields captured in `baseline`, while merging in newly observed entries or applied flags.
pub fn merge_storage_input_with_baseline(
    baseline: Option<&StorageInputSnapshot>,
    live: StorageInputSnapshot,
) -> StorageInputSnapshot {
    let Some(base) = baseline else {
        return live;
    };

    let mut out = StorageInputSnapshot::default();
    out.power_scheme_guid = base
        .power_scheme_guid
        .clone()
        .or_else(|| live.power_scheme_guid.clone());

    let base_has_usb_cfg = base.usb_power_applied
        || base.usb_power_ac_prev.is_some()
        || base.usb_power_dc_prev.is_some()
        || base.usb3_link_pm_ac_prev.is_some()
        || base.usb3_link_pm_dc_prev.is_some()
        || !base.usb_reg_entries.is_empty();

    if base_has_usb_cfg {
        out.usb_power_ac_prev = base.usb_power_ac_prev;
        out.usb_power_dc_prev = base.usb_power_dc_prev;
        out.usb3_link_pm_ac_prev = base.usb3_link_pm_ac_prev;
        out.usb3_link_pm_dc_prev = base.usb3_link_pm_dc_prev;
        out.usb_power_applied = base.usb_power_applied || live.usb_power_applied;
    } else {
        out.usb_power_ac_prev = live.usb_power_ac_prev;
        out.usb_power_dc_prev = live.usb_power_dc_prev;
        out.usb3_link_pm_ac_prev = live.usb3_link_pm_ac_prev;
        out.usb3_link_pm_dc_prev = live.usb3_link_pm_dc_prev;
        out.usb_power_applied = live.usb_power_applied;
    }

    out.usb_reg_entries = base.usb_reg_entries.clone();
    for entry in live.usb_reg_entries {
        if !out.usb_reg_entries.iter().any(|existing| {
            existing.subkey.eq_ignore_ascii_case(&entry.subkey)
                && existing.value_name.eq_ignore_ascii_case(&entry.value_name)
        }) {
            out.usb_reg_entries.push(entry);
        }
    }

    if base.nvme_power_entries.is_empty() {
        out.nvme_power_entries = live.nvme_power_entries;
    } else {
        out.nvme_power_entries = base.nvme_power_entries.clone();
        for entry in live.nvme_power_entries {
            if !out.nvme_power_entries.iter().any(|existing| {
                existing
                    .setting_guid
                    .eq_ignore_ascii_case(&entry.setting_guid)
            }) {
                out.nvme_power_entries.push(entry);
            }
        }
    }

    out.nvidia_shader_cache_prev = match (&base.nvidia_shader_cache_prev, live.nvidia_shader_cache_prev)
    {
        (Some(base_nv), live_nv_opt) => {
            let mut merged_nv = base_nv.clone();
            if let Some(live_nv) = live_nv_opt {
                merged_nv.applied = base_nv.applied || live_nv.applied;
                if merged_nv.note.is_empty() {
                    merged_nv.note = live_nv.note;
                }
            }
            Some(merged_nv)
        }
        (None, live_nv_opt) => live_nv_opt,
    };

    let base_has_mem_cfg = base.memory_compression_applied
        || base.memory_compression_prev_sysmain_start.is_some()
        || base.mm_prefetch_prev.is_some();
    if base_has_mem_cfg {
        out.memory_compression_applied =
            base.memory_compression_applied || live.memory_compression_applied;
        out.memory_compression_prev_sysmain_start = base.memory_compression_prev_sysmain_start;
        out.mm_prefetch_prev = base.mm_prefetch_prev;
    } else {
        out.memory_compression_applied = live.memory_compression_applied;
        out.memory_compression_prev_sysmain_start = live.memory_compression_prev_sysmain_start;
        out.mm_prefetch_prev = live.mm_prefetch_prev;
    }

    let base_has_mouse_cfg = base.raw_mouse_applied || base.raw_mouse_prev.is_some();
    if base_has_mouse_cfg {
        out.raw_mouse_applied = base.raw_mouse_applied || live.raw_mouse_applied;
        out.raw_mouse_prev = base.raw_mouse_prev.clone();
    } else {
        out.raw_mouse_applied = live.raw_mouse_applied;
        out.raw_mouse_prev = live.raw_mouse_prev;
    }

    out
}

// ---------------------------------------------------------------------------
// Pure logic helpers (platform-independent & unit-tested)
// ---------------------------------------------------------------------------

/// Returns `true` only on `>= 32 GB` class machines (`>= 30 GiB` physical RAM).
/// Always `false` on 8 GB / 16 GB / 24 GB systems to prevent OOM stutters.
pub const fn should_disable_memory_compression(total_ram_bytes: u64) -> bool {
    total_ram_bytes >= MEMORY_COMPRESSION_DISABLE_MIN_RAM_BYTES
}

/// Extracts the first clean lowercase `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` GUID from text.
pub fn extract_first_guid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=(bytes.len() - 36) {
        if i > 0 && bytes[i - 1].is_ascii_hexdigit() {
            continue;
        }
        if i + 36 < bytes.len() && bytes[i + 36].is_ascii_hexdigit() {
            continue;
        }
        let seg = &bytes[i..i + 36];
        if seg[8] == b'-'
            && seg[13] == b'-'
            && seg[18] == b'-'
            && seg[23] == b'-'
            && seg.iter().enumerate().all(|(idx, b)| {
                matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit()
            })
        {
            if let Ok(s) = std::str::from_utf8(seg) {
                return Some(s.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Validates that `raw` is strictly a clean GUID (optionally wrapped in `{...}`).
pub fn exact_clean_guid(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(|c| c == '{' || c == '}');
    if trimmed.len() != 36 {
        return None;
    }
    extract_first_guid(trimmed)
}

/// Checks whether a USB power backup subkey and value name are within the allowed rollback scope.
pub fn is_safe_usb_restore_target(subkey: &str, value_name: &str) -> bool {
    let trimmed = subkey.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains(['/', '\r', '\n', '\0']) {
        return false;
    }
    if !USB_POWER_REG_VALUES
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(value_name.trim()))
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with(&USB_ENUM_ROOT_HUB30_PREFIX.to_ascii_lowercase())
        || lower.starts_with(&USB_CLASS_PREFIX.to_ascii_lowercase())
}

/// Checks whether an NVIDIA shader cache backup subkey is strictly within allowed keys.
pub fn is_safe_nvidia_restore_subkey(subkey: &str) -> bool {
    let trimmed = subkey.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains(['/', '\r', '\n', '\0']) {
        return false;
    }
    trimmed.eq_ignore_ascii_case(NVIDIA_NVTWEAK_SERVICES_KEY)
        || trimmed.eq_ignore_ascii_case(NVIDIA_NVTWEAK_SOFTWARE_KEY)
}

/// Checks whether a `RawMouseBackup` represents active Raw Mouse 1:1 (`"0" / "0" / "0"`).
pub fn is_raw_mouse_backup_zero(backup: &RawMouseBackup) -> bool {
    backup.mouse_speed.as_deref().map(str::trim) == Some("0")
        && backup.mouse_threshold1.as_deref().map(str::trim) == Some("0")
        && backup.mouse_threshold2.as_deref().map(str::trim) == Some("0")
}

/// Converts a `RawMouseBackup` into `SystemParametersInfoW(SPI_SETMOUSE)` `[threshold1, threshold2, speed]`
/// and registry string triplet `(speed, threshold1, threshold2)`.
/// Falls back to standard Windows 11 defaults `("1", "6", "10")` / `[6, 10, 1]` when missing.
pub fn resolve_raw_mouse_restore_values(
    backup: Option<&RawMouseBackup>,
    fallback_if_all_zero: bool,
) -> ((String, String, String), [i32; 3]) {
    let use_defaults = match backup {
        None => true,
        Some(b) => {
            (b.mouse_speed.is_none()
                && b.mouse_threshold1.is_none()
                && b.mouse_threshold2.is_none())
                || (fallback_if_all_zero && is_raw_mouse_backup_zero(b))
        }
    };
    if use_defaults {
        return (
            ("1".to_string(), "6".to_string(), "10".to_string()),
            [6, 10, 1],
        );
    }
    let b = backup.unwrap();
    let speed_str = b
        .mouse_speed
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1")
        .to_string();
    let t1_str = b
        .mouse_threshold1
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("6")
        .to_string();
    let t2_str = b
        .mouse_threshold2
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("10")
        .to_string();

    let speed_i = speed_str.parse::<i32>().unwrap_or(1).clamp(0, 2);
    let t1_i = t1_str.parse::<i32>().unwrap_or(6).clamp(0, 100);
    let t2_i = t2_str.parse::<i32>().unwrap_or(10).clamp(0, 100);
    ((speed_str, t1_str, t2_str), [t1_i, t2_i, speed_i])
}

// ---------------------------------------------------------------------------
// Native Windows implementation (Win32 FFI + System32 powercfg.exe)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use crate::backend::config::{decode_powershell_output, resolve_system32_binary};
    use crate::backend::types::CREATE_NO_WINDOW;
    use crate::backend::win_hw;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const HKEY_CURRENT_USER: usize = 0x8000_0001;
    const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;
    const REG_DWORD: u32 = 4;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_MORE_DATA: i32 = 234;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    const SPI_SETMOUSE: u32 = 0x0004;
    const SPIF_UPDATEINIFILE: u32 = 0x0001;
    const SPIF_SENDCHANGE: u32 = 0x0002;

    #[link(name = "advapi32")]
    extern "system" {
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

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lpModuleName: *const u8) -> *mut std::ffi::c_void;
        fn LoadLibraryExW(
            lpLibFileName: *const u16,
            hFile: *mut std::ffi::c_void,
            dwFlags: u32,
        ) -> *mut std::ffi::c_void;
        fn FreeLibrary(hLibModule: *mut std::ffi::c_void) -> i32;
        fn GetProcAddress(
            hModule: *mut std::ffi::c_void,
            lpProcName: *const u8,
        ) -> *mut std::ffi::c_void;
    }

    #[repr(C)]
    struct ToolhelpProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    type CreateToolhelp32SnapshotFn = unsafe extern "system" fn(u32, u32) -> isize;
    type Process32WalkFn = unsafe extern "system" fn(isize, *mut ToolhelpProcessEntry32W) -> i32;
    type CloseHandleFn = unsafe extern "system" fn(isize) -> i32;
    type SystemParametersInfoWFn =
        unsafe extern "system" fn(u32, u32, *mut std::ffi::c_void, u32) -> i32;

    fn to_wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn hive_handle(is_hklm: bool) -> usize {
        if is_hklm {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        }
    }

    fn open_key(is_hklm: bool, subkey: &str, access: u32) -> Option<usize> {
        let wide = to_wide(subkey);
        let mut hkey: usize = 0;
        let rc = unsafe {
            RegOpenKeyExW(
                hive_handle(is_hklm),
                wide.as_ptr(),
                0,
                access | KEY_WOW64_64KEY,
                &mut hkey,
            )
        };
        if rc == ERROR_SUCCESS {
            Some(hkey)
        } else {
            None
        }
    }

    fn create_or_open_key(is_hklm: bool, subkey: &str, access: u32) -> Option<usize> {
        let wide = to_wide(subkey);
        let mut hkey: usize = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                hive_handle(is_hklm),
                wide.as_ptr(),
                0,
                std::ptr::null(),
                0,
                access | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc == ERROR_SUCCESS {
            Some(hkey)
        } else {
            None
        }
    }

    fn read_dword_hkey(hkey: usize, name: &str) -> Option<u32> {
        let wname = to_wide(name);
        let mut rtype = 0u32;
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut rtype,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            )
        };
        if rc == ERROR_SUCCESS && rtype == REG_DWORD && size >= 4 {
            Some(val)
        } else {
            None
        }
    }

    fn read_dword(is_hklm: bool, subkey: &str, name: &str) -> Option<u32> {
        let hkey = open_key(is_hklm, subkey, KEY_QUERY_VALUE)?;
        let val = read_dword_hkey(hkey, name);
        unsafe { RegCloseKey(hkey) };
        val
    }

    fn write_dword_existing(is_hklm: bool, subkey: &str, name: &str, value: u32) -> bool {
        let Some(hkey) = open_key(is_hklm, subkey, KEY_SET_VALUE) else {
            return false;
        };
        let wname = to_wide(name);
        let bytes = value.to_le_bytes();
        let rc = unsafe {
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
        rc == ERROR_SUCCESS
    }

    fn write_dword_create(is_hklm: bool, subkey: &str, name: &str, value: u32) -> bool {
        let Some(hkey) = create_or_open_key(is_hklm, subkey, KEY_SET_VALUE) else {
            return false;
        };
        let wname = to_wide(name);
        let bytes = value.to_le_bytes();
        let rc = unsafe {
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
        rc == ERROR_SUCCESS
    }

    fn read_sz_hkey(hkey: usize, name: &str) -> Option<String> {
        let wname = to_wide(name);
        let mut rtype = 0u32;
        let mut size = 0u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut rtype,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if rc != ERROR_SUCCESS || (rtype != REG_SZ && rtype != REG_EXPAND_SZ) || size < 2 {
            return None;
        }
        let word_len = ((size as usize) + 1) / 2 + 1;
        let mut words = vec![0u16; word_len];
        let mut actual_cb = (word_len * 2) as u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut rtype,
                words.as_mut_ptr() as *mut u8,
                &mut actual_cb,
            )
        };
        if rc != ERROR_SUCCESS || (rtype != REG_SZ && rtype != REG_EXPAND_SZ) {
            return None;
        }
        let read_words = ((actual_cb as usize) / 2).min(words.len());
        let slice = &words[..read_words];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..end]))
    }

    fn read_sz(is_hklm: bool, subkey: &str, name: &str) -> Option<String> {
        let hkey = open_key(is_hklm, subkey, KEY_QUERY_VALUE)?;
        let val = read_sz_hkey(hkey, name);
        unsafe { RegCloseKey(hkey) };
        val
    }

    fn write_sz_create(is_hklm: bool, subkey: &str, name: &str, value: &str) -> bool {
        let Some(hkey) = create_or_open_key(is_hklm, subkey, KEY_SET_VALUE) else {
            return false;
        };
        let wname = to_wide(name);
        let wval = to_wide(value);
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                wname.as_ptr(),
                0,
                REG_SZ,
                wval.as_ptr() as *const u8,
                (wval.len() * 2) as u32,
            )
        };
        unsafe { RegCloseKey(hkey) };
        rc == ERROR_SUCCESS
    }

    fn delete_value(is_hklm: bool, subkey: &str, name: &str) -> bool {
        let Some(hkey) = open_key(is_hklm, subkey, KEY_SET_VALUE) else {
            return false;
        };
        let wname = to_wide(name);
        let rc = unsafe { RegDeleteValueW(hkey, wname.as_ptr()) };
        unsafe { RegCloseKey(hkey) };
        rc == ERROR_SUCCESS
    }

    fn enum_subkeys(is_hklm: bool, subkey: &str) -> Vec<String> {
        const MAX_CAP: u32 = 4096;
        let Some(hkey) = open_key(is_hklm, subkey, KEY_ENUMERATE_SUB_KEYS) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        let mut cap = 260u32;
        let mut buf = vec![0u16; cap as usize];
        loop {
            let mut len = cap;
            let rc = unsafe {
                RegEnumKeyExW(
                    hkey,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_MORE_DATA {
                if cap >= MAX_CAP {
                    idx += 1;
                    continue;
                }
                cap = cap.saturating_mul(2).min(MAX_CAP);
                buf.resize(cap as usize, 0);
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            let slice_len = (len as usize).min(buf.len());
            out.push(String::from_utf16_lossy(&buf[..slice_len]));
            idx += 1;
        }
        unsafe { RegCloseKey(hkey) };
        out
    }

    fn run_system32(binary: &str, args: &[&str]) -> Option<String> {
        let exe = resolve_system32_binary(binary)?;
        let out = Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            Some(decode_powershell_output(&out.stdout))
        } else {
            None
        }
    }

    fn read_active_power_scheme_guid() -> Option<String> {
        if let Some(raw) = read_sz(true, POWER_SCHEMES_ROOT, "ActivePowerScheme") {
            if let Some(guid) = extract_first_guid(&raw) {
                return Some(guid);
            }
        }
        let line = run_system32("powercfg.exe", &["/getactivescheme"])?;
        extract_first_guid(&line)
    }

    fn read_scheme_override_ac_dc(
        scheme_guid: &str,
        sub_guid: &str,
        setting_guid: &str,
    ) -> (Option<u32>, Option<u32>) {
        let subkey = format!(r"{POWER_SCHEMES_ROOT}\{scheme_guid}\{sub_guid}\{setting_guid}");
        let ac = read_dword(true, &subkey, "ACSettingIndex");
        let dc = read_dword(true, &subkey, "DCSettingIndex");
        (ac, dc)
    }

    fn apply_powercfg_ac_dc(
        scheme_guid: &str,
        sub_guid: &str,
        setting_guid: &str,
        value: u32,
    ) -> bool {
        let val_s = value.to_string();
        let ac_ok = run_system32(
            "powercfg.exe",
            &["/setacvalueindex", scheme_guid, sub_guid, setting_guid, &val_s],
        )
        .is_some();
        let dc_ok = run_system32(
            "powercfg.exe",
            &["/setdcvalueindex", scheme_guid, sub_guid, setting_guid, &val_s],
        )
        .is_some();
        ac_ok || dc_ok
    }

    fn restore_powercfg_ac_dc(
        scheme_guid: &str,
        sub_guid: &str,
        setting_guid: &str,
        prev_ac: Option<u32>,
        prev_dc: Option<u32>,
    ) -> bool {
        let (Some(sg), Some(sub), Some(set)) = (
            exact_clean_guid(scheme_guid),
            exact_clean_guid(sub_guid),
            exact_clean_guid(setting_guid),
        ) else {
            return false;
        };
        let override_subkey = format!(r"{POWER_SCHEMES_ROOT}\{sg}\{sub}\{set}");
        let mut changed = false;

        match prev_ac {
            Some(v) => {
                let vs = v.to_string();
                if run_system32("powercfg.exe", &["/setacvalueindex", &sg, &sub, &set, &vs])
                    .is_some()
                    || write_dword_existing(true, &override_subkey, "ACSettingIndex", v)
                {
                    changed = true;
                }
            }
            None => {
                if delete_value(true, &override_subkey, "ACSettingIndex") {
                    changed = true;
                }
            }
        }

        match prev_dc {
            Some(v) => {
                let vs = v.to_string();
                if run_system32("powercfg.exe", &["/setdcvalueindex", &sg, &sub, &set, &vs])
                    .is_some()
                    || write_dword_existing(true, &override_subkey, "DCSettingIndex", v)
                {
                    changed = true;
                }
            }
            None => {
                if delete_value(true, &override_subkey, "DCSettingIndex") {
                    changed = true;
                }
            }
        }
        changed
    }

    fn activate_current_power_scheme() {
        let _ = run_system32("powercfg.exe", &["/setactive", "scheme_current"]);
    }

    fn call_system_parameters_info_set_mouse(params: [i32; 3]) -> bool {
        unsafe {
            let mut loaded_owned = false;
            let mut h_user32 = GetModuleHandleA(b"user32.dll\0".as_ptr());
            if h_user32.is_null() {
                let dll_w = to_wide("user32.dll");
                h_user32 = LoadLibraryExW(
                    dll_w.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
                if h_user32.is_null() {
                    return false;
                }
                loaded_owned = true;
            }
            let proc = GetProcAddress(h_user32, b"SystemParametersInfoW\0".as_ptr());
            let ok = if !proc.is_null() {
                let spi_fn: SystemParametersInfoWFn = std::mem::transmute(proc);
                let mut local = params;
                spi_fn(
                    SPI_SETMOUSE,
                    0,
                    local.as_mut_ptr() as *mut std::ffi::c_void,
                    SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
                ) != 0
            } else {
                false
            };
            if loaded_owned {
                let _ = FreeLibrary(h_user32);
            }
            ok
        }
    }

    /// Queries whether Windows `Memory Compression` (`MemCompression`) kernel store process is active
    /// via dynamically loaded `CreateToolhelp32Snapshot` (zero PowerShell/WMI, zero extern clashes).
    pub fn is_mem_compression_process_active() -> bool {
        const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
        unsafe {
            let h_k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
            if h_k32.is_null() {
                return false;
            }
            let p_snap = GetProcAddress(h_k32, b"CreateToolhelp32Snapshot\0".as_ptr());
            let p_first = GetProcAddress(h_k32, b"Process32FirstW\0".as_ptr());
            let p_next = GetProcAddress(h_k32, b"Process32NextW\0".as_ptr());
            let p_close = GetProcAddress(h_k32, b"CloseHandle\0".as_ptr());
            if p_snap.is_null() || p_first.is_null() || p_next.is_null() || p_close.is_null() {
                return false;
            }
            let create_snap: CreateToolhelp32SnapshotFn = std::mem::transmute(p_snap);
            let proc_first: Process32WalkFn = std::mem::transmute(p_first);
            let proc_next: Process32WalkFn = std::mem::transmute(p_next);
            let close_handle: CloseHandleFn = std::mem::transmute(p_close);

            let snap = create_snap(TH32CS_SNAPPROCESS, 0);
            if snap == -1 || snap == 0 {
                return false;
            }
            let mut entry: ToolhelpProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ToolhelpProcessEntry32W>() as u32;
            let mut found = false;
            if proc_first(snap, &mut entry) != 0 {
                loop {
                    let end = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let name = String::from_utf16_lossy(&entry.sz_exe_file[..end]);
                    let trimmed = name.trim();
                    if trimmed.eq_ignore_ascii_case("Memory Compression")
                        || trimmed.eq_ignore_ascii_case("MemCompression")
                    {
                        found = true;
                        break;
                    }
                    entry = std::mem::zeroed();
                    entry.dw_size = std::mem::size_of::<ToolhelpProcessEntry32W>() as u32;
                    if proc_next(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            let _ = close_handle(snap);
            found
        }
    }

    fn discover_usb_power_target_subkeys() -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();

        // 1. Active USB Root Hubs under HKLM\SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\...\Device Parameters
        let root_hub_base = r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30";
        for inst in enum_subkeys(true, root_hub_base) {
            let dp_subkey = format!(r"{root_hub_base}\{inst}\Device Parameters");
            if let Some(h) = open_key(true, &dp_subkey, KEY_QUERY_VALUE) {
                unsafe { RegCloseKey(h) };
                keys.push(dp_subkey);
            }
        }

        // 2. USB Root Hub & xHCI controller class subkeys under Control\Class\{36fc...}\000x
        let usb_class_base =
            r"SYSTEM\CurrentControlSet\Control\Class\{36fc9e60-c465-11cf-8056-444553540000}";
        for sub in enum_subkeys(true, usb_class_base) {
            if sub.len() != 4 || !sub.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let rel = format!(r"{usb_class_base}\{sub}");
            let Some(h) = open_key(true, &rel, KEY_QUERY_VALUE) else {
                continue;
            };
            let desc = read_sz_hkey(h, "DriverDesc")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let matching = read_sz_hkey(h, "MatchingDeviceId")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let inf = read_sz_hkey(h, "InfPath")
                .unwrap_or_default()
                .to_ascii_lowercase();
            unsafe { RegCloseKey(h) };

            let is_emulated = desc.contains("emulated") || desc.contains("usbip");
            let is_xhci_or_hub = !is_emulated
                && (desc.contains("xhci")
                    || desc.contains("root hub")
                    || matching.contains("cc_0c0330")
                    || matching.contains("root_hub30")
                    || inf == "usbxhci.inf"
                    || inf == "usbhub3.inf");
            if is_xhci_or_hub {
                keys.push(rel);
            }
        }

        keys
    }

    fn is_nvidia_gpu_present() -> bool {
        if let Some(name) = win_hw::detect_gpu_name() {
            let low = name.to_ascii_lowercase();
            if low.contains("nvidia") || low.contains("geforce") {
                return true;
            }
        }
        let display_base =
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        for sub in enum_subkeys(true, display_base) {
            if sub.len() != 4 || !sub.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let rel = format!(r"{display_base}\{sub}");
            let Some(h) = open_key(true, &rel, KEY_QUERY_VALUE) else {
                continue;
            };
            let desc = read_sz_hkey(h, "DriverDesc")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let prov = read_sz_hkey(h, "ProviderName")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mid = read_sz_hkey(h, "MatchingDeviceId")
                .unwrap_or_default()
                .to_ascii_lowercase();
            unsafe { RegCloseKey(h) };
            if desc.contains("nvidia") || prov.contains("nvidia") || mid.contains("ven_10de") {
                return true;
            }
        }
        false
    }

    fn probe_nvidia_dxcache_dir() -> (Option<String>, Option<u64>) {
        let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
            return (None, None);
        };
        let base = PathBuf::from(local_app_data).join("NVIDIA");
        let candidates = [base.join("DXCache"), base.join("GLCache")];
        for dir in candidates {
            if !dir.is_dir() {
                continue;
            }
            let mut total_bytes: u64 = 0;
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten().take(4096) {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            total_bytes = total_bytes.saturating_add(meta.len());
                        }
                    }
                }
            }
            let mb = total_bytes / (1024 * 1024);
            return (Some(dir.to_string_lossy().into_owned()), Some(mb));
        }
        (None, None)
    }

    fn inspect_and_apply_nvidia_shader_cache(
        apply_changes: bool,
        lang: AppLanguage,
    ) -> NvidiaShaderRegBackup {
        if !is_nvidia_gpu_present() {
            return NvidiaShaderRegBackup {
                is_nvidia: false,
                applied: false,
                note: tr(
                    lang,
                    "No NVIDIA GPU detected; shader cache quota skipped.",
                    "Видеокарта NVIDIA не обнаружена; настройка кэша шейдеров пропущена.",
                )
                .to_string(),
                ..Default::default()
            };
        }

        let (cache_dir_path, cache_size_mb) = probe_nvidia_dxcache_dir();

        // Only touch an existing NVIDIA NVTweak key if an explicit shader cache DWORD already exists.
        // Never fabricate undocumented keys or modify binary nvdrsdb0.bin.
        for candidate_key in [NVIDIA_NVTWEAK_SERVICES_KEY, NVIDIA_NVTWEAK_SOFTWARE_KEY] {
            if let Some(hkey) = open_key(true, candidate_key, KEY_QUERY_VALUE) {
                let mut existing_val: Option<(&str, u32)> = None;
                for val_name in ["ShaderCacheMaxSize", "ShaderCacheSize"] {
                    if let Some(v) = read_dword_hkey(hkey, val_name) {
                        existing_val = Some((val_name, v));
                        break;
                    }
                }
                unsafe { RegCloseKey(hkey) };

                if let Some((val_name, prev)) = existing_val {
                    let applied = if apply_changes {
                        write_dword_existing(true, candidate_key, val_name, 10240)
                    } else {
                        false
                    };
                    return NvidiaShaderRegBackup {
                        is_nvidia: true,
                        applied,
                        is_hklm: true,
                        subkey: candidate_key.to_string(),
                        value_name: val_name.to_string(),
                        prev_value: Some(prev),
                        cache_dir_path,
                        cache_size_mb,
                        note: tr(
                            lang,
                            "NVIDIA NVTweak shader cache quota updated to 10 GB (reversible).",
                            "Квота кэша шейдеров NVIDIA NVTweak установлена на 10 ГБ (обратимо).",
                        )
                        .to_string(),
                    };
                }
            }
        }

        let size_note = match cache_size_mb {
            Some(mb) => match lang {
                AppLanguage::En => format!(
                    "NVIDIA DXCache active ({mb} MB). Modern NVIDIA drivers store the 10 GB quota in NVCP DRS (nvdrsdb0.bin kept untouched for driver safety)."
                ),
                AppLanguage::Ru => format!(
                    "NVIDIA DXCache активен ({mb} МБ). Современные драйверы NVIDIA хранят квоту 10 ГБ в профиле NVCP DRS (nvdrsdb0.bin не изменяется ради стабильности драйвера)."
                ),
            },
            None => tr(
                lang,
                "NVIDIA GPU detected; no safe registry shader-cache override exists on this driver branch (nvdrsdb0.bin kept untouched).",
                "Обнаружена NVIDIA GPU; безопасного ключа реестра квоты шейдеров в этой ветке драйвера нет (nvdrsdb0.bin не изменяется).",
            )
            .to_string(),
        };

        NvidiaShaderRegBackup {
            is_nvidia: true,
            applied: false,
            cache_dir_path,
            cache_size_mb,
            note: size_note,
            ..Default::default()
        }
    }

    fn read_live_raw_mouse_backup() -> RawMouseBackup {
        RawMouseBackup {
            mouse_speed: read_sz(false, HKCU_MOUSE_KEY, "MouseSpeed"),
            mouse_threshold1: read_sz(false, HKCU_MOUSE_KEY, "MouseThreshold1"),
            mouse_threshold2: read_sz(false, HKCU_MOUSE_KEY, "MouseThreshold2"),
        }
    }

    fn apply_mouse_registry_and_spi(
        speed: &str,
        t1: &str,
        t2: &str,
        spi_params: [i32; 3],
    ) -> bool {
        let r1 = write_sz_create(false, HKCU_MOUSE_KEY, "MouseSpeed", speed);
        let r2 = write_sz_create(false, HKCU_MOUSE_KEY, "MouseThreshold1", t1);
        let r3 = write_sz_create(false, HKCU_MOUSE_KEY, "MouseThreshold2", t2);
        let spi_ok = call_system_parameters_info_set_mouse(spi_params);
        (r1 && r2 && r3) || spi_ok
    }

    /// Captures a read-only snapshot of current storage/USB/memory/mouse settings before mutation,
    /// including clean scope flags before `save_active_state`.
    pub fn snapshot_storage_input_native(
        opts: &StorageInputApplyOptions,
        is_system: bool,
    ) -> StorageInputSnapshot {
        let mut snap = StorageInputSnapshot::default();
        let scheme = read_active_power_scheme_guid();
        snap.power_scheme_guid = scheme.clone();

        if opts.usb_selective_suspend_off {
            if let Some(ref sg) = scheme {
                let (ac, dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB_SELECTIVE_SUSPEND_GUID);
                snap.usb_power_ac_prev = ac;
                snap.usb_power_dc_prev = dc;

                let (lpm_ac, lpm_dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB3_LINK_PM_GUID);
                snap.usb3_link_pm_ac_prev = lpm_ac;
                snap.usb3_link_pm_dc_prev = lpm_dc;
            }
            for subkey in discover_usb_power_target_subkeys() {
                if let Some(hkey) = open_key(true, &subkey, KEY_QUERY_VALUE) {
                    for &val_name in USB_POWER_REG_VALUES {
                        let prev = read_dword_hkey(hkey, val_name);
                        snap.usb_reg_entries.push(UsbPowerRegBackup {
                            subkey: subkey.clone(),
                            value_name: val_name.to_string(),
                            prev_value: prev,
                        });
                    }
                    unsafe { RegCloseKey(hkey) };
                }
            }
            snap.usb_power_applied = scheme.is_some() || !snap.usb_reg_entries.is_empty();
        }

        if opts.nvme_latency_off {
            if let Some(ref sg) = scheme {
                for &(label, set_guid, _) in NVME_POWER_SETTINGS {
                    let (prev_ac, prev_dc) = read_scheme_override_ac_dc(sg, SUB_DISK_GUID, set_guid);
                    snap.nvme_power_entries.push(PowerSettingPairBackup {
                        label: label.to_string(),
                        scheme_guid: sg.clone(),
                        subgroup_guid: SUB_DISK_GUID.to_string(),
                        setting_guid: set_guid.to_string(),
                        prev_ac,
                        prev_dc,
                    });
                }
            }
        }

        if opts.nvidia_shader_cache_10gb {
            snap.nvidia_shader_cache_prev =
                Some(inspect_and_apply_nvidia_shader_cache(false, AppLanguage::En));
        }

        if opts.memory_compression_off_32gb {
            let total_ram = win_hw::total_ram_bytes().unwrap_or(0);
            if should_disable_memory_compression(total_ram) {
                snap.mm_prefetch_prev = read_dword(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch");
                snap.memory_compression_prev_sysmain_start =
                    read_dword(true, SYSMAIN_SERVICE_KEY, "Start");
                snap.memory_compression_applied = true;
            }
        }

        if opts.raw_mouse_1to1 && !is_system {
            snap.raw_mouse_prev = Some(read_live_raw_mouse_backup());
            snap.raw_mouse_applied = true;
        }

        snap
    }

    /// Snapshots and applies enabled Gaming Mode storage, USB 8000 Hz, NVMe APST,
    /// `>= 32 GB` Memory Compression, NVIDIA shader cache, and Raw Mouse 1:1 settings.
    pub fn apply_storage_input_gaming_native(
        opts: &StorageInputApplyOptions,
        is_system: bool,
        lang: AppLanguage,
    ) -> (StorageInputSnapshot, ActionResult) {
        apply_storage_input_with_baseline_native(opts, None, is_system, lang)
    }

    /// Applies enabled Gaming Mode storage, USB 8000 Hz, NVMe APST, `>= 32 GB` Memory Compression,
    /// NVIDIA shader cache, and Raw Mouse 1:1 settings while strictly preserving pre-captured `baseline`
    /// `prev_*` fields against intermediate mutations (`kernel_power_gpu` / `registry_tweaks` / re-enable).
    pub fn apply_storage_input_with_baseline_native(
        opts: &StorageInputApplyOptions,
        baseline: Option<&StorageInputSnapshot>,
        is_system: bool,
        lang: AppLanguage,
    ) -> (StorageInputSnapshot, ActionResult) {
        let mut live_snap = StorageInputSnapshot::default();
        let mut logs: Vec<(String, String)> = Vec::new();
        let mut need_powercfg_refresh = false;

        let scheme = read_active_power_scheme_guid();
        live_snap.power_scheme_guid = scheme.clone();

        // 1. USB 8000 Hz Selective Suspend & Root Hub / xHCI power management off.
        if opts.usb_selective_suspend_off {
            let mut usb_scheme_ok = false;
            if let Some(ref sg) = scheme {
                let (ac, dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB_SELECTIVE_SUSPEND_GUID);
                live_snap.usb_power_ac_prev = ac;
                live_snap.usb_power_dc_prev = dc;

                let (lpm_ac, lpm_dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB3_LINK_PM_GUID);
                live_snap.usb3_link_pm_ac_prev = lpm_ac;
                live_snap.usb3_link_pm_dc_prev = lpm_dc;

                let ok1 = apply_powercfg_ac_dc(sg, SUB_USB_GUID, USB_SELECTIVE_SUSPEND_GUID, 0);
                let ok2 = apply_powercfg_ac_dc(sg, SUB_USB_GUID, USB3_LINK_PM_GUID, 0);
                if ok1 || ok2 {
                    usb_scheme_ok = true;
                    need_powercfg_refresh = true;
                }
            }

            let mut usb_reg_applied = 0usize;
            for subkey in discover_usb_power_target_subkeys() {
                // Only modify keys that already exist.
                let Some(hkey_ro) = open_key(true, &subkey, KEY_QUERY_VALUE) else {
                    continue;
                };
                let mut prior_vals: Vec<(&str, Option<u32>)> =
                    Vec::with_capacity(USB_POWER_REG_VALUES.len());
                for &val_name in USB_POWER_REG_VALUES {
                    prior_vals.push((val_name, read_dword_hkey(hkey_ro, val_name)));
                }
                unsafe { RegCloseKey(hkey_ro) };

                for (val_name, prev_value) in prior_vals {
                    if write_dword_existing(true, &subkey, val_name, 0) {
                        live_snap.usb_reg_entries.push(UsbPowerRegBackup {
                            subkey: subkey.clone(),
                            value_name: val_name.to_string(),
                            prev_value,
                        });
                        usb_reg_applied += 1;
                    }
                }
            }

            live_snap.usb_power_applied = usb_scheme_ok || usb_reg_applied > 0;
            logs.push((
                "info".to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "USB 8000 Hz power tuning: Selective Suspend off, {usb_reg_applied} Root Hub / xHCI registry entries updated."
                    ),
                    AppLanguage::Ru => format!(
                        "Питание USB 8000 Гц: Selective Suspend отключён, обновлено {usb_reg_applied} параметров Root Hub / xHCI."
                    ),
                },
            ));
        }

        // 2. NVMe APST / Idle Timeout / Latency Tolerance off.
        if opts.nvme_latency_off {
            let mut nvme_applied = 0usize;
            if let Some(ref sg) = scheme {
                for &(label, set_guid, target_val) in NVME_POWER_SETTINGS {
                    let (prev_ac, prev_dc) = read_scheme_override_ac_dc(sg, SUB_DISK_GUID, set_guid);
                    if apply_powercfg_ac_dc(sg, SUB_DISK_GUID, set_guid, target_val) {
                        live_snap.nvme_power_entries.push(PowerSettingPairBackup {
                            label: label.to_string(),
                            scheme_guid: sg.clone(),
                            subgroup_guid: SUB_DISK_GUID.to_string(),
                            setting_guid: set_guid.to_string(),
                            prev_ac,
                            prev_dc,
                        });
                        nvme_applied += 1;
                        need_powercfg_refresh = true;
                    }
                }
            }
            logs.push((
                "info".to_string(),
                match lang {
                    AppLanguage::En => {
                        format!("NVMe / Disk APST power latency tuned ({nvme_applied} settings set to 0).")
                    }
                    AppLanguage::Ru => format!(
                        "NVMe / Disk APST и тайм-ауты простоя отключены ({nvme_applied} параметров -> 0)."
                    ),
                },
            ));
        }

        if need_powercfg_refresh {
            activate_current_power_scheme();
        }

        // 3. NVIDIA Shader Cache quota check / safe reversible override.
        if opts.nvidia_shader_cache_10gb {
            let nv = inspect_and_apply_nvidia_shader_cache(true, lang);
            logs.push(("info".to_string(), nv.note.clone()));
            live_snap.nvidia_shader_cache_prev = Some(nv);
        }

        // 4. Memory Compression / Superfetch off strictly on >= 32 GB class RAM.
        if opts.memory_compression_off_32gb {
            let total_ram = win_hw::total_ram_bytes().unwrap_or(0);
            let mem_comp_active = is_mem_compression_process_active();
            if should_disable_memory_compression(total_ram) {
                let prev_prefetch = read_dword(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch");
                let prev_sysmain = read_dword(true, SYSMAIN_SERVICE_KEY, "Start");
                live_snap.mm_prefetch_prev = prev_prefetch;
                live_snap.memory_compression_prev_sysmain_start = prev_sysmain;

                let pref_ok = write_dword_create(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch", 0);
                let sysmain_ok = if prev_sysmain.is_some() && prev_sysmain != Some(4) {
                    write_dword_existing(true, SYSMAIN_SERVICE_KEY, "Start", 4)
                } else {
                    false
                };
                live_snap.memory_compression_applied = pref_ok || sysmain_ok;
                logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => format!(
                            "RAM >= 32 GB verified: EnableSuperfetch=0 applied (MemCompression active now: {}).",
                            if mem_comp_active { "yes" } else { "no" }
                        ),
                        AppLanguage::Ru => format!(
                            "ОЗУ >= 32 ГБ подтверждено: EnableSuperfetch=0 применён (процесс MemCompression сейчас: {}).",
                            if mem_comp_active { "активен" } else { "не активен" }
                        ),
                    },
                ));
            } else {
                let gb = (total_ram as f64) / (1024.0 * 1024.0 * 1024.0);
                logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => format!(
                            "Memory Compression guard: skipped ({gb:.1} GB RAM < 32 GB threshold)."
                        ),
                        AppLanguage::Ru => format!(
                            "Защита сжатия памяти: пропущено ({gb:.1} ГБ ОЗУ < порога 32 ГБ)."
                        ),
                    },
                ));
            }
        }

        // 5. Esports Raw Mouse 1:1 (HKCU only when not running as SYSTEM).
        if opts.raw_mouse_1to1 && !is_system {
            let prev = read_live_raw_mouse_backup();
            live_snap.raw_mouse_prev = Some(prev);
            let ok = apply_mouse_registry_and_spi("0", "0", "0", [0, 0, 0]);
            live_snap.raw_mouse_applied = ok;
            logs.push((
                if ok { "info" } else { "warn" }.to_string(),
                if ok {
                    tr(
                        lang,
                        "Esports Raw Mouse 1:1 applied live via SystemParametersInfoW.",
                        "Киберспорт Raw Mouse 1:1 применён мгновенно через SystemParametersInfoW.",
                    )
                    .to_string()
                } else {
                    tr(
                        lang,
                        "Failed to apply Raw Mouse 1:1 via SystemParametersInfoW.",
                        "Не удалось применить Raw Mouse 1:1 через SystemParametersInfoW.",
                    )
                    .to_string()
                },
            ));
        }

        let merged_snap = merge_storage_input_with_baseline(baseline, live_snap);

        let summary = tr(
            lang,
            "Storage, USB 8000 Hz, and input gaming optimizations applied.",
            "Оптимизации хранилища NVMe, USB 8000 Гц и ввода применены.",
        )
        .to_string();

        (
            merged_snap,
            ActionResult {
                success: true,
                message: summary,
                log_entries: logs,
            },
        )
    }

    /// Restores storage, USB 8000 Hz, NVMe APST, Memory Compression, NVIDIA shader cache,
    /// and Raw Mouse 1:1 state from `StorageInputSnapshot`, honoring `RestoreScope` and `is_system`.
    pub fn restore_storage_input_native(
        snap: &StorageInputSnapshot,
        scope: RestoreScope,
        is_system: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        let run_system = matches!(scope, RestoreScope::All | RestoreScope::System);
        let run_user = !is_system && matches!(scope, RestoreScope::All | RestoreScope::User);

        let mut logs: Vec<(String, String)> = Vec::new();
        let mut need_powercfg_refresh = false;

        if run_system {
            // 1. Restore USB powercfg indices.
            let active_or_saved_scheme = snap
                .power_scheme_guid
                .as_deref()
                .and_then(exact_clean_guid)
                .or_else(read_active_power_scheme_guid);

            if snap.usb_power_applied
                || snap.usb_power_ac_prev.is_some()
                || snap.usb_power_dc_prev.is_some()
                || snap.usb3_link_pm_ac_prev.is_some()
                || snap.usb3_link_pm_dc_prev.is_some()
            {
                if let Some(ref sg) = active_or_saved_scheme {
                    if restore_powercfg_ac_dc(
                        sg,
                        SUB_USB_GUID,
                        USB_SELECTIVE_SUSPEND_GUID,
                        snap.usb_power_ac_prev,
                        snap.usb_power_dc_prev,
                    ) {
                        need_powercfg_refresh = true;
                    }
                    if restore_powercfg_ac_dc(
                        sg,
                        SUB_USB_GUID,
                        USB3_LINK_PM_GUID,
                        snap.usb3_link_pm_ac_prev,
                        snap.usb3_link_pm_dc_prev,
                    ) {
                        need_powercfg_refresh = true;
                    }
                }
            }

            // 2. Restore USB Root Hub / xHCI registry entries.
            let mut usb_restored = 0usize;
            for entry in &snap.usb_reg_entries {
                if !is_safe_usb_restore_target(&entry.subkey, &entry.value_name) {
                    continue;
                }
                let ok = match entry.prev_value {
                    Some(v) => write_dword_existing(true, &entry.subkey, &entry.value_name, v),
                    None => delete_value(true, &entry.subkey, &entry.value_name),
                };
                if ok {
                    usb_restored += 1;
                }
            }
            if usb_restored > 0 {
                logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => {
                            format!("Restored {usb_restored} USB Root Hub / xHCI power registry entries.")
                        }
                        AppLanguage::Ru => {
                            format!("Восстановлено {usb_restored} параметров питания USB Root Hub / xHCI.")
                        }
                    },
                ));
            }

            // 3. Restore NVMe / Disk powercfg indices.
            let mut nvme_restored = 0usize;
            for entry in &snap.nvme_power_entries {
                let scheme_ref = if !entry.scheme_guid.is_empty() {
                    Some(entry.scheme_guid.as_str())
                } else {
                    active_or_saved_scheme.as_deref()
                };
                if let Some(sg) = scheme_ref {
                    if restore_powercfg_ac_dc(
                        sg,
                        &entry.subgroup_guid,
                        &entry.setting_guid,
                        entry.prev_ac,
                        entry.prev_dc,
                    ) {
                        nvme_restored += 1;
                        need_powercfg_refresh = true;
                    }
                }
            }
            if nvme_restored > 0 {
                logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => {
                            format!("Restored {nvme_restored} NVMe / Disk power settings.")
                        }
                        AppLanguage::Ru => {
                            format!("Восстановлено {nvme_restored} параметров питания NVMe / дисков.")
                        }
                    },
                ));
            }

            if need_powercfg_refresh {
                activate_current_power_scheme();
            }

            // 4. Restore NVIDIA shader cache registry value (HKLM branch) if it was modified.
            if let Some(ref nv) = snap.nvidia_shader_cache_prev {
                if nv.applied && nv.is_hklm && is_safe_nvidia_restore_subkey(&nv.subkey) {
                    let ok = match nv.prev_value {
                        Some(v) => write_dword_existing(true, &nv.subkey, &nv.value_name, v),
                        None => delete_value(true, &nv.subkey, &nv.value_name),
                    };
                    if ok {
                        logs.push((
                            "info".to_string(),
                            tr(
                                lang,
                                "Restored NVIDIA NVTweak shader cache registry setting.",
                                "Восстановлен параметр кэша шейдеров NVIDIA NVTweak.",
                            )
                            .to_string(),
                        ));
                    }
                }
            }

            // 5. Restore Memory Compression / Superfetch / SysMain registry state.
            if snap.memory_compression_applied {
                match snap.mm_prefetch_prev {
                    Some(v) => {
                        let _ = write_dword_existing(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch", v);
                    }
                    None => {
                        let _ = delete_value(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch");
                    }
                }
                if let Some(prev_start) = snap.memory_compression_prev_sysmain_start {
                    let _ = write_dword_existing(true, SYSMAIN_SERVICE_KEY, "Start", prev_start);
                }
                logs.push((
                    "info".to_string(),
                    tr(
                        lang,
                        "Restored Superfetch / Memory Compression registry parameters.",
                        "Восстановлены параметры Superfetch и сжатия памяти.",
                    )
                    .to_string(),
                ));
            } else {
                // Backward-compatible restore if a snapshot populated prev fields directly.
                if let Some(v) = snap.mm_prefetch_prev {
                    let _ = write_dword_existing(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch", v);
                }
                if let Some(prev_start) = snap.memory_compression_prev_sysmain_start {
                    let _ = write_dword_existing(true, SYSMAIN_SERVICE_KEY, "Start", prev_start);
                }
            }
        }

        if run_user {
            if let Some(ref nv) = snap.nvidia_shader_cache_prev {
                if nv.applied && !nv.is_hklm && is_safe_nvidia_restore_subkey(&nv.subkey) {
                    match nv.prev_value {
                        Some(v) => {
                            let _ = write_dword_existing(false, &nv.subkey, &nv.value_name, v);
                        }
                        None => {
                            let _ = delete_value(false, &nv.subkey, &nv.value_name);
                        }
                    }
                }
            }

            if snap.raw_mouse_applied || snap.raw_mouse_prev.is_some() {
                let ((speed, t1, t2), spi_params) =
                    resolve_raw_mouse_restore_values(snap.raw_mouse_prev.as_ref(), false);
                let ok = apply_mouse_registry_and_spi(&speed, &t1, &t2, spi_params);
                logs.push((
                    if ok { "info" } else { "warn" }.to_string(),
                    tr(
                        lang,
                        "Restored user mouse pointer settings from gaming snapshot.",
                        "Восстановлены пользовательские параметры мыши из снимка.",
                    )
                    .to_string(),
                ));
            }
        }

        ActionResult {
            success: true,
            message: tr(
                lang,
                "Storage, USB, and input settings restored.",
                "Параметры хранилища, USB и ввода восстановлены.",
            )
            .to_string(),
            log_entries: logs,
        }
    }
}

#[cfg(target_os = "windows")]
pub use native::{
    apply_storage_input_gaming_native, apply_storage_input_with_baseline_native,
    is_mem_compression_process_active, restore_storage_input_native,
    snapshot_storage_input_native,
};

// ---------------------------------------------------------------------------
// Non-Windows stubs
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
pub fn is_mem_compression_process_active() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_storage_input_native(
    _opts: &StorageInputApplyOptions,
    _is_system: bool,
) -> StorageInputSnapshot {
    StorageInputSnapshot::default()
}

#[cfg(not(target_os = "windows"))]
pub fn apply_storage_input_with_baseline_native(
    _opts: &StorageInputApplyOptions,
    baseline: Option<&StorageInputSnapshot>,
    _is_system: bool,
    lang: AppLanguage,
) -> (StorageInputSnapshot, ActionResult) {
    (
        baseline.cloned().unwrap_or_default(),
        ActionResult {
            success: true,
            message: tr(
                lang,
                "Storage & input tuning skipped on non-Windows host.",
                "Оптимизация хранилища и ввода пропущена вне Windows.",
            )
            .to_string(),
            log_entries: Vec::new(),
        },
    )
}

#[cfg(not(target_os = "windows"))]
pub fn apply_storage_input_gaming_native(
    opts: &StorageInputApplyOptions,
    is_system: bool,
    lang: AppLanguage,
) -> (StorageInputSnapshot, ActionResult) {
    apply_storage_input_with_baseline_native(opts, None, is_system, lang)
}

#[cfg(not(target_os = "windows"))]
pub fn restore_storage_input_native(
    _snap: &StorageInputSnapshot,
    _scope: RestoreScope,
    _is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: true,
        message: tr(
            lang,
            "Storage & input restore skipped on non-Windows host.",
            "Восстановление хранилища и ввода пропущено вне Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Pure-logic unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn test_memory_compression_32gb_ram_guard_boundaries() {
        // Strictly disabled on <= 24 GB and anything under 30 GiB.
        assert!(!should_disable_memory_compression(0));
        assert!(!should_disable_memory_compression(8 * GIB));
        assert!(!should_disable_memory_compression(16 * GIB));
        assert!(!should_disable_memory_compression(24 * GIB));
        assert!(!should_disable_memory_compression(30 * GIB - 1));

        // Enabled on 32 GB class machines (including ~31.9 GiB after hardware reserve) and 64 GB+.
        assert!(should_disable_memory_compression(30 * GIB));
        let gib_31_9 = (31.9_f64 * (GIB as f64)) as u64;
        assert!(should_disable_memory_compression(gib_31_9));
        assert!(should_disable_memory_compression(32 * GIB));
        assert!(should_disable_memory_compression(64 * GIB));
    }

    #[test]
    fn test_storage_input_snapshot_json_roundtrip_and_defaults() {
        // Empty JSON object must deserialize cleanly thanks to #[serde(default)].
        let empty: StorageInputSnapshot =
            serde_json::from_str("{}").expect("deserialize empty StorageInputSnapshot");
        assert_eq!(empty, StorageInputSnapshot::default());

        let populated = StorageInputSnapshot {
            power_scheme_guid: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_string()),
            usb_power_applied: true,
            usb_power_ac_prev: Some(1),
            usb_power_dc_prev: Some(1),
            usb3_link_pm_ac_prev: Some(2),
            usb3_link_pm_dc_prev: None,
            usb_reg_entries: vec![UsbPowerRegBackup {
                subkey: r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\5&3b7c3fc6&0&0\Device Parameters".to_string(),
                value_name: "EnhancedPowerManagementEnabled".to_string(),
                prev_value: Some(1),
            }],
            nvme_power_entries: vec![PowerSettingPairBackup {
                label: "Primary NVMe Idle Timeout".to_string(),
                scheme_guid: "381b4222-f694-41f0-9685-ff5bb260df2e".to_string(),
                subgroup_guid: SUB_DISK_GUID.to_string(),
                setting_guid: "d639518a-e56d-4345-8af2-b9f32fb26109".to_string(),
                prev_ac: Some(100),
                prev_dc: None,
            }],
            nvidia_shader_cache_prev: Some(NvidiaShaderRegBackup {
                is_nvidia: true,
                applied: false,
                is_hklm: true,
                subkey: String::new(),
                value_name: String::new(),
                prev_value: None,
                cache_dir_path: Some(r"C:\Users\Player\AppData\Local\NVIDIA\DXCache".to_string()),
                cache_size_mb: Some(1420),
                note: "DXCache active".to_string(),
            }),
            memory_compression_applied: true,
            memory_compression_prev_sysmain_start: Some(2),
            mm_prefetch_prev: Some(3),
            raw_mouse_applied: true,
            raw_mouse_prev: Some(RawMouseBackup {
                mouse_speed: Some("1".to_string()),
                mouse_threshold1: Some("6".to_string()),
                mouse_threshold2: Some("10".to_string()),
            }),
        };

        let json = serde_json::to_string_pretty(&populated).expect("serialize snapshot");
        let roundtrip: StorageInputSnapshot =
            serde_json::from_str(&json).expect("deserialize snapshot");
        assert_eq!(roundtrip, populated);
    }

    #[test]
    fn test_storage_input_baseline_preservation_temp_dir() {
        let balanced = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let ultimate = "e9a42b02-d5df-448d-aa00-03f14749eb61";
        let usb_subkey =
            r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\5&3b7c3fc6&0&0\Device Parameters";

        let pre_baseline = StorageInputSnapshot {
            power_scheme_guid: Some(balanced.to_string()),
            usb_power_applied: true,
            usb_power_ac_prev: Some(1),
            usb_power_dc_prev: Some(1),
            usb3_link_pm_ac_prev: Some(2),
            usb3_link_pm_dc_prev: Some(2),
            usb_reg_entries: vec![UsbPowerRegBackup {
                subkey: usb_subkey.to_string(),
                value_name: "EnhancedPowerManagementEnabled".to_string(),
                prev_value: Some(1),
            }],
            nvme_power_entries: vec![PowerSettingPairBackup {
                label: "Primary NVMe Idle Timeout".to_string(),
                scheme_guid: balanced.to_string(),
                subgroup_guid: SUB_DISK_GUID.to_string(),
                setting_guid: "d639518a-e56d-4345-8af2-b9f32fb26109".to_string(),
                prev_ac: Some(100),
                prev_dc: Some(200),
            }],
            nvidia_shader_cache_prev: Some(NvidiaShaderRegBackup {
                is_nvidia: true,
                applied: false,
                is_hklm: true,
                subkey: NVIDIA_NVTWEAK_SERVICES_KEY.to_string(),
                value_name: "ShaderCacheMaxSize".to_string(),
                prev_value: Some(4096),
                cache_dir_path: None,
                cache_size_mb: None,
                note: "pre".to_string(),
            }),
            memory_compression_applied: true,
            memory_compression_prev_sysmain_start: Some(2),
            mm_prefetch_prev: Some(3),
            raw_mouse_applied: true,
            raw_mouse_prev: Some(RawMouseBackup {
                mouse_speed: Some("1".to_string()),
                mouse_threshold1: Some("6".to_string()),
                mouse_threshold2: Some("10".to_string()),
            }),
        };

        // Poisoned post-kernel_power_gpu / post-registry_tweaks / double-Enable snapshot.
        let poisoned_live = StorageInputSnapshot {
            power_scheme_guid: Some(ultimate.to_string()),
            usb_power_applied: true,
            usb_power_ac_prev: Some(0),
            usb_power_dc_prev: Some(0),
            usb3_link_pm_ac_prev: Some(0),
            usb3_link_pm_dc_prev: Some(0),
            usb_reg_entries: vec![
                UsbPowerRegBackup {
                    subkey: usb_subkey.to_string(),
                    value_name: "EnhancedPowerManagementEnabled".to_string(),
                    prev_value: Some(0),
                },
                UsbPowerRegBackup {
                    subkey: usb_subkey.to_string(),
                    value_name: "AllowIdleIrpInD3".to_string(),
                    prev_value: Some(0),
                },
            ],
            nvme_power_entries: vec![PowerSettingPairBackup {
                label: "Primary NVMe Idle Timeout".to_string(),
                scheme_guid: ultimate.to_string(),
                subgroup_guid: SUB_DISK_GUID.to_string(),
                setting_guid: "d639518a-e56d-4345-8af2-b9f32fb26109".to_string(),
                prev_ac: Some(0),
                prev_dc: Some(0),
            }],
            nvidia_shader_cache_prev: Some(NvidiaShaderRegBackup {
                is_nvidia: true,
                applied: true,
                is_hklm: true,
                subkey: NVIDIA_NVTWEAK_SERVICES_KEY.to_string(),
                value_name: "ShaderCacheMaxSize".to_string(),
                prev_value: Some(10240),
                cache_dir_path: None,
                cache_size_mb: None,
                note: "post".to_string(),
            }),
            memory_compression_applied: true,
            memory_compression_prev_sysmain_start: Some(4),
            mm_prefetch_prev: Some(0),
            raw_mouse_applied: true,
            raw_mouse_prev: Some(RawMouseBackup {
                mouse_speed: Some("0".to_string()),
                mouse_threshold1: Some("0".to_string()),
                mouse_threshold2: Some("0".to_string()),
            }),
        };

        let merged = merge_storage_input_with_baseline(Some(&pre_baseline), poisoned_live);
        assert_eq!(merged.power_scheme_guid.as_deref(), Some(balanced));
        assert_eq!(merged.usb_power_ac_prev, Some(1));
        assert_eq!(merged.usb_power_dc_prev, Some(1));
        assert_eq!(merged.usb3_link_pm_ac_prev, Some(2));
        assert_eq!(merged.usb_reg_entries[0].prev_value, Some(1));
        assert_eq!(merged.usb_reg_entries.len(), 2);
        assert_eq!(merged.nvme_power_entries.len(), 1);
        assert_eq!(merged.nvme_power_entries[0].scheme_guid, balanced);
        assert_eq!(merged.nvme_power_entries[0].prev_ac, Some(100));
        assert_eq!(merged.nvme_power_entries[0].prev_dc, Some(200));
        assert_eq!(
            merged.nvidia_shader_cache_prev.as_ref().and_then(|n| n.prev_value),
            Some(4096)
        );
        assert!(merged.nvidia_shader_cache_prev.as_ref().unwrap().applied);
        assert_eq!(merged.memory_compression_prev_sysmain_start, Some(2));
        assert_eq!(merged.mm_prefetch_prev, Some(3));
        assert_eq!(
            merged.raw_mouse_prev.as_ref().and_then(|m| m.mouse_speed.as_deref()),
            Some("1")
        );

        let dir = std::env::temp_dir().join(format!(
            "ugm_storage_baseline_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir created");
        let snap_file = dir.join("storage_baseline.json");
        crate::backend::types::write_json_no_bom(&snap_file, &merged).expect("write json");
        let reloaded: StorageInputSnapshot =
            serde_json::from_str(&std::fs::read_to_string(&snap_file).expect("read json"))
                .expect("parse json");
        assert_eq!(reloaded, merged);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_restore_guards_guid_and_raw_mouse_fallback() {
        assert_eq!(
            exact_clean_guid("{381B4222-F694-41F0-9685-FF5BB260DF2E}").as_deref(),
            Some("381b4222-f694-41f0-9685-ff5bb260df2e")
        );
        assert_eq!(exact_clean_guid("not-a-guid"), None);
        assert_eq!(
            exact_clean_guid("381b4222-f694-41f0-9685-ff5bb260df2e /extra"),
            None
        );

        assert!(is_safe_usb_restore_target(
            r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\5&1234&0&0\Device Parameters",
            "SelectiveSuspendEnabled"
        ));
        assert!(is_safe_usb_restore_target(
            r"SYSTEM\CurrentControlSet\Control\Class\{36fc9e60-c465-11cf-8056-444553540000}\0002",
            "EnhancedPowerManagementEnabled"
        ));
        assert!(!is_safe_usb_restore_target(
            r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters",
            "SelectiveSuspendEnabled"
        ));
        assert!(!is_safe_usb_restore_target(
            r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\..\Evil",
            "SelectiveSuspendEnabled"
        ));
        assert!(!is_safe_usb_restore_target(
            r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\5&1234&0&0\Device Parameters",
            "ArbitraryKey"
        ));

        // Raw mouse fallback when toggling off vs restoring snapshot
        let zero_backup = RawMouseBackup {
            mouse_speed: Some("0".to_string()),
            mouse_threshold1: Some("0".to_string()),
            mouse_threshold2: Some("0".to_string()),
        };
        assert!(is_raw_mouse_backup_zero(&zero_backup));
        assert_eq!(
            resolve_raw_mouse_restore_values(Some(&zero_backup), true),
            (("1".to_string(), "6".to_string(), "10".to_string()), [6, 10, 1])
        );
        assert_eq!(
            resolve_raw_mouse_restore_values(Some(&zero_backup), false),
            (("0".to_string(), "0".to_string(), "0".to_string()), [0, 0, 0])
        );
        assert_eq!(
            resolve_raw_mouse_restore_values(None, true),
            (("1".to_string(), "6".to_string(), "10".to_string()), [6, 10, 1])
        );
    }
}
