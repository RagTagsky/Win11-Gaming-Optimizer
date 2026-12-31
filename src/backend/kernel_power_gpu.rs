use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::backend::registry_tweaks::GpuVendorKind;
#[cfg(target_os = "windows")]
use crate::backend::config::{decode_powershell_output, resolve_system32_binary};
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
// Serde helpers for PowerShell active_state.json signed REG_DWORD & null safety
// ---------------------------------------------------------------------------

pub(crate) fn json_value_to_opt_dword(val: &serde_json::Value) -> Result<Option<u32>, String> {
    match val {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u32::try_from(u)
                    .map(Some)
                    .map_err(|_| format!("DWORD out of u32 range: {u}"))
            } else if let Some(i) = n.as_i64() {
                if (i32::MIN as i64..=u32::MAX as i64).contains(&i) {
                    let word = if i < 0 { (i as i32) as u32 } else { i as u32 };
                    Ok(Some(word))
                } else {
                    Err(format!("signed DWORD out of 32-bit range: {i}"))
                }
            } else {
                Err("non-integer number for DWORD".to_string())
            }
        }
        other => Err(format!("expected integer or null for DWORD, got {other}")),
    }
}

fn deserialize_opt_dword<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    json_value_to_opt_dword(&val).map_err(serde::de::Error::custom)
}

fn deserialize_dword_map<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, Option<u32>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<BTreeMap<String, serde_json::Value>>::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    if let Some(raw) = opt {
        for (k, v) in raw {
            let parsed = json_value_to_opt_dword(&v).map_err(serde::de::Error::custom)?;
            out.insert(k, parsed);
        }
    }
    Ok(out)
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// ---------------------------------------------------------------------------
// active_state.json compatible snapshot structs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MultimediaSnapshot {
    #[serde(
        rename = "SystemProfile",
        default,
        deserialize_with = "deserialize_dword_map"
    )]
    pub system_profile: BTreeMap<String, Option<u32>>,
    #[serde(
        rename = "GamesTask",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub games_task: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NtfsSnapshot {
    #[serde(
        rename = "NtfsDisableLastAccessUpdate",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub ntfs_disable_last_access_update: Option<u32>,
    #[serde(
        rename = "NtfsDisable8dot3NameCreation",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub ntfs_disable_8dot3_name_creation: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelDpcSnapshot {
    #[serde(
        rename = "DisablePagingExecutive",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub disable_paging_executive: Option<u32>,
    #[serde(
        rename = "ThreadDpcEnable",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub thread_dpc_enable: Option<u32>,
    #[serde(
        rename = "Win32PrioritySeparation",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub win32_priority_separation: Option<u32>,
    #[serde(
        rename = "PowerThrottlingOff",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub power_throttling_off: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputBufferSnapshot {
    #[serde(
        rename = "MouseDataQueueSize",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub mouse_data_queue_size: Option<u32>,
    #[serde(
        rename = "KeyboardDataQueueSize",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub keyboard_data_queue_size: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BcdeditSnapshot {
    #[serde(rename = "DynamicTick", default)]
    pub dynamic_tick: Option<String>,
    #[serde(rename = "TscSyncPolicy", default)]
    pub tsc_sync_policy: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HagsSnapshot {
    #[serde(
        rename = "HwSchMode",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub hw_sch_mode: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuMsiSnapshot {
    #[serde(
        rename = "PNPDeviceID",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub pnp_device_id: String,
    #[serde(
        rename = "DeviceName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub device_name: String,
    #[serde(
        rename = "Vendor",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub vendor: String,
    #[serde(
        rename = "BasePath",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub base_path: String,
    #[serde(
        rename = "MSISupported",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub msi_supported: Option<u32>,
    #[serde(
        rename = "DevicePriority",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub device_priority: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmdUlpsEntry {
    #[serde(
        rename = "SubKeyName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub sub_key_name: String,
    #[serde(
        rename = "Path",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub path: String,
    #[serde(rename = "DriverDesc", default)]
    pub driver_desc: Option<String>,
    #[serde(
        rename = "EnableUlps",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub enable_ulps: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerLatencySettingEntry {
    #[serde(
        rename = "Name",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub name: String,
    #[serde(
        rename = "Sub",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub sub: String,
    #[serde(
        rename = "Setting",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub setting: String,
    #[serde(
        rename = "Original",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub original: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerLatencySnapshot {
    #[serde(
        rename = "SchemeGuid",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub scheme_guid: String,
    #[serde(
        rename = "Settings",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub settings: Vec<PowerLatencySettingEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KernelPowerGpuBundle {
    #[serde(rename = "PowerScheme", alias = "power_scheme", default)]
    pub power_scheme: Option<String>,
    #[serde(
        rename = "CoreParkingMinCores",
        alias = "core_parking_min",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub core_parking_min: Option<u32>,
    #[serde(
        rename = "ProcessorThrottleMin",
        alias = "proc_throttle_min",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub proc_throttle_min: Option<u32>,
    #[serde(rename = "PowerLatencyConfig", alias = "power_latency", default)]
    pub power_latency: Option<PowerLatencySnapshot>,
    #[serde(
        rename = "MultimediaConfig",
        alias = "multimedia",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub multimedia: MultimediaSnapshot,
    #[serde(
        rename = "NTFSConfig",
        alias = "ntfs",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ntfs: NtfsSnapshot,
    #[serde(
        rename = "KernelDpcConfig",
        alias = "kernel_dpc",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub kernel_dpc: KernelDpcSnapshot,
    #[serde(
        rename = "InputBufferConfig",
        alias = "input_buffer",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub input_buffer: InputBufferSnapshot,
    #[serde(
        rename = "BcdeditConfig",
        alias = "bcdedit",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub bcdedit: BcdeditSnapshot,
    #[serde(
        rename = "HagsConfig",
        alias = "hags",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub hags: HagsSnapshot,
    #[serde(rename = "MSIConfig", alias = "gpu_msi", default)]
    pub gpu_msi: Option<GpuMsiSnapshot>,
    #[serde(
        rename = "UlpsConfig",
        alias = "amd_ulps",
        default,
        deserialize_with = "deserialize_null_default"
    )]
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

/// Exact validation that `s` is a standalone GUID (with or without `{...}` braces),
/// returning its canonical lowercase bare `8-4-4-4-12` string.
pub(crate) fn exact_clean_guid(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let bare = if let Some(inner) = trimmed.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        inner
    } else if trimmed.contains('{') || trimmed.contains('}') {
        return None;
    } else {
        trimmed
    };
    if bare.len() != 36 {
        return None;
    }
    try_guid_at(bare.as_bytes(), 0)
}

/// Detect whether the active scheme is already a high-performance scheme.
pub fn is_already_high_perf_scheme(guid: Option<&str>, raw_line: &str) -> bool {
    if let Some(g) = guid.and_then(exact_clean_guid) {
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
    let normalized_ws = raw_line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    NEEDLES.iter().any(|n| normalized_ws.contains(n))
}

/// Locale-independent `powercfg /q <scheme> <sub> <setting>` AC index parser.
/// In `powercfg /q` output, the last two `: 0x<hex>` lines are always AC followed by DC.
pub fn parse_powercfg_query_ac_index(output: &str) -> Option<u32> {
    let mut hex_vals = Vec::new();
    for line in output.lines() {
        let Some((_, rhs)) = line.rsplit_once(':') else {
            continue;
        };
        let tok = rhs.trim();
        let Some(hex_str) = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")) else {
            continue;
        };
        let digits: String = hex_str
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if !digits.is_empty() {
            if let Ok(val) = u32::from_str_radix(&digits, 16) {
                hex_vals.push(val);
            }
        }
    }
    if hex_vals.len() >= 2 {
        Some(hex_vals[hex_vals.len() - 2])
    } else {
        None
    }
}

/// Parse `bcdedit` output for the dynamic tick / TSC sync policy values.
pub fn parse_bcdedit_timers(output: &str) -> BcdeditSnapshot {
    let mut snap = BcdeditSnapshot::default();
    for line in output.lines() {
        let lower = line.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("disabledynamictick") {
            if rest.starts_with(char::is_whitespace) {
                let val = rest.trim().to_string();
                if !val.is_empty() {
                    snap.dynamic_tick = Some(val);
                }
            }
        } else if let Some(rest) = lower.strip_prefix("tscsyncpolicy") {
            if rest.starts_with(char::is_whitespace) {
                let val = rest.trim().to_string();
                if !val.is_empty() {
                    snap.tsc_sync_policy = Some(val);
                }
            }
        }
    }
    snap
}

/// CRITICAL RYZEN/QPC GUARD: never re-inflict harmful timer settings from an
/// old poisoned snapshot. Returns the safe values to re-apply (or `None` when
/// the caller must run `bcdedit /deletevalue <name>` instead).
pub fn sanitize_bcdedit_restore(
    snap: &BcdeditSnapshot,
) -> (Option<&'static str>, Option<&'static str>) {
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
pub fn compute_hags_target_dword(
    vendor: GpuVendorKind,
    current_hw_sch_mode: Option<u32>,
) -> Option<u32> {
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
pub fn sanitize_hags_restore_dword(
    vendor: GpuVendorKind,
    snap_hw_sch_mode: Option<u32>,
) -> Option<u32> {
    if vendor == GpuVendorKind::Amd && snap_hw_sch_mode == Some(2) {
        return Some(1);
    }
    snap_hw_sch_mode
}

/// Ranks a PCI display adapter so dedicated GPUs (NVIDIA, dedicated Radeon, Intel Arc)
/// always outrank integrated APU/iGPUs (`AMD Radeon(TM) Graphics`, `Vega * Mobile`,
/// Intel `UHD` / `HD` / `Iris`), matching `Select-PrimaryGamingGpu` in `SystemOptimizer.ps1`.
pub(crate) fn gpu_candidate_rank(pnp_dev: &str, device_name: &str) -> u8 {
    let upper_dev = pnp_dev.to_ascii_uppercase();
    let lower_name = device_name.trim().to_ascii_lowercase();
    if lower_name.contains("basic")
        || lower_name.contains("virtual")
        || lower_name.contains("remote")
        || lower_name.contains("parsec")
        || lower_name.contains("indirect")
    {
        return 0;
    }
    if upper_dev.contains("VEN_10DE") {
        return 6;
    }
    if upper_dev.contains("VEN_1002") {
        let is_vega_mobile = lower_name.contains("vega ")
            && lower_name.contains(" mobile");
        let is_amd_igpu = lower_name == "amd radeon(tm) graphics"
            || lower_name == "amd radeon graphics"
            || is_vega_mobile;
        return if is_amd_igpu { 3 } else { 5 };
    }
    if upper_dev.contains("VEN_8086") {
        let is_intel_dgpu = lower_name.contains("arc")
            || (!lower_name.is_empty()
                && !lower_name.contains("hd graphics")
                && !lower_name.contains("uhd graphics")
                && !lower_name.contains("iris"));
        return if is_intel_dgpu { 4 } else { 2 };
    }
    1
}

/// Validates and normalizes `GpuMsiSnapshot.base_path` (accepting both PowerShell canonical
/// `HKLM:\SYSTEM\CurrentControlSet\Enum\PCI\<dev>\<inst>\Device Parameters\Interrupt Management`
/// and bare `SYSTEM\CurrentControlSet\Enum\PCI\<dev>\<inst>`) into a clean `HKLM`-relative
/// `...\Device Parameters\Interrupt Management` subkey path. Rejects any path traversal.
pub(crate) fn validated_interrupt_mgmt_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.contains("..") || trimmed.contains(['/', '\r', '\n']) {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let rel = if bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"HKLM:\\") {
        trimmed[6..].trim_start_matches('\\')
    } else if bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"HKLM:") {
        trimmed[5..].trim_start_matches('\\')
    } else {
        trimmed.trim_start_matches('\\')
    };
    let rel = rel.trim_end_matches('\\');
    let prefix = r"SYSTEM\CurrentControlSet\Enum\PCI\";
    let rel_bytes = rel.as_bytes();
    if rel_bytes.len() <= prefix.len()
        || !rel_bytes[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        return None;
    }
    let suffix = r"\Device Parameters\Interrupt Management";
    let inst_rel = if rel_bytes.len() > suffix.len()
        && rel_bytes[rel_bytes.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
    {
        &rel[..rel_bytes.len() - suffix.len()]
    } else {
        rel
    };
    let tail = &inst_rel[prefix.len()..];
    let parts: Vec<&str> = tail.split('\\').collect();
    if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    Some(format!(r"{}\Device Parameters\Interrupt Management", inst_rel))
}

/// Validates and normalizes `AmdUlpsEntry.path` (`HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-...}\0000`)
/// into a clean `HKLM`-relative subkey path. Rejects traversal or non-4-digit display class keys.
pub(crate) fn validated_display_class_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.contains("..") || trimmed.contains(['/', '\r', '\n']) {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let rel = if bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"HKLM:\\") {
        trimmed[6..].trim_start_matches('\\')
    } else if bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"HKLM:") {
        trimmed[5..].trim_start_matches('\\')
    } else {
        trimmed.trim_start_matches('\\')
    };
    let rel = rel.trim_end_matches('\\');
    let prefix = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\";
    let rel_bytes = rel.as_bytes();
    if rel_bytes.len() != prefix.len() + 4
        || !rel_bytes[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        return None;
    }
    let sub = &rel[prefix.len()..];
    if !sub.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(rel.to_string())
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
    const REG_EXPAND_SZ: u32 = 2;
    const REG_DWORD: u32 = 4;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_MORE_DATA: i32 = 234;

    const POWER_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
    const POWER_SETTINGS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings";
    const SYSTEM_PROFILE_ROOT: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const FILESYSTEM_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\FileSystem";
    const MEM_MGMT_ROOT: &str =
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    const KERNEL_SESSION_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
    const PRIORITY_CONTROL_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
    const POWER_THROTTLING_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling";
    const GRAPHICS_DRIVERS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    const PCI_ENUM_ROOT: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
    const CLASS_GUID_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Class";
    const INTERRUPT_MGMT_SUFFIX: &str = r"Device Parameters\Interrupt Management";
    const MSI_PROPS_SUBKEY: &str = "MessageSignaledInterruptProperties";
    const AFFINITY_POLICY_SUBKEY: &str = "Affinity Policy";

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

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_key(path: &str, write: bool) -> Option<usize> {
        let wide = to_wide(path);
        let sam = (if write { KEY_WRITE } else { KEY_READ }) | KEY_WOW64_64KEY;
        let mut hkey: usize = 0;
        let status =
            unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide.as_ptr(), 0, sam, &mut hkey) };
        if status == ERROR_SUCCESS {
            Some(hkey)
        } else {
            None
        }
    }

    fn create_or_open_key_writable(path: &str) -> Option<usize> {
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
        let mut data_type = 0u32;
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut data_type,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if status == ERROR_SUCCESS && data_type == REG_DWORD && size >= 4 {
            Some(val)
        } else {
            None
        }
    }

    fn write_dword(path: &str, name: &str, value: u32) -> bool {
        let Some(hkey) = create_or_open_key_writable(path) else {
            return false;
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

    fn write_dword_existing_key(path: &str, name: &str, value: u32) -> bool {
        let Some(hkey) = open_key(path, true) else {
            return false;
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
        let mut data_type = 0u32;
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut data_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS
            || (data_type != REG_SZ && data_type != REG_EXPAND_SZ)
            || size < 2
        {
            unsafe { RegCloseKey(hkey) };
            return None;
        }
        let word_len = ((size as usize) + 1) / 2 + 1;
        let mut words = vec![0u16; word_len];
        let mut actual_cb = (word_len * 2) as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut data_type,
                words.as_mut_ptr() as *mut u8,
                &mut actual_cb,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if status != ERROR_SUCCESS || (data_type != REG_SZ && data_type != REG_EXPAND_SZ) {
            return None;
        }
        let read_words = ((actual_cb as usize) / 2).min(words.len());
        let slice = &words[..read_words];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..end]))
    }

    fn write_sz(path: &str, name: &str, value: &str) -> bool {
        let Some(hkey) = create_or_open_key_writable(path) else {
            return false;
        };
        let wname = to_wide(name);
        let wvalue = to_wide(value);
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
        let Some(hkey) = open_key(path, true) else {
            return false;
        };
        let wname = to_wide(name);
        let status = unsafe { RegDeleteValueW(hkey, wname.as_ptr()) };
        unsafe { RegCloseKey(hkey) };
        status == ERROR_SUCCESS
    }

    fn has_subkey(path: &str) -> bool {
        if let Some(hkey) = open_key(path, false) {
            unsafe { RegCloseKey(hkey) };
            true
        } else {
            false
        }
    }

    fn enum_subkeys(path: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(hkey) = open_key(path, false) else {
            return out;
        };
        let mut index = 0u32;
        let mut name = vec![0u16; 260];
        loop {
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
            if status == ERROR_MORE_DATA {
                const MAX_NAME_CHARS: usize = 16384;
                if name.len() < MAX_NAME_CHARS {
                    name.resize((name.len() * 2).min(MAX_NAME_CHARS), 0);
                    continue;
                }
                index += 1;
                continue;
            }
            if status != ERROR_SUCCESS {
                break;
            }
            let slice = &name[..(name_len as usize).min(name.len())];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            out.push(String::from_utf16_lossy(&slice[..end]));
            index += 1;
        }
        unsafe { RegCloseKey(hkey) };
        out
    }

    fn run_hidden(program: &str, args: &[&str]) -> Option<String> {
        let path = resolve_system32_binary(program)?;
        let out = Command::new(path)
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

    fn read_active_scheme_guid() -> Option<String> {
        if let Some(raw) = read_sz(POWER_ROOT, "ActivePowerScheme") {
            if let Some(g) = extract_first_guid(&raw) {
                return Some(g);
            }
        }
        let line = run_hidden("powercfg.exe", &["/getactivescheme"])?;
        extract_first_guid(&line)
    }

    fn active_scheme_description(active_guid: Option<&str>) -> String {
        let mut desc = run_hidden("powercfg.exe", &["/getactivescheme"]).unwrap_or_default();
        if let Some(g) = active_guid.and_then(exact_clean_guid) {
            let scheme_key = format!(r"{}\{}", POWER_ROOT, g);
            if let Some(friendly) = read_sz(&scheme_key, "FriendlyName") {
                desc.push(' ');
                desc.push_str(&friendly);
            }
        }
        desc
    }

    fn set_active_scheme(guid: &str) -> bool {
        let Some(clean) = exact_clean_guid(guid) else {
            return false;
        };
        run_hidden("powercfg.exe", &["/setactive", &clean]).is_some()
    }

    /// Mirrors `Enable-UltimatePerformance` in `Core/SystemOptimizer.ps1`:
    /// retains any active tuned high-perf plan, otherwise searches `powercfg /list`
    /// for an existing Ultimate / Максимальная scheme, unlocks Ultimate Performance
    /// via `powercfg /duplicatescheme` if missing, or falls back to High Performance.
    fn activate_gaming_power_scheme() {
        let current = read_active_scheme_guid();
        if is_already_high_perf_scheme(current.as_deref(), "") {
            return;
        }
        let active_desc = active_scheme_description(current.as_deref());
        if is_already_high_perf_scheme(current.as_deref(), &active_desc) {
            return;
        }

        let list_out = run_hidden("powercfg.exe", &["/list"]).unwrap_or_default();
        let mut target_guid: Option<String> = None;

        for line in list_out.lines() {
            let lower = line.to_lowercase();
            if lower.contains("ultimate") || lower.contains("максимальная") {
                if let Some(g) = extract_first_guid(line) {
                    target_guid = Some(g);
                    break;
                }
            }
        }
        if target_guid.is_none() && list_out.to_ascii_lowercase().contains(ULTIMATE_GUID) {
            target_guid = Some(ULTIMATE_GUID.to_string());
        }
        if target_guid.is_none() {
            if let Some(dup_out) =
                run_hidden("powercfg.exe", &["/duplicatescheme", ULTIMATE_GUID])
            {
                target_guid = extract_first_guid(&dup_out);
            }
        }
        if target_guid.is_none() && list_out.to_ascii_lowercase().contains(HIGH_PERF_GUID) {
            target_guid = Some(HIGH_PERF_GUID.to_string());
        }

        if let Some(target) = target_guid {
            if set_active_scheme(&target) {
                return;
            }
        }
        if !set_active_scheme(ULTIMATE_GUID) {
            let _ = set_active_scheme(HIGH_PERF_GUID);
        }
    }

    fn read_ac_index(scheme: &str, sub: &str, setting: &str) -> Option<u32> {
        let scheme_g = exact_clean_guid(scheme)?;
        let sub_g = exact_clean_guid(sub)?;
        let set_g = exact_clean_guid(setting)?;

        let direct = format!(r"{}\{}\{}\{}", POWER_ROOT, scheme_g, sub_g, set_g);
        if let Some(v) = read_dword(&direct, "ACSettingIndex") {
            return Some(v);
        }
        let fallback = format!(
            r"{}\{}\{}\DefaultPowerSchemeValues\{}",
            POWER_SETTINGS_ROOT, sub_g, set_g, scheme_g
        );
        if let Some(v) = read_dword(&fallback, "ACSettingIndex") {
            return Some(v);
        }
        let q_out = run_hidden("powercfg.exe", &["/q", &scheme_g, &sub_g, &set_g])?;
        parse_powercfg_query_ac_index(&q_out)
    }

    fn set_ac_index(scheme: &str, sub: &str, setting: &str, value: u32) -> bool {
        let (Some(scheme_g), Some(sub_g), Some(set_g)) = (
            exact_clean_guid(scheme),
            exact_clean_guid(sub),
            exact_clean_guid(setting),
        ) else {
            return false;
        };
        let val_str = value.to_string();
        if run_hidden(
            "powercfg.exe",
            &["/setacvalueindex", &scheme_g, &sub_g, &set_g, &val_str],
        )
        .is_some()
        {
            return true;
        }
        let direct = format!(r"{}\{}\{}\{}", POWER_ROOT, scheme_g, sub_g, set_g);
        write_dword(&direct, "ACSettingIndex", value)
    }

    fn vendor_kind_for_dev(dev: &str, device_name: &str) -> GpuVendorKind {
        let upper = dev.to_ascii_uppercase();
        let lower = device_name.to_ascii_lowercase();
        if upper.contains("VEN_10DE") || lower.contains("nvidia") || lower.contains("geforce") {
            GpuVendorKind::Nvidia
        } else if upper.contains("VEN_1002") || lower.contains("amd") || lower.contains("radeon") {
            GpuVendorKind::Amd
        } else if upper.contains("VEN_8086") || lower.contains("intel") {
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

    /// Walk `Enum\PCI` for the primary gaming display adapter: `ClassGUID` match,
    /// preferring currently connected (`\Control` present) dedicated GPUs over
    /// integrated APU/iGPUs (`AMD Radeon(TM) Graphics`, Intel `UHD`/`HD`/`Iris`).
    fn discover_primary_gpu() -> Option<(String, String, String, GpuVendorKind)> {
        let mut best_active: Option<(u8, String, String)> = None;
        let mut best_any: Option<(u8, String, String)> = None;

        for dev in enum_subkeys(PCI_ENUM_ROOT) {
            let dev_path = format!(r"{}\{}", PCI_ENUM_ROOT, dev);
            for inst in enum_subkeys(&dev_path) {
                let inst_path = format!(r"{}\{}", dev_path, inst);
                let Some(class_guid) = read_sz(&inst_path, "ClassGUID") else {
                    continue;
                };
                if !class_guid.eq_ignore_ascii_case(DISPLAY_CLASS_GUID) {
                    continue;
                }
                let device_name = read_sz(&inst_path, "FriendlyName")
                    .or_else(|| read_sz(&inst_path, "DeviceDesc"))
                    .map(|d| strip_device_desc(&d))
                    .unwrap_or_default();
                let rank = gpu_candidate_rank(&dev, &device_name);
                if rank == 0 {
                    continue;
                }
                let is_active = has_subkey(&format!(r"{}\Control", inst_path));
                if is_active {
                    if best_active.as_ref().map(|(r, _, _)| rank > *r).unwrap_or(true) {
                        best_active = Some((rank, inst_path, device_name));
                    }
                } else if best_any.as_ref().map(|(r, _, _)| rank > *r).unwrap_or(true) {
                    best_any = Some((rank, inst_path, device_name));
                }
            }
        }

        best_active.or(best_any).map(|(_, inst_path, device_name)| {
            let tail = inst_path
                .strip_prefix(PCI_ENUM_ROOT)
                .unwrap_or(inst_path.as_str())
                .trim_start_matches('\\');
            let pnp_id = format!("PCI\\{}", tail);
            let dev_part = tail.split('\\').next().unwrap_or("");
            let vendor = vendor_kind_for_dev(dev_part, &device_name);
            (pnp_id, inst_path, device_name, vendor)
        })
    }

    fn snapshot_multimedia() -> MultimediaSnapshot {
        let mut snap = MultimediaSnapshot::default();
        for key in ["NetworkThrottlingIndex", "SystemResponsiveness"] {
            snap.system_profile
                .insert(key.to_string(), read_dword(SYSTEM_PROFILE_ROOT, key));
        }
        let games_root = format!(r"{}\Tasks\Games", SYSTEM_PROFILE_ROOT);
        for key in [
            "GPU Priority",
            "Priority",
            "Scheduling Category",
            "SFIO Priority",
        ] {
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
            let driver_desc = read_sz(&sub_path, "DriverDesc");
            let provider = read_sz(&sub_path, "ProviderName");
            let enable_ulps = read_dword(&sub_path, "EnableUlps");
            let desc_is_amd = driver_desc
                .as_deref()
                .map(|d| {
                    let l = d.to_ascii_lowercase();
                    l.contains("amd") || l.contains("radeon")
                })
                .unwrap_or(false);
            let prov_is_amd = provider
                .as_deref()
                .map(|p| p.to_ascii_lowercase().contains("advanced micro devices"))
                .unwrap_or(false);
            if !desc_is_amd && !prov_is_amd && enable_ulps.is_none() {
                continue;
            }
            out.push(AmdUlpsEntry {
                sub_key_name: sub,
                path: format!(r"HKLM:\{}", sub_path),
                driver_desc,
                enable_ulps,
            });
        }
        out
    }

    fn snapshot_gpu_msi() -> Option<GpuMsiSnapshot> {
        let (pnp_id, inst_path, device_name, vendor) = discover_primary_gpu()?;
        let vendor_str = match vendor {
            GpuVendorKind::Nvidia => "NVIDIA",
            GpuVendorKind::Amd => "AMD",
            GpuVendorKind::Intel => "Intel",
            GpuVendorKind::Unknown => "Unknown",
        };
        let int_mgmt = format!(r"{}\{}", inst_path, INTERRUPT_MGMT_SUFFIX);
        let msi_key = format!(r"{}\{}", int_mgmt, MSI_PROPS_SUBKEY);
        let aff_key = format!(r"{}\{}", int_mgmt, AFFINITY_POLICY_SUBKEY);
        Some(GpuMsiSnapshot {
            pnp_device_id: pnp_id,
            device_name,
            vendor: vendor_str.to_string(),
            base_path: format!(r"HKLM:\{}", int_mgmt),
            msi_supported: read_dword(&msi_key, "MSISupported"),
            device_priority: read_dword(&aff_key, "DevicePriority"),
        })
    }

    fn snapshot_ntfs() -> NtfsSnapshot {
        NtfsSnapshot {
            ntfs_disable_last_access_update: read_dword(
                FILESYSTEM_ROOT,
                "NtfsDisableLastAccessUpdate",
            ),
            ntfs_disable_8dot3_name_creation: read_dword(
                FILESYSTEM_ROOT,
                "NtfsDisable8dot3NameCreation",
            ),
        }
    }

    fn snapshot_kernel_dpc() -> KernelDpcSnapshot {
        KernelDpcSnapshot {
            disable_paging_executive: read_dword(MEM_MGMT_ROOT, "DisablePagingExecutive"),
            thread_dpc_enable: read_dword(KERNEL_SESSION_ROOT, "ThreadDpcEnable"),
            win32_priority_separation: read_dword(
                PRIORITY_CONTROL_ROOT,
                "Win32PrioritySeparation",
            ),
            power_throttling_off: read_dword(POWER_THROTTLING_ROOT, "PowerThrottlingOff"),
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

    fn snapshot_bcdedit() -> BcdeditSnapshot {
        let raw = run_hidden("bcdedit.exe", &["/enum", "{current}"])
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                run_hidden("bcdedit.exe", &["/enum", "osloader"])
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| run_hidden("bcdedit.exe", &["/enum"]));
        raw.as_deref().map(parse_bcdedit_timers).unwrap_or_default()
    }

    pub fn snapshot_kernel_power_gpu_native() -> KernelPowerGpuBundle {
        let scheme = read_active_scheme_guid();
        let mut core_parking_min = None;
        let mut proc_throttle_min = None;
        let mut power_latency = None;
        if let Some(scheme_guid) = scheme.as_deref() {
            core_parking_min = read_ac_index(scheme_guid, SUB_PROCESSOR, CPMINCORES);
            proc_throttle_min = read_ac_index(scheme_guid, SUB_PROCESSOR, PROCTHROTTLEMIN);
            let mut settings = Vec::with_capacity(POWER_LATENCY_SETTINGS.len());
            for &(name, sub, setting, _gaming) in POWER_LATENCY_SETTINGS {
                settings.push(PowerLatencySettingEntry {
                    name: name.to_string(),
                    sub: sub.to_string(),
                    setting: setting.to_string(),
                    original: read_ac_index(scheme_guid, sub, setting),
                });
            }
            power_latency = Some(PowerLatencySnapshot {
                scheme_guid: scheme_guid.to_string(),
                settings,
            });
        }
        KernelPowerGpuBundle {
            power_scheme: scheme,
            core_parking_min,
            proc_throttle_min,
            power_latency,
            multimedia: snapshot_multimedia(),
            ntfs: snapshot_ntfs(),
            kernel_dpc: snapshot_kernel_dpc(),
            input_buffer: snapshot_input_buffer(),
            bcdedit: snapshot_bcdedit(),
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
        activate_gaming_power_scheme();

        // 2. Unpark CPU cores + gaming power-latency settings on the active scheme.
        if let Some(scheme) = read_active_scheme_guid() {
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, CPMINCORES, 100);
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, PROCTHROTTLEMIN, 100);
            let _ = set_ac_index(&scheme, SUB_PROCESSOR, PROCTHROTTLEMAX, 100);
            for &(_name, sub, setting, gaming_val) in POWER_LATENCY_SETTINGS {
                let original = snap
                    .power_latency
                    .as_ref()
                    .and_then(|ps| {
                        ps.settings.iter().find(|e| {
                            e.sub.eq_ignore_ascii_case(sub)
                                && e.setting.eq_ignore_ascii_case(setting)
                        })
                    })
                    .and_then(|e| e.original);
                if original.is_some() {
                    let _ = set_ac_index(&scheme, sub, setting, gaming_val);
                }
            }
        }
        let _ = run_hidden("powercfg.exe", &["/setactive", "SCHEME_CURRENT"]);

        // 3. MMCSS (never touch stock Tasks\Games keys except Priority=6, Medium, Normal, and purging Affinity).
        let _ = write_dword(SYSTEM_PROFILE_ROOT, "NetworkThrottlingIndex", 0xFFFF_FFFF);
        let _ = write_dword(SYSTEM_PROFILE_ROOT, "SystemResponsiveness", 10);
        let games_root = format!(r"{}\Tasks\Games", SYSTEM_PROFILE_ROOT);
        if has_subkey(&games_root) {
            let _ = delete_value(&games_root, "Affinity");
            let _ = write_dword(&games_root, "Priority", 6);
            let _ = write_sz(&games_root, "Scheduling Category", "Medium");
            let _ = write_sz(&games_root, "SFIO Priority", "Normal");
        }

        // 4. NTFS.
        let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisableLastAccessUpdate", 1);
        let _ = write_dword(FILESYSTEM_ROOT, "NtfsDisable8dot3NameCreation", 1);

        // 5. Kernel / DPC (ThreadDpcEnable under Session Manager\kernel; PowerThrottlingOff under Control\Power\PowerThrottling).
        if !low_ram_profile {
            let _ = write_dword(MEM_MGMT_ROOT, "DisablePagingExecutive", 1);
        }
        if read_dword(KERNEL_SESSION_ROOT, "ThreadDpcEnable") == Some(0) {
            let _ = delete_value(KERNEL_SESSION_ROOT, "ThreadDpcEnable");
        }
        let _ = write_dword(PRIORITY_CONTROL_ROOT, "Win32PrioritySeparation", 38);
        let _ = write_dword(POWER_THROTTLING_ROOT, "PowerThrottlingOff", 1);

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

        // 7. bcdedit timer hardening (remove destructive dynamic tick / TSC sync overrides).
        let _ = run_hidden("bcdedit.exe", &["/deletevalue", "disabledynamictick"]);
        let _ = run_hidden("bcdedit.exe", &["/deletevalue", "tscsyncpolicy"]);

        // 8. HAGS (AMD RDNA2/CS2 stutter guard inside compute_hags_target_dword).
        // Fall back to the discovered primary GPU vendor when caller passes Unknown.
        let primary_gpu = discover_primary_gpu();
        let effective_gpu_vendor = if gpu_vendor == GpuVendorKind::Unknown {
            primary_gpu
                .as_ref()
                .map(|(_, _, _, v)| *v)
                .unwrap_or(GpuVendorKind::Unknown)
        } else {
            gpu_vendor
        };
        let live_hags = read_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode");
        if let Some(target) = compute_hags_target_dword(effective_gpu_vendor, live_hags) {
            let _ = write_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode", target);
        }

        // 9. GPU MSI (MessageSignaledInterruptProperties\MSISupported = 1, Affinity Policy\DevicePriority = 3) + AMD ULPS.
        if let Some((_, inst_path, _, _)) = primary_gpu {
            let int_mgmt = format!(r"{}\{}", inst_path, INTERRUPT_MGMT_SUFFIX);
            let msi_key = format!(r"{}\{}", int_mgmt, MSI_PROPS_SUBKEY);
            let aff_key = format!(r"{}\{}", int_mgmt, AFFINITY_POLICY_SUBKEY);
            let _ = write_dword(&msi_key, "MSISupported", 1);
            let _ = write_dword(&aff_key, "DevicePriority", 3);
        }
        let ulps_targets = if !snap.amd_ulps.is_empty() {
            snap.amd_ulps.clone()
        } else if effective_gpu_vendor == GpuVendorKind::Amd {
            snapshot_amd_ulps()
        } else {
            Vec::new()
        };
        for entry in &ulps_targets {
            if let Some(rel_path) = validated_display_class_path(&entry.path) {
                let _ = write_dword_existing_key(&rel_path, "EnableUlps", 0);
            }
        }
    }

    pub fn restore_kernel_power_gpu_native(
        gpu_vendor: GpuVendorKind,
        snap: &KernelPowerGpuBundle,
    ) {
        // 1. Power scheme + AC indices (strictly validated GUIDs only).
        let orig_scheme = snap.power_scheme.as_deref().and_then(exact_clean_guid);
        if let Some(ref guid) = orig_scheme {
            let _ = set_active_scheme(guid);
            if let Some(v) = snap.core_parking_min {
                let _ = set_ac_index(guid, SUB_PROCESSOR, CPMINCORES, v);
            }
            if let Some(v) = snap.proc_throttle_min {
                let _ = set_ac_index(guid, SUB_PROCESSOR, PROCTHROTTLEMIN, v);
            }
        }
        if let Some(ref pl) = snap.power_latency {
            if let Some(pl_scheme) = exact_clean_guid(&pl.scheme_guid).or(orig_scheme) {
                for entry in &pl.settings {
                    if let Some(v) = entry.original {
                        let _ = set_ac_index(&pl_scheme, &entry.sub, &entry.setting, v);
                    }
                }
            }
        }
        let _ = run_hidden("powercfg.exe", &["/setactive", "SCHEME_CURRENT"]);

        // 2. MMCSS (always purge corrupt Affinity; restore non-null GamesTask entries without deleting stock OS defaults).
        for (key, original) in &snap.multimedia.system_profile {
            if key != "NetworkThrottlingIndex" && key != "SystemResponsiveness" {
                continue;
            }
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
        if has_subkey(&games_root) {
            let _ = delete_value(&games_root, "Affinity");
            for (key, val) in &snap.multimedia.games_task {
                if key.eq_ignore_ascii_case("Affinity")
                    || key.contains(['\\', '/', '\r', '\n'])
                {
                    continue;
                }
                match val {
                    serde_json::Value::Number(_) => {
                        if let Ok(Some(dw)) = json_value_to_opt_dword(val) {
                            let _ = write_dword(&games_root, key, dw);
                        }
                    }
                    serde_json::Value::String(s) => {
                        let _ = write_sz(&games_root, key, s);
                    }
                    _ => {}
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
                let _ = write_dword(KERNEL_SESSION_ROOT, "ThreadDpcEnable", v);
            }
            None => {
                let _ = delete_value(KERNEL_SESSION_ROOT, "ThreadDpcEnable");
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
                let _ = write_dword(POWER_THROTTLING_ROOT, "PowerThrottlingOff", v);
            }
            None => {
                let _ = delete_value(POWER_THROTTLING_ROOT, "PowerThrottlingOff");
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
        let effective_gpu_vendor = if gpu_vendor == GpuVendorKind::Unknown {
            discover_primary_gpu()
                .map(|(_, _, _, v)| v)
                .unwrap_or(GpuVendorKind::Unknown)
        } else {
            gpu_vendor
        };
        match sanitize_hags_restore_dword(effective_gpu_vendor, snap.hags.hw_sch_mode) {
            Some(v) => {
                let _ = write_dword(GRAPHICS_DRIVERS_ROOT, "HwSchMode", v);
            }
            None => {
                let _ = delete_value(GRAPHICS_DRIVERS_ROOT, "HwSchMode");
            }
        }

        // 8. GPU MSI & IRQ Priority (validated Enum\PCI Interrupt Management subkeys only).
        if let Some(m) = snap.gpu_msi.as_ref() {
            if let Some(int_mgmt) = validated_interrupt_mgmt_path(&m.base_path) {
                let msi_key = format!(r"{}\{}", int_mgmt, MSI_PROPS_SUBKEY);
                let aff_key = format!(r"{}\{}", int_mgmt, AFFINITY_POLICY_SUBKEY);
                match m.msi_supported {
                    Some(v) => {
                        let _ = write_dword_existing_key(&msi_key, "MSISupported", v);
                    }
                    None => {
                        let _ = delete_value(&msi_key, "MSISupported");
                    }
                }
                match m.device_priority {
                    Some(v) => {
                        let _ = write_dword_existing_key(&aff_key, "DevicePriority", v);
                    }
                    None => {
                        let _ = delete_value(&aff_key, "DevicePriority");
                    }
                }
            }
        }

        // 9. AMD ULPS (validated Control\Class\{4d36e968-...}\000x subkeys only).
        for entry in &snap.amd_ulps {
            let Some(rel_path) = validated_display_class_path(&entry.path) else {
                continue;
            };
            match entry.enable_ulps {
                Some(v) => {
                    let _ = write_dword_existing_key(&rel_path, "EnableUlps", v);
                }
                None => {
                    let _ = delete_value(&rel_path, "EnableUlps");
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
        assert_eq!(
            compute_hags_target_dword(GpuVendorKind::Nvidia, None),
            Some(2)
        );
        assert_eq!(
            compute_hags_target_dword(GpuVendorKind::Nvidia, Some(2)),
            Some(2)
        );
        assert_eq!(compute_hags_target_dword(GpuVendorKind::Intel, None), None);
        assert_eq!(
            compute_hags_target_dword(GpuVendorKind::Unknown, Some(2)),
            None
        );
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
        assert_eq!(
            sanitize_bcdedit_restore(&safe),
            (Some("no"), Some("Default"))
        );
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
        assert!(is_already_high_perf_scheme(
            Some("{E9A42B02-D5DF-448D-AA00-03F14749EB61}"),
            ""
        ));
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
            "установлена схема: высокая   производительность"
        ));
        assert!(is_already_high_perf_scheme(None, "AtlasOS tuned scheme"));
        assert!(!is_already_high_perf_scheme(
            Some("381b4222-f694-41f0-9685-ff5bb260df2e"),
            "Balanced"
        ));
        assert!(!is_already_high_perf_scheme(None, "Balanced"));

        // powercfg /q locale-independent AC setting index parser.
        let powercfg_q = "Power Setting GUID: 48e6b7a6-50f5-4782-a5d4-53bb8f07e226\n\
            Possible Setting Index: 0x00000000\n\
            Possible Setting Index: 0x00000001\n\
            Current AC Power Setting Index: 0x00000050\n\
            Current DC Power Setting Index: 0x00000005\n";
        assert_eq!(parse_powercfg_query_ac_index(powercfg_q), Some(80));
        assert_eq!(parse_powercfg_query_ac_index("no hex indices"), None);

        let snap = parse_bcdedit_timers(
            "disabledynamictick    Yes\ntscsyncpolicy    Enhanced\ndisabledynamictickextra  No\nother value",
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
        let mm: MultimediaSnapshot =
            serde_json::from_str(multimedia_json).expect("multimedia json");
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

        // Signed .NET Int32 / Int64 REG_DWORD values from PowerShell ConvertTo-Json (-1 and 0x80000002).
        let signed_ps_state = r#"{
            "PowerScheme": "381b4222-f694-41f0-9685-ff5bb260df2e",
            "CoreParkingMinCores": 100,
            "ProcessorThrottleMin": 5,
            "MultimediaConfig": {
                "SystemProfile": { "NetworkThrottlingIndex": -1, "SystemResponsiveness": 20 },
                "GamesTask": { "GPU Priority": 8, "Priority": 2, "Scheduling Category": "Medium", "SFIO Priority": "Normal" }
            },
            "NTFSConfig": {
                "NtfsDisableLastAccessUpdate": -2147483646,
                "NtfsDisable8dot3NameCreation": 2
            },
            "KernelDpcConfig": null,
            "InputBufferConfig": null,
            "BcdeditConfig": null,
            "HagsConfig": { "HwSchMode": 2 },
            "MSIConfig": {
                "PNPDeviceID": "PCI\\VEN_1002&DEV_73FF&SUBSYS_E4471DA2&REV_C7\\6&123456&0&00000008",
                "DeviceName": "AMD Radeon RX 6600",
                "Vendor": "AMD",
                "BasePath": "HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_1002&DEV_73FF&SUBSYS_E4471DA2&REV_C7\\6&123456&0&00000008\\Device Parameters\\Interrupt Management",
                "MSISupported": 1,
                "DevicePriority": null
            },
            "UlpsConfig": [
                {
                    "SubKeyName": "0000",
                    "Path": "HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}\\0000",
                    "DriverDesc": "AMD Radeon RX 6600",
                    "EnableUlps": 1
                }
            ]
        }"#;
        let bundle: KernelPowerGpuBundle =
            serde_json::from_str(signed_ps_state).expect("PowerShell active_state bundle");
        assert_eq!(
            bundle
                .multimedia
                .system_profile
                .get("NetworkThrottlingIndex"),
            Some(&Some(0xFFFF_FFFF))
        );
        assert_eq!(
            bundle.ntfs.ntfs_disable_last_access_update,
            Some(0x8000_0002)
        );
        assert_eq!(bundle.kernel_dpc, KernelDpcSnapshot::default());
        assert_eq!(bundle.amd_ulps.len(), 1);
        let bundle_json = serde_json::to_string(&bundle).expect("serialize bundle");
        assert!(bundle_json.contains("\"PowerScheme\":"));
        assert!(bundle_json.contains("\"MSIConfig\":"));
        assert!(bundle_json.contains("\"UlpsConfig\":"));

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
        let pl2: PowerLatencySnapshot =
            serde_json::from_str(&re).expect("power latency roundtrip");
        assert_eq!(pl2.scheme_guid, pl.scheme_guid);
        assert_eq!(pl2.settings.len(), pl.settings.len());
        assert_eq!(pl2.settings[0].name, pl.settings[0].name);
    }

    #[test]
    fn test_gpu_ranking_and_registry_path_validators() {
        // Dedicated GPUs always rank above Ryzen APU / Intel iGPU.
        let rtx = gpu_candidate_rank("VEN_10DE&DEV_2684", "NVIDIA GeForce RTX 4090");
        let rx_dgpu = gpu_candidate_rank("VEN_1002&DEV_747E", "AMD Radeon RX 7800 XT");
        let arc_dgpu = gpu_candidate_rank("VEN_8086&DEV_56A0", "Intel(R) Arc(TM) A770 Graphics");
        let ryzen_igpu = gpu_candidate_rank("VEN_1002&DEV_164E", "AMD Radeon(TM) Graphics");
        let intel_igpu = gpu_candidate_rank("VEN_8086&DEV_A780", "Intel(R) UHD Graphics 770");
        let basic_vga =
            gpu_candidate_rank("VEN_1414&DEV_008C", "Microsoft Basic Display Adapter");
        assert!(rtx > rx_dgpu);
        assert!(rx_dgpu > arc_dgpu);
        assert!(arc_dgpu > ryzen_igpu);
        assert!(ryzen_igpu > intel_igpu);
        assert_eq!(basic_vga, 0);

        // Both PowerShell HKLM:\...\Interrupt Management and bare Enum\PCI\<dev>\<inst> normalize identically without doubling.
        let expected_int_mgmt = r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2204\4&1a2b3c4d&0&0008\Device Parameters\Interrupt Management";
        assert_eq!(
            validated_interrupt_mgmt_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2204\4&1a2b3c4d&0&0008\Device Parameters\Interrupt Management"
            )
            .as_deref(),
            Some(expected_int_mgmt)
        );
        assert_eq!(
            validated_interrupt_mgmt_path(
                r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2204\4&1a2b3c4d&0&0008"
            )
            .as_deref(),
            Some(expected_int_mgmt)
        );
        assert_eq!(
            validated_interrupt_mgmt_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Enum\PCI\..\Services\Tcpip"
            ),
            None
        );
        assert_eq!(
            validated_interrupt_mgmt_path(r"HKLM:\SOFTWARE\Microsoft\Windows"),
            None
        );

        // Display class path validation for AMD ULPS.
        assert_eq!(
            validated_display_class_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000"
            )
            .as_deref(),
            Some(
                r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000"
            )
        );
        assert_eq!(
            validated_display_class_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\..\0000"
            ),
            None
        );
        assert_eq!(
            validated_display_class_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\Properties"
            ),
            None
        );
        // Non-ASCII UTF-8 paths must never panic on prefix/suffix slicing.
        assert_eq!(validated_interrupt_mgmt_path("€€€"), None);
        assert_eq!(
            validated_interrupt_mgmt_path(
                "SYSTEM\\CurrentControlSet\\Enum\\PCI\\абвгдежзийклмнопрстуфхцчшщ"
            ),
            None
        );
        assert_eq!(validated_display_class_path("€€€"), None);
        assert_eq!(
            validated_display_class_path(
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\яя"
            ),
            None
        );

        // Signed / unsigned DWORD boundary checks.
        assert_eq!(
            json_value_to_opt_dword(&serde_json::json!(-2147483648i64)),
            Ok(Some(0x8000_0000))
        );
        assert_eq!(
            json_value_to_opt_dword(&serde_json::json!(-1)),
            Ok(Some(0xFFFF_FFFF))
        );
        assert_eq!(
            json_value_to_opt_dword(&serde_json::json!(4294967295u64)),
            Ok(Some(0xFFFF_FFFF))
        );
        assert!(json_value_to_opt_dword(&serde_json::json!(4294967296u64)).is_err());
        assert!(json_value_to_opt_dword(&serde_json::json!(-2147483649i64)).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_live_readonly_kernel_power_gpu_snapshot_win32_ffi() {
        let bundle = snapshot_kernel_power_gpu_native();
        if let Some(ref scheme) = bundle.power_scheme {
            assert!(exact_clean_guid(scheme).is_some());
        }
        if let Some(ref pl) = bundle.power_latency {
            assert!(exact_clean_guid(&pl.scheme_guid).is_some());
            assert_eq!(pl.settings.len(), POWER_LATENCY_SETTINGS.len());
        }
        if let Some(ref gpu) = bundle.gpu_msi {
            assert!(gpu.pnp_device_id.starts_with("PCI\\"));
            assert!(gpu.base_path.starts_with("HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\"));
            assert!(gpu.base_path.ends_with("\\Device Parameters\\Interrupt Management"));
            assert!(validated_interrupt_mgmt_path(&gpu.base_path).is_some());
        }
        for u in &bundle.amd_ulps {
            assert!(u.path.starts_with("HKLM:\\"));
            assert!(validated_display_class_path(&u.path).is_some());
        }
        let js = serde_json::to_string(&bundle).expect("serialize live bundle");
        let back: KernelPowerGpuBundle =
            serde_json::from_str(&js).expect("roundtrip live bundle");
        assert_eq!(back, bundle);
    }
}
