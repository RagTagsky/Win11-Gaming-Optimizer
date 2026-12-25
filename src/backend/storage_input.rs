//! Native storage, USB 8000 Hz power, memory compression (>= 32 GB), shader cache,
//! per-game AppCompatFlags (FSE / High-DPI), and instant Esports Raw Mouse 1:1 engine.
//!
//! Pure Rust + Win32 FFI (`advapi32` with `HKEY = usize`, dynamic `user32`/`kernel32`
//! symbol loading, and System32 `powercfg.exe` with `CREATE_NO_WINDOW`). Zero PowerShell/WMI.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::backend::startup_quarantine::RestoreScope;
use crate::backend::types::{tr, write_json_no_bom, ActionResult};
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

pub const APPCOMPAT_FSE_TOKEN: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";
pub const APPCOMPAT_HIGHDPI_TOKEN: &str = "HIGHDPIAWARE";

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
const HKCU_APPCOMPAT_LAYERS_KEY: &str =
    r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

const PROTECTED_SYSTEM_EXES: &[&str] = &[
    "system",
    "ntoskrnl.exe",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsm.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "explorer.exe",
    "sihost.exe",
    "taskhostw.exe",
    "logonui.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "dllhost.exe",
    "conhost.exe",
    "openconsole.exe",
    "windowsterminal.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "sgrmbroker.exe",
    "wmiprvse.exe",
    "trustedinstaller.exe",
    "tiworker.exe",
    "msiexec.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "regedit.exe",
    "rundll32.exe",
    "taskmgr.exe",
    "ultragamingmode.exe",
];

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

/// Live telemetry snapshot for Memory Compression eligibility and kernel state.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryCompressionStatus {
    #[serde(default)]
    pub total_ram_bytes: u64,
    #[serde(default)]
    pub eligible_32gb: bool,
    #[serde(default)]
    pub mem_compression_process_active: bool,
    #[serde(default)]
    pub enable_superfetch_reg: Option<u32>,
    #[serde(default)]
    pub sysmain_start_reg: Option<u32>,
}

/// Per-game `HKCU\...\AppCompatFlags\Layers` rule entry.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AppCompatGameRule {
    #[serde(default)]
    pub exe_path: String,
    #[serde(default)]
    pub exe_name: String,
    #[serde(default)]
    pub disable_fse: bool,
    #[serde(default)]
    pub high_dpi: bool,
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

/// Parses an `AppCompatFlags\Layers` string (e.g. `"~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE RUNASADMIN"`).
/// Returns `(disable_fse, high_dpi, other_preserved_tokens)`.
pub fn parse_appcompat_layer_flags(raw: &str) -> (bool, bool, Vec<String>) {
    let mut disable_fse = false;
    let mut high_dpi = false;
    let mut others: Vec<String> = Vec::new();

    for token in raw.split_ascii_whitespace() {
        let t = token.trim();
        if t.is_empty() || t == "~" {
            continue;
        }
        if t.eq_ignore_ascii_case(APPCOMPAT_FSE_TOKEN) {
            disable_fse = true;
        } else if t.eq_ignore_ascii_case(APPCOMPAT_HIGHDPI_TOKEN) {
            high_dpi = true;
        } else if !others.iter().any(|existing| existing.eq_ignore_ascii_case(t)) {
            others.push(t.to_string());
        }
    }
    (disable_fse, high_dpi, others)
}

/// Composes an updated `AppCompatFlags\Layers` flag string while preserving unrelated tokens.
/// Returns `None` when no tokens remain (indicating the registry value should be deleted).
pub fn compose_appcompat_layer_flags(
    existing: Option<&str>,
    disable_fse: bool,
    high_dpi: bool,
) -> Option<String> {
    let (_, _, others) = existing
        .map(parse_appcompat_layer_flags)
        .unwrap_or((false, false, Vec::new()));

    let mut tokens: Vec<String> = Vec::new();
    if disable_fse {
        tokens.push(APPCOMPAT_FSE_TOKEN.to_string());
    }
    if high_dpi {
        tokens.push(APPCOMPAT_HIGHDPI_TOKEN.to_string());
    }
    for tok in others {
        tokens.push(tok);
    }

    if tokens.is_empty() {
        None
    } else {
        Some(format!("~ {}", tokens.join(" ")))
    }
}

/// Validates a user-provided game executable path for `AppCompatFlags\Layers`.
/// Requires an absolute Windows drive path `X:\...` ending with `.exe`, rejects
/// path traversal, invalid characters, and Windows OS core binaries (`explorer.exe`,
/// `dwm.exe`, `csrss.exe`, `\Windows\System32\...`, etc.).
/// Returns `Ok((normalized_path, exe_name))`.
pub fn validate_game_exe_path(raw: &str) -> Result<(String, String), &'static str> {
    if raw.chars().any(|c| c.is_control() && c != '\t') {
        return Err("invalid_chars");
    }
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Err("empty_path");
    }
    if trimmed.len() > 320 {
        return Err("path_too_long");
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '*' | '?' | '<' | '>' | '|' | '"'))
    {
        return Err("invalid_chars");
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() < 8
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
    {
        return Err("not_absolute_drive_path");
    }
    if trimmed.contains('/') {
        return Err("forward_slash_not_allowed");
    }

    let rest = &trimmed[3..];
    if rest.contains(':') {
        return Err("unexpected_colon");
    }
    let segments: Vec<&str> = rest.split('\\').collect();
    if segments.is_empty()
        || segments
            .iter()
            .any(|seg| seg.is_empty() || *seg == "." || *seg == "..")
    {
        return Err("invalid_path_segment");
    }

    let exe_name = *segments.last().unwrap_or(&"");
    let exe_lower = exe_name.to_ascii_lowercase();
    if !exe_lower.ends_with(".exe") || exe_lower.len() <= 4 {
        return Err("not_exe_file");
    }

    if PROTECTED_SYSTEM_EXES
        .iter()
        .any(|blocked| blocked.eq_ignore_ascii_case(&exe_lower))
    {
        return Err("protected_system_binary");
    }

    let lower_full = trimmed.to_ascii_lowercase();
    if lower_full.contains(r"\windows\system32\")
        || lower_full.contains(r"\windows\syswow64\")
        || lower_full.contains(r"\windows\winsxs\")
        || lower_full.contains(r"\windows\servicing\")
    {
        return Err("protected_windows_directory");
    }

    Ok((trimmed.to_string(), exe_name.to_string()))
}

/// Builds realistic demo `AppCompatFlags\Layers` rules for `--demo-mode` and UI previews.
pub fn build_demo_appcompat_rules() -> Vec<AppCompatGameRule> {
    vec![
        AppCompatGameRule {
            exe_path: r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe".to_string(),
            exe_name: "cs2.exe".to_string(),
            disable_fse: true,
            high_dpi: true,
        },
        AppCompatGameRule {
            exe_path: r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe".to_string(),
            exe_name: "VALORANT-Win64-Shipping.exe".to_string(),
            disable_fse: true,
            high_dpi: true,
        },
        AppCompatGameRule {
            exe_path: r"C:\Program Files (x86)\Steam\steamapps\common\dota 2 beta\game\bin\win64\dota2.exe".to_string(),
            exe_name: "dota2.exe".to_string(),
            disable_fse: true,
            high_dpi: false,
        },
    ]
}

fn raw_mouse_backup_path(root: &Path) -> PathBuf {
    root.join("Backups").join("raw_mouse_backup.json")
}

fn format_path_validation_error(code: &str, lang: AppLanguage) -> String {
    match code {
        "empty_path" => tr(
            lang,
            "Specify a full path to the game .exe file.",
            "Укажите полный путь к .exe файлу игры.",
        )
        .to_string(),
        "not_absolute_drive_path" | "forward_slash_not_allowed" => tr(
            lang,
            "Path must be an absolute Windows drive path (e.g. C:\\Games\\cs2.exe).",
            "Путь должен быть абсолютным путём Windows с буквой диска (например, C:\\Games\\cs2.exe).",
        )
        .to_string(),
        "not_exe_file" => tr(
            lang,
            "Target file must end with .exe.",
            "Целевой файл должен иметь расширение .exe.",
        )
        .to_string(),
        "protected_system_binary" | "protected_windows_directory" => tr(
            lang,
            "Windows system binaries cannot be added to per-game AppCompatFlags.",
            "Системные файлы Windows защищены и не могут быть добавлены в AppCompatFlags.",
        )
        .to_string(),
        _ => tr(
            lang,
            "Invalid executable path format.",
            "Некорректный формат пути к исполняемому файлу.",
        )
        .to_string(),
    }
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
    const KEY_READ: u32 = 0x20019;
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
        fn RegEnumValueW(
            hKey: usize,
            dwIndex: u32,
            lpValueName: *mut u16,
            lpcchValueName: *mut u32,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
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

    pub fn query_memory_compression_status_native() -> MemoryCompressionStatus {
        let total_ram_bytes = win_hw::total_ram_bytes().unwrap_or(0);
        MemoryCompressionStatus {
            total_ram_bytes,
            eligible_32gb: should_disable_memory_compression(total_ram_bytes),
            mem_compression_process_active: is_mem_compression_process_active(),
            enable_superfetch_reg: read_dword(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch"),
            sysmain_start_reg: read_dword(true, SYSMAIN_SERVICE_KEY, "Start"),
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

    /// Returns `true` iff `MouseSpeed`, `MouseThreshold1`, and `MouseThreshold2` are all `"0"`.
    pub fn query_raw_mouse_1to1_active() -> bool {
        let cur = read_live_raw_mouse_backup();
        is_raw_mouse_backup_zero(&cur)
    }

    /// Instant standalone Esports Raw Mouse 1:1 toggle (no reboot / no logout required).
    pub fn set_raw_mouse_1to1_live_native(
        root: &Path,
        enable: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        let backup_file = raw_mouse_backup_path(root);

        if enable {
            let current = read_live_raw_mouse_backup();
            // Save original non-zero user mouse settings without overwriting an existing valid backup.
            if !is_raw_mouse_backup_zero(&current) {
                let existing_valid = std::fs::read_to_string(&backup_file)
                    .ok()
                    .and_then(|raw| {
                        serde_json::from_str::<RawMouseBackup>(raw.trim_start_matches('\u{feff}'))
                            .ok()
                    })
                    .map(|b| !is_raw_mouse_backup_zero(&b))
                    .unwrap_or(false);
                if !existing_valid {
                    if let Err(err) = write_json_no_bom(&backup_file, &current) {
                        return ActionResult {
                            success: false,
                            message: match lang {
                                AppLanguage::En => {
                                    format!("Failed to save raw mouse backup: {err}")
                                }
                                AppLanguage::Ru => {
                                    format!("Не удалось сохранить резервную копию мыши: {err}")
                                }
                            },
                            log_entries: Vec::new(),
                        };
                    }
                }
            }

            let ok = apply_mouse_registry_and_spi("0", "0", "0", [0, 0, 0]);
            ActionResult {
                success: ok,
                message: if ok {
                    tr(
                        lang,
                        "Esports Raw Mouse 1:1 enabled instantly (pointer acceleration off).",
                        "Киберспорт Raw Mouse 1:1 включён мгновенно (ускорение указателя отключено).",
                    )
                    .to_string()
                } else {
                    tr(
                        lang,
                        "Failed to apply Raw Mouse 1:1 settings.",
                        "Не удалось применить настройки Raw Mouse 1:1.",
                    )
                    .to_string()
                },
                log_entries: Vec::new(),
            }
        } else {
            let loaded_backup = std::fs::read_to_string(&backup_file).ok().and_then(|raw| {
                serde_json::from_str::<RawMouseBackup>(raw.trim_start_matches('\u{feff}')).ok()
            });
            let ((speed, t1, t2), spi_params) =
                resolve_raw_mouse_restore_values(loaded_backup.as_ref(), true);
            let ok = apply_mouse_registry_and_spi(&speed, &t1, &t2, spi_params);
            if ok {
                let _ = std::fs::remove_file(&backup_file);
            }
            ActionResult {
                success: ok,
                message: if ok {
                    tr(
                        lang,
                        "Original Windows mouse pointer settings restored instantly.",
                        "Исходные параметры указателя мыши Windows восстановлены мгновенно.",
                    )
                    .to_string()
                } else {
                    tr(
                        lang,
                        "Failed to restore mouse pointer settings.",
                        "Не удалось восстановить параметры указателя мыши.",
                    )
                    .to_string()
                },
                log_entries: Vec::new(),
            }
        }
    }

    /// Lists per-game rules from `HKCU\...\AppCompatFlags\Layers` that contain
    /// `DISABLEDXMAXIMIZEDWINDOWEDMODE` or `HIGHDPIAWARE`.
    pub fn list_per_game_appcompat_rules_native() -> Vec<AppCompatGameRule> {
        const MAX_NAME_CAP: u32 = 4096;
        const MAX_DATA_CAP: u32 = 32768;

        let Some(hkey) = open_key(false, HKCU_APPCOMPAT_LAYERS_KEY, KEY_READ) else {
            return Vec::new();
        };

        let mut rules = Vec::new();
        let mut idx = 0u32;
        let mut name_cap = 512u32;
        let mut data_cap = 2048u32;
        let mut name_buf = vec![0u16; name_cap as usize];
        let mut data_buf = vec![0u8; data_cap as usize];

        loop {
            let mut name_len = name_cap;
            let mut data_len = data_cap;
            let mut rtype = 0u32;
            let rc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    &mut rtype,
                    data_buf.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if rc == ERROR_MORE_DATA {
                let mut grew = false;
                if name_cap < MAX_NAME_CAP {
                    name_cap = name_cap.saturating_mul(2).min(MAX_NAME_CAP);
                    name_buf.resize(name_cap as usize, 0);
                    grew = true;
                }
                if data_cap < MAX_DATA_CAP {
                    data_cap = data_cap.saturating_mul(2).min(MAX_DATA_CAP);
                    data_buf.resize(data_cap as usize, 0);
                    grew = true;
                }
                if !grew {
                    idx += 1;
                }
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            idx += 1;
            if rtype != REG_SZ && rtype != REG_EXPAND_SZ {
                continue;
            }

            let exe_path = String::from_utf16_lossy(&name_buf[..(name_len as usize).min(name_buf.len())])
                .trim()
                .to_string();
            if exe_path.is_empty() {
                continue;
            }

            let byte_slice = &data_buf[..(data_len as usize).min(data_buf.len())];
            let units: Vec<u16> = byte_slice
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            let flags_str = String::from_utf16_lossy(&units[..end]);

            let (disable_fse, high_dpi, _) = parse_appcompat_layer_flags(&flags_str);
            if disable_fse || high_dpi {
                let exe_name = exe_path
                    .rsplit('\\')
                    .next()
                    .unwrap_or(&exe_path)
                    .to_string();
                rules.push(AppCompatGameRule {
                    exe_path,
                    exe_name,
                    disable_fse,
                    high_dpi,
                });
            }
        }
        unsafe { RegCloseKey(hkey) };

        rules.sort_by(|a, b| {
            a.exe_name
                .to_ascii_lowercase()
                .cmp(&b.exe_name.to_ascii_lowercase())
                .then_with(|| {
                    a.exe_path
                        .to_ascii_lowercase()
                        .cmp(&b.exe_path.to_ascii_lowercase())
                })
        });
        rules
    }

    /// Sets or updates per-game `DISABLEDXMAXIMIZEDWINDOWEDMODE` and `HIGHDPIAWARE`
    /// flags in `HKCU\...\AppCompatFlags\Layers`, preserving unrelated compatibility tokens.
    pub fn set_per_game_fse_rule_native(
        exe_path: &str,
        disable_fse: bool,
        high_dpi: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        let (normalized_path, exe_name) = match validate_game_exe_path(exe_path) {
            Ok(v) => v,
            Err(code) => {
                return ActionResult {
                    success: false,
                    message: format_path_validation_error(code, lang),
                    log_entries: Vec::new(),
                };
            }
        };

        let existing = read_sz(false, HKCU_APPCOMPAT_LAYERS_KEY, &normalized_path);
        match compose_appcompat_layer_flags(existing.as_deref(), disable_fse, high_dpi) {
            Some(composed) => {
                let ok = write_sz_create(
                    false,
                    HKCU_APPCOMPAT_LAYERS_KEY,
                    &normalized_path,
                    &composed,
                );
                ActionResult {
                    success: ok,
                    message: if ok {
                        match lang {
                            AppLanguage::En => {
                                format!("AppCompatFlags rule saved for {exe_name} ({composed}).")
                            }
                            AppLanguage::Ru => {
                                format!("Правило AppCompatFlags сохранено для {exe_name} ({composed}).")
                            }
                        }
                    } else {
                        tr(
                            lang,
                            "Failed to write HKCU AppCompatFlags\\Layers.",
                            "Не удалось записать HKCU AppCompatFlags\\Layers.",
                        )
                        .to_string()
                    },
                    log_entries: Vec::new(),
                }
            }
            None => {
                let _ = delete_value(false, HKCU_APPCOMPAT_LAYERS_KEY, &normalized_path);
                ActionResult {
                    success: true,
                    message: match lang {
                        AppLanguage::En => format!("AppCompatFlags rule cleared for {exe_name}."),
                        AppLanguage::Ru => format!("Правило AppCompatFlags удалено для {exe_name}."),
                    },
                    log_entries: Vec::new(),
                }
            }
        }
    }

    /// Removes `DISABLEDXMAXIMIZEDWINDOWEDMODE` and `HIGHDPIAWARE` for `exe_path`,
    /// deleting the registry value completely when no other compatibility tokens remain.
    pub fn remove_per_game_fse_rule_native(exe_path: &str, lang: AppLanguage) -> ActionResult {
        let trimmed = exe_path.trim().trim_matches('"').trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return ActionResult {
                success: false,
                message: format_path_validation_error("empty_path", lang),
                log_entries: Vec::new(),
            };
        }
        let exe_name = trimmed.rsplit('\\').next().unwrap_or(trimmed);
        let existing = read_sz(false, HKCU_APPCOMPAT_LAYERS_KEY, trimmed);
        match compose_appcompat_layer_flags(existing.as_deref(), false, false) {
            Some(remaining) => {
                let ok = write_sz_create(false, HKCU_APPCOMPAT_LAYERS_KEY, trimmed, &remaining);
                ActionResult {
                    success: ok,
                    message: match lang {
                        AppLanguage::En => format!(
                            "Removed FSE/DPI flags for {exe_name} (kept other tokens: {remaining})."
                        ),
                        AppLanguage::Ru => format!(
                            "Флаги FSE/DPI сняты для {exe_name} (сохранены прочие флаги: {remaining})."
                        ),
                    },
                    log_entries: Vec::new(),
                }
            }
            None => {
                let _ = delete_value(false, HKCU_APPCOMPAT_LAYERS_KEY, trimmed);
                ActionResult {
                    success: true,
                    message: match lang {
                        AppLanguage::En => format!("Removed AppCompatFlags rule for {exe_name}."),
                        AppLanguage::Ru => format!("Правило AppCompatFlags для {exe_name} удалено."),
                    },
                    log_entries: Vec::new(),
                }
            }
        }
    }

    /// Captures a read-only snapshot of current storage/USB/memory/mouse settings before mutation.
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
            }
        }

        if opts.raw_mouse_1to1 && !is_system {
            snap.raw_mouse_prev = Some(read_live_raw_mouse_backup());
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
        let mut snap = StorageInputSnapshot::default();
        let mut logs: Vec<(String, String)> = Vec::new();
        let mut need_powercfg_refresh = false;

        let scheme = read_active_power_scheme_guid();
        snap.power_scheme_guid = scheme.clone();

        // 1. USB 8000 Hz Selective Suspend & Root Hub / xHCI power management off.
        if opts.usb_selective_suspend_off {
            let mut usb_scheme_ok = false;
            if let Some(ref sg) = scheme {
                let (ac, dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB_SELECTIVE_SUSPEND_GUID);
                snap.usb_power_ac_prev = ac;
                snap.usb_power_dc_prev = dc;

                let (lpm_ac, lpm_dc) =
                    read_scheme_override_ac_dc(sg, SUB_USB_GUID, USB3_LINK_PM_GUID);
                snap.usb3_link_pm_ac_prev = lpm_ac;
                snap.usb3_link_pm_dc_prev = lpm_dc;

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
                        snap.usb_reg_entries.push(UsbPowerRegBackup {
                            subkey: subkey.clone(),
                            value_name: val_name.to_string(),
                            prev_value,
                        });
                        usb_reg_applied += 1;
                    }
                }
            }

            snap.usb_power_applied = usb_scheme_ok || usb_reg_applied > 0;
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
                        snap.nvme_power_entries.push(PowerSettingPairBackup {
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
            snap.nvidia_shader_cache_prev = Some(nv);
        }

        // 4. Memory Compression / Superfetch off strictly on >= 32 GB class RAM.
        if opts.memory_compression_off_32gb {
            let total_ram = win_hw::total_ram_bytes().unwrap_or(0);
            let mem_comp_active = is_mem_compression_process_active();
            if should_disable_memory_compression(total_ram) {
                let prev_prefetch = read_dword(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch");
                let prev_sysmain = read_dword(true, SYSMAIN_SERVICE_KEY, "Start");
                snap.mm_prefetch_prev = prev_prefetch;
                snap.memory_compression_prev_sysmain_start = prev_sysmain;

                let pref_ok = write_dword_create(true, PREFETCH_PARAMS_KEY, "EnableSuperfetch", 0);
                let sysmain_ok = if prev_sysmain.is_some() && prev_sysmain != Some(4) {
                    write_dword_existing(true, SYSMAIN_SERVICE_KEY, "Start", 4)
                } else {
                    false
                };
                snap.memory_compression_applied = pref_ok || sysmain_ok;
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
            snap.raw_mouse_prev = Some(prev);
            let ok = apply_mouse_registry_and_spi("0", "0", "0", [0, 0, 0]);
            snap.raw_mouse_applied = ok;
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

        let summary = tr(
            lang,
            "Storage, USB 8000 Hz, and input gaming optimizations applied.",
            "Оптимизации хранилища NVMe, USB 8000 Гц и ввода применены.",
        )
        .to_string();

        (
            snap,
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
    apply_storage_input_gaming_native, is_mem_compression_process_active,
    list_per_game_appcompat_rules_native, query_memory_compression_status_native,
    query_raw_mouse_1to1_active, remove_per_game_fse_rule_native, restore_storage_input_native,
    set_per_game_fse_rule_native, set_raw_mouse_1to1_live_native, snapshot_storage_input_native,
};

// ---------------------------------------------------------------------------
// Non-Windows stubs
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
pub fn is_mem_compression_process_active() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn query_memory_compression_status_native() -> MemoryCompressionStatus {
    MemoryCompressionStatus::default()
}

#[cfg(not(target_os = "windows"))]
pub fn query_raw_mouse_1to1_active() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn set_raw_mouse_1to1_live_native(
    _root: &Path,
    _enable: bool,
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: false,
        message: tr(
            lang,
            "Raw Mouse 1:1 is only available on Windows.",
            "Режим Raw Mouse 1:1 доступен только в Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn list_per_game_appcompat_rules_native() -> Vec<AppCompatGameRule> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn set_per_game_fse_rule_native(
    exe_path: &str,
    _disable_fse: bool,
    _high_dpi: bool,
    lang: AppLanguage,
) -> ActionResult {
    if let Err(code) = validate_game_exe_path(exe_path) {
        return ActionResult {
            success: false,
            message: format_path_validation_error(code, lang),
            log_entries: Vec::new(),
        };
    }
    ActionResult {
        success: false,
        message: tr(
            lang,
            "Per-game AppCompatFlags are only available on Windows.",
            "Параметры AppCompatFlags доступны только в Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn remove_per_game_fse_rule_native(_exe_path: &str, lang: AppLanguage) -> ActionResult {
    ActionResult {
        success: false,
        message: tr(
            lang,
            "Per-game AppCompatFlags are only available on Windows.",
            "Параметры AppCompatFlags доступны только в Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_storage_input_native(
    _opts: &StorageInputApplyOptions,
    _is_system: bool,
) -> StorageInputSnapshot {
    StorageInputSnapshot::default()
}

#[cfg(not(target_os = "windows"))]
pub fn apply_storage_input_gaming_native(
    _opts: &StorageInputApplyOptions,
    _is_system: bool,
    lang: AppLanguage,
) -> (StorageInputSnapshot, ActionResult) {
    (
        StorageInputSnapshot::default(),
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
    fn test_appcompat_flags_parser_and_composer() {
        assert_eq!(parse_appcompat_layer_flags(""), (false, false, Vec::new()));
        assert_eq!(
            parse_appcompat_layer_flags("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE"),
            (true, true, Vec::new())
        );
        assert_eq!(
            parse_appcompat_layer_flags(
                "~ RUNASADMIN disabledxmaximizedwindowedmode GDIDPISCALING"
            ),
            (
                true,
                false,
                vec!["RUNASADMIN".to_string(), "GDIDPISCALING".to_string()]
            )
        );

        // Fresh composition
        assert_eq!(
            compose_appcompat_layer_flags(None, true, true).as_deref(),
            Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE")
        );
        assert_eq!(
            compose_appcompat_layer_flags(None, true, false).as_deref(),
            Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE")
        );
        assert_eq!(compose_appcompat_layer_flags(None, false, false), None);

        // Preserves unrelated tokens on update and on removal of FSE/DPI
        assert_eq!(
            compose_appcompat_layer_flags(Some("~ RUNASADMIN WIN8RTM"), true, true).as_deref(),
            Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE RUNASADMIN WIN8RTM")
        );
        assert_eq!(
            compose_appcompat_layer_flags(
                Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE RUNASADMIN"),
                false,
                false
            )
            .as_deref(),
            Some("~ RUNASADMIN")
        );
        // Deletes value completely when no tokens remain
        assert_eq!(
            compose_appcompat_layer_flags(
                Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE"),
                false,
                false
            ),
            None
        );
    }

    #[test]
    fn test_game_exe_path_validator() {
        let (norm, name) = validate_game_exe_path(
            r#" "D:\SteamLibrary\steamapps\common\CS2\game\bin\win64\cs2.exe" "#,
        )
        .expect("valid game path");
        assert_eq!(
            norm,
            r"D:\SteamLibrary\steamapps\common\CS2\game\bin\win64\cs2.exe"
        );
        assert_eq!(name, "cs2.exe");

        // Reject invalid / non-absolute / non-exe / traversal paths
        assert!(validate_game_exe_path("").is_err());
        assert!(validate_game_exe_path("cs2.exe").is_err());
        assert!(validate_game_exe_path(r"\\server\share\cs2.exe").is_err());
        assert!(validate_game_exe_path(r"C:/Games/cs2.exe").is_err());
        assert!(validate_game_exe_path(r"C:\Games\..\cs2.exe").is_err());
        assert!(validate_game_exe_path(r"C:\Games\cs2.dll").is_err());
        assert!(validate_game_exe_path(r"C:\Games\.exe").is_err());
        assert!(validate_game_exe_path("C:\\Games\\cs2.exe\n").is_err());

        // Reject Windows system binaries and protected directories
        for forbidden in [
            r"C:\Windows\explorer.exe",
            r"C:\Windows\System32\dwm.exe",
            r"C:\Windows\System32\csrss.exe",
            r"C:\Windows\System32\lsass.exe",
            r"C:\Windows\SysWOW64\svchost.exe",
            r"C:\Games\explorer.exe",
            r"C:\Games\dwm.exe",
            r"C:\Games\csrss.exe",
            r"C:\Windows\System32\custom_game.exe",
            r"C:\Program Files\UltraGamingMode\UltraGamingMode.exe",
        ] {
            assert!(
                validate_game_exe_path(forbidden).is_err(),
                "must reject protected path: {forbidden}"
            );
        }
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

        let demo = build_demo_appcompat_rules();
        assert!(demo.len() >= 3);
        assert!(demo.iter().all(|r| validate_game_exe_path(&r.exe_path).is_ok()));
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
