//! Network & NIC gaming stack.
//!
//! Discovers physical gaming NICs directly from the Windows Registry
//! (no WMI / PowerShell round-trips) and manages:
//!   - global TCP settings via `netsh int tcp` (timestamps / ECN / RSS),
//!   - per-interface latency values (`TcpAckFrequency`, `TCPNoDelay`),
//!   - 11 NIC driver advanced properties (`NIC_GAMING_MAP`),
//!   - PCIe MSI (`MSISupported`) enablement with backup/restore.

use std::collections::{BTreeMap, HashSet};

#[cfg(target_os = "windows")]
use crate::backend::config::{decode_powershell_output, resolve_system32_binary};
#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use crate::backend::win_hw::detect_zapret_windivert_probe;

// ---------------------------------------------------------------------------
// Serde helpers for PowerShell active_state.json compatibility
// ---------------------------------------------------------------------------

fn json_value_to_opt_dword(val: &serde_json::Value) -> Result<Option<u32>, String> {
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
    let val = <serde_json::Value as serde::Deserialize>::deserialize(deserializer)?;
    json_value_to_opt_dword(&val).map_err(serde::de::Error::custom)
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(<Option<T> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

fn json_scalar_to_opt_string(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(if *b { "1" } else { "0" }.to_string()),
        serde_json::Value::Array(arr) => arr.first().and_then(json_scalar_to_opt_string),
        serde_json::Value::Object(_) => None,
    }
}

fn deserialize_nic_props_map<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = <BTreeMap<String, serde_json::Value> as serde::Deserialize>::deserialize(
        deserializer,
    )?;
    let mut out = BTreeMap::new();
    for (k, v) in raw {
        out.insert(k, json_scalar_to_opt_string(&v));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Data types (active_state.json compatible)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TcpInterfaceLatencyEntry {
    #[serde(rename = "Guid")]
    pub guid: String,
    #[serde(
        rename = "TcpAckFrequency",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub tcp_ack_frequency: Option<u32>,
    #[serde(
        rename = "TCPNoDelay",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub tcp_no_delay: Option<u32>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct TcpStackSnapshot {
    #[serde(rename = "Timestamps", default)]
    pub timestamps: Option<String>, // "enabled" | "disabled" | "default"
    #[serde(rename = "ECN", default)]
    pub ecn: Option<String>,
    #[serde(rename = "RSS", default)]
    pub rss: Option<String>,
    #[serde(
        rename = "Interfaces",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub interfaces: Vec<TcpInterfaceLatencyEntry>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NetAdapterMsiEntry {
    #[serde(rename = "AdapterName", default)]
    pub adapter_name: String,
    #[serde(rename = "PnpDeviceId", default)]
    pub pnp_device_id: String,
    #[serde(rename = "RegistryPath", default)]
    pub registry_path: String, // "HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\...\\Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties"
    #[serde(
        rename = "OriginalMsi",
        default,
        deserialize_with = "deserialize_opt_dword"
    )]
    pub original_msi: Option<u32>,
}

/// Flat JSON-compatible snapshot of the 11 NIC gaming properties.
/// Deserializes PowerShell's flat hashtable 1-to-1:
/// `{ "AdapterName": "Ethernet", "FlowControl": "3", "GreenEthernet": null, ... }`
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct NetworkAdapterPropsEntry {
    #[serde(rename = "AdapterName", default)]
    pub adapter_name: String,
    #[serde(rename = "InterfaceDesc", default)]
    pub interface_desc: String,
    #[serde(
        flatten,
        default,
        deserialize_with = "deserialize_nic_props_map"
    )]
    pub properties: BTreeMap<String, Option<String>>,
}

/// (json_key, reg_keyword, gaming_val, default_restore) for the 11 NIC driver
/// advanced properties.
pub const NIC_GAMING_MAP: &[(&str, &str, &str, Option<&str>)] = &[
    ("FlowControl", "*FlowControl", "0", Some("3")),
    ("InterruptModeration", "*InterruptModeration", "0", Some("1")),
    ("EEE", "*EEE", "0", Some("1")),
    ("GreenEthernet", "EnableGreenEthernet", "0", None),
    ("PowerSavingMode", "PowerSavingMode", "0", None),
    ("RscIPv4", "*RscIPv4", "0", Some("1")),
    ("RscIPv6", "*RscIPv6", "0", Some("1")),
    ("WakeOnMagicPacket", "*WakeOnMagicPacket", "0", None),
    ("WakeOnPattern", "*WakeOnPattern", "0", None),
    ("PMARPOffload", "*PMARPOffload", "0", None),
    ("PMNSOffload", "*PMNSOffload", "0", None),
];

// ---------------------------------------------------------------------------
// Pure helpers (testable, zero registry / netsh access)
// ---------------------------------------------------------------------------

const PROTECTED_CONN_NAMES: [&str; 2] = ["ethernet 2", "wwan99"];

const PROTECTED_SUBSTRINGS: [&str; 15] = [
    "apple",
    "wintun",
    "bluetooth",
    "virtual",
    "tap",
    "vpn",
    "hyper-v",
    "vethernet",
    "wan miniport",
    "loopback",
    "wireguard",
    "tailscale",
    "zerotier",
    "vmware",
    "vbox",
];

/// Returns `true` for protected / virtual adapters that must never be touched.
pub fn is_protected_or_virtual_adapter(conn_name: &str, driver_desc: &str) -> bool {
    let cn = conn_name.trim().to_lowercase();
    if PROTECTED_CONN_NAMES.contains(&cn.as_str()) {
        return true;
    }
    let desc = driver_desc.to_lowercase();
    [cn, desc]
        .iter()
        .any(|s| PROTECTED_SUBSTRINGS.iter().any(|k| s.contains(*k)))
}

/// Strips surrounding `{` and `}` braces from a GUID string.
pub(crate) fn strip_guid_braces(guid: &str) -> &str {
    let s = guid.trim();
    let s = s.strip_prefix('{').unwrap_or(s);
    s.strip_suffix('}').unwrap_or(s)
}

/// Formats a GUID in Windows Registry canonical `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` form.
pub(crate) fn format_braced_guid(guid: &str) -> String {
    format!("{{{}}}", strip_guid_braces(guid))
}

/// Case- and brace-insensitive interface GUID comparison.
pub(crate) fn guids_equal(a: &str, b: &str) -> bool {
    strip_guid_braces(a).eq_ignore_ascii_case(strip_guid_braces(b))
}

/// Accepts `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` or the same without braces
/// (hex digits + 4 hyphens in `8-4-4-4-12` layout).
pub fn is_valid_interface_guid(guid: &str) -> bool {
    let raw = guid.trim();
    let has_open = raw.starts_with('{');
    let has_close = raw.ends_with('}');
    if has_open != has_close {
        return false;
    }
    let s = strip_guid_braces(raw);
    if s.len() != 36 {
        return false;
    }
    for (i, b) in s.bytes().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn normalize_netsh_value(raw: &str) -> Option<&'static str> {
    let v = raw.trim().to_lowercase();
    match v.as_str() {
        "enabled" | "включено" | "включен" => Some("enabled"),
        "disabled" | "отключено" | "отключен" => Some("disabled"),
        "default" | "по" | "по умолчанию" => Some("default"),
        _ => None,
    }
}

/// Parses `netsh int tcp show global` output (English + Russian).
/// Returns `(timestamps, ecn, rss)` normalized to
/// `"enabled" | "disabled" | "default"`. Unrecognized locale values yield `None`
/// so callers cleanly trigger registry fallbacks.
pub fn parse_netsh_tcp_global(output: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut timestamps = None;
    let mut ecn = None;
    let mut rss = None;
    for line in output.lines() {
        let Some((_, rhs)) = line.split_once(':') else {
            continue;
        };
        let Some(norm) = normalize_netsh_value(rhs) else {
            continue;
        };
        let lower = line.to_lowercase();
        if lower.contains("rfc 1323") {
            timestamps = Some(norm.to_string());
        } else if lower.contains("receive-side scaling state")
            || lower.contains("масштабирования стороны приема")
        {
            rss = Some(norm.to_string());
        } else if ecn.is_none() && lower.contains("ecn") {
            ecn = Some(norm.to_string());
        }
    }
    (timestamps, ecn, rss)
}

/// `true` when TCP timestamps must stay enabled: never break Zapret DPI bypass
/// (`zapret` / `WinDivert` / `WinDivert14` services or `winws` / `winws2`
/// processes) and never downgrade an already-enabled setting.
pub fn should_preserve_tcp_timestamps(
    current_timestamps: Option<&str>,
    has_dpi_bypass: bool,
) -> bool {
    has_dpi_bypass
        || current_timestamps
            .map(|s| s.trim().eq_ignore_ascii_case("enabled"))
            .unwrap_or(false)
}

/// Validates a snapshot `RegistryPath` for PCIe NIC `MessageSignaledInterruptProperties`
/// and strips the `HKLM:\` prefix. Rejects traversal (`..`) and non-MSI subkeys.
pub(crate) fn validated_nic_msi_subkey(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.contains("..") {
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
    let lower = rel.to_ascii_lowercase();
    if !lower.starts_with("system\\currentcontrolset\\enum\\pci\\") {
        return None;
    }
    if !lower.ends_with(
        "\\device parameters\\interrupt management\\messagesignaledinterruptproperties",
    ) {
        return None;
    }
    Some(rel)
}

fn sanitize_netsh_restore_mode(raw: Option<&str>, fallback: &'static str) -> &'static str {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("enabled") => "enabled",
        Some("disabled") => "disabled",
        Some("default") => "default",
        _ => fallback,
    }
}

// ---------------------------------------------------------------------------
// Windows native layer: FFI declarations
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win {
    use std::ffi::c_void;

    pub type HKEY = usize;

    pub const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002;
    pub const KEY_READ: u32 = 0x0002_0019;
    pub const KEY_WRITE: u32 = 0x0002_0006;
    pub const KEY_WOW64_64KEY: u32 = 0x0000_0100;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_DWORD: u32 = 4;

    pub const CLASS_GUID: &str = r"{4d36e972-e325-11ce-bfc1-08002be10318}";
    pub const CLASS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Class";
    pub const NETWORK_ROOT: &str =
        r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}";
    pub const ENUM_ROOT: &str = r"SYSTEM\CurrentControlSet\Enum";
    pub const TCPIP_PARAMS: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
    pub const TCP_INTERFACES: &str =
        r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";

    #[link(name = "advapi32")]
    extern "system" {
        pub fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
        ) -> i32;
        pub fn RegCreateKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            Reserved: u32,
            lpClass: *const u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const c_void,
            phkResult: *mut usize,
            lpdwDisposition: *mut u32,
        ) -> i32;
        pub fn RegCloseKey(hKey: usize) -> i32;
        pub fn RegQueryValueExW(
            hKey: usize,
            lpValueName: *const u16,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        pub fn RegSetValueExW(
            hKey: usize,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        pub fn RegDeleteValueW(hKey: usize, lpValueName: *const u16) -> i32;
        pub fn RegEnumKeyExW(
            hKey: usize,
            dwIndex: u32,
            lpName: *mut u16,
            lpcchName: *mut u32,
            lpReserved: *const u32,
            lpClass: *mut u16,
            lpcchClass: *mut u32,
            lpftLastWriteTime: *mut c_void,
        ) -> i32;
    }
}

// ---------------------------------------------------------------------------
// Windows native layer: registry / process helpers
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Opens a registry key. `ulOptions` is always `0`; `KEY_WOW64_64KEY` is OR-ed
/// into `samDesired` by the caller.
#[cfg(target_os = "windows")]
unsafe fn reg_open(root: usize, path: &str, desired: u32) -> Option<usize> {
    let p = wide(path);
    let mut h: usize = 0;
    let st = win::RegOpenKeyExW(root, p.as_ptr(), 0, desired, &mut h);
    if st == 0 {
        Some(h)
    } else {
        None
    }
}

/// Opens (or creates) a registry key with write access.
#[cfg(target_os = "windows")]
unsafe fn reg_create_key(root: usize, path: &str) -> Option<usize> {
    let p = wide(path);
    let mut h: usize = 0;
    let mut disp = 0u32;
    let st = win::RegCreateKeyExW(
        root,
        p.as_ptr(),
        0,
        std::ptr::null(),
        0,
        win::KEY_WRITE | win::KEY_WOW64_64KEY,
        std::ptr::null(),
        &mut h,
        &mut disp,
    );
    if st == 0 {
        Some(h)
    } else {
        None
    }
}

/// Reads a `REG_SZ` / `REG_EXPAND_SZ` value safely (two-pass with aligned `u16` buffer).
#[cfg(target_os = "windows")]
unsafe fn reg_read_sz(h: usize, name: &str) -> Option<String> {
    let n = wide(name);
    let mut rtype = 0u32;
    let mut cb = 0u32;
    let st = win::RegQueryValueExW(
        h,
        n.as_ptr(),
        std::ptr::null(),
        &mut rtype,
        std::ptr::null_mut(),
        &mut cb,
    );
    if st != 0 || (rtype != win::REG_SZ && rtype != win::REG_EXPAND_SZ) || cb < 2 {
        return None;
    }
    let word_len = ((cb as usize) + 1) / 2 + 1;
    let mut buf = vec![0u16; word_len];
    let mut actual_cb = (word_len * 2) as u32;
    let st = win::RegQueryValueExW(
        h,
        n.as_ptr(),
        std::ptr::null(),
        &mut rtype,
        buf.as_mut_ptr() as *mut u8,
        &mut actual_cb,
    );
    if st != 0 || (rtype != win::REG_SZ && rtype != win::REG_EXPAND_SZ) {
        return None;
    }
    let read_words = (actual_cb as usize) / 2;
    Some(wide_to_string(&buf[..read_words.min(buf.len())]))
}

/// Reads a `REG_DWORD` value.
#[cfg(target_os = "windows")]
unsafe fn reg_read_dword(h: usize, name: &str) -> Option<u32> {
    let n = wide(name);
    let mut val = 0u32;
    let mut cb = std::mem::size_of::<u32>() as u32;
    let mut rtype = 0u32;
    let st = win::RegQueryValueExW(
        h,
        n.as_ptr(),
        std::ptr::null(),
        &mut rtype,
        &mut val as *mut u32 as *mut u8,
        &mut cb,
    );
    if st == 0 && rtype == win::REG_DWORD && cb >= 4 {
        Some(val)
    } else {
        None
    }
}

/// Reads an NDIS advanced property (`REG_SZ` standard, `REG_DWORD` fallback).
#[cfg(target_os = "windows")]
unsafe fn reg_read_nic_prop(h: usize, name: &str) -> Option<String> {
    reg_read_sz(h, name).or_else(|| reg_read_dword(h, name).map(|v| v.to_string()))
}

/// Writes a `REG_DWORD` value.
#[cfg(target_os = "windows")]
unsafe fn reg_write_dword(h: usize, name: &str, val: u32) -> bool {
    let n = wide(name);
    let bytes = val.to_le_bytes();
    win::RegSetValueExW(h, n.as_ptr(), 0, win::REG_DWORD, bytes.as_ptr(), 4) == 0
}

/// Writes a `REG_SZ` value.
#[cfg(target_os = "windows")]
unsafe fn reg_write_sz(h: usize, name: &str, val: &str) -> bool {
    let n = wide(name);
    let v = wide(val);
    win::RegSetValueExW(
        h,
        n.as_ptr(),
        0,
        win::REG_SZ,
        v.as_ptr() as *const u8,
        (v.len() as u32) * 2,
    ) == 0
}

/// Deletes a registry value.
#[cfg(target_os = "windows")]
unsafe fn reg_delete_value(h: usize, name: &str) -> bool {
    let n = wide(name);
    win::RegDeleteValueW(h, n.as_ptr()) == 0
}

/// Opens an existing `Tcpip\Parameters\Interfaces\{GUID}` subkey (trying canonical
/// braced `{GUID}` first, then bare `GUID` if present). Never creates phantom subkeys.
#[cfg(target_os = "windows")]
unsafe fn open_tcp_interface_key(guid: &str, desired: u32) -> Option<usize> {
    let braced = format!(r"{}\{}", win::TCP_INTERFACES, format_braced_guid(guid));
    if let Some(hk) = reg_open(win::HKEY_LOCAL_MACHINE, &braced, desired) {
        return Some(hk);
    }
    let bare = format!(r"{}\{}", win::TCP_INTERFACES, strip_guid_braces(guid));
    reg_open(win::HKEY_LOCAL_MACHINE, &bare, desired)
}

/// Runs `netsh.exe` with `CREATE_NO_WINDOW` and decodes stdout (UTF-8 / UTF-16LE / OEM CP866).
#[cfg(target_os = "windows")]
fn run_netsh(args: &[&str]) -> String {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let Some(exe) = resolve_system32_binary("netsh.exe") else {
        return String::new();
    };
    let Ok(out) = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return String::new();
    };
    decode_powershell_output(&out.stdout)
}

// ---------------------------------------------------------------------------
// Windows native layer: NIC discovery (pure registry, < 1 ms)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
struct NicPropSlot {
    json_key: &'static str,
    current_val: Option<String>,
    ndi_default: Option<String>,
    supported: bool,
}

#[cfg(target_os = "windows")]
struct DiscoveredNic {
    class_key: String,
    guid: String,
    driver_desc: String,
    conn_name: String,
    device_instance_id: String,
    props: Vec<NicPropSlot>,
    is_physical: bool,
    is_present: bool,
    protected: bool,
}

#[cfg(target_os = "windows")]
fn is_4digit_class_subkey(name: &str) -> bool {
    name.len() == 4 && name.chars().all(|c| c.is_ascii_digit())
}

#[cfg(target_os = "windows")]
unsafe fn read_connection_info(guid: &str) -> (Option<String>, Option<String>) {
    let path = format!(
        r"{}\{}\Connection",
        win::NETWORK_ROOT,
        format_braced_guid(guid)
    );
    let Some(h) = reg_open(
        win::HKEY_LOCAL_MACHINE,
        &path,
        win::KEY_READ | win::KEY_WOW64_64KEY,
    ) else {
        return (None, None);
    };
    let name = reg_read_sz(h, "Name");
    let pnp = reg_read_sz(h, "PnpInstanceID");
    win::RegCloseKey(h);
    (name, pnp)
}

#[cfg(target_os = "windows")]
unsafe fn is_pnp_device_present(device_instance_id: &str) -> bool {
    let trimmed = device_instance_id.trim();
    if trimmed.is_empty() || trimmed.contains("..") {
        return false;
    }
    let ctrl_path = format!(r"{}\{}\Control", win::ENUM_ROOT, trimmed);
    if let Some(h) = reg_open(
        win::HKEY_LOCAL_MACHINE,
        &ctrl_path,
        win::KEY_READ | win::KEY_WOW64_64KEY,
    ) {
        win::RegCloseKey(h);
        true
    } else {
        false
    }
}

/// Enumerates all 4-digit network class entries (`0000`..`9999`), retaining both
/// physical gaming NICs and virtual/protected NICs so restore can guard virtual
/// interfaces (`Wintun`, `TAP`, `WireGuard`, `Bluetooth`, `Ethernet 2`, etc.).
#[cfg(target_os = "windows")]
unsafe fn discover_all_nics() -> Vec<DiscoveredNic> {
    let mut out = Vec::new();
    let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
    let Some(hk_class) = reg_open(
        win::HKEY_LOCAL_MACHINE,
        &class_root,
        win::KEY_READ | win::KEY_WOW64_64KEY,
    ) else {
        return out;
    };
    const ERROR_MORE_DATA: i32 = 234;
    let mut idx = 0u32;
    let mut name = [0u16; 260];
    loop {
        let mut len = (name.len() - 1) as u32;
        let st = win::RegEnumKeyExW(
            hk_class,
            idx,
            name.as_mut_ptr(),
            &mut len,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if st == ERROR_MORE_DATA {
            idx += 1;
            continue;
        }
        if st != 0 {
            break;
        }
        idx += 1;
        let sub = wide_to_string(&name[..(len as usize).min(name.len())]);
        if !is_4digit_class_subkey(&sub) {
            continue;
        }
        let sub_path = format!(r"{}\{}", class_root, sub);
        let Some(hk) = reg_open(
            win::HKEY_LOCAL_MACHINE,
            &sub_path,
            win::KEY_READ | win::KEY_WOW64_64KEY,
        ) else {
            continue;
        };
        let characteristics = reg_read_dword(hk, "Characteristics").unwrap_or(0);
        // NCF_PHYSICAL == 0x04
        let is_physical = (characteristics & 0x04) != 0;
        let guid = reg_read_sz(hk, "NetCfgInstanceId").unwrap_or_default();
        if !is_valid_interface_guid(&guid) {
            win::RegCloseKey(hk);
            continue;
        }
        let driver_desc = reg_read_sz(hk, "DriverDesc").unwrap_or_default();
        let device_instance_id = reg_read_sz(hk, "DeviceInstanceID").unwrap_or_default();
        let (conn_opt, conn_pnp_opt) = read_connection_info(&guid);
        let conn_name = conn_opt
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| driver_desc.clone());
        let is_swd = device_instance_id
            .to_ascii_uppercase()
            .starts_with("SWD\\")
            || conn_pnp_opt
                .as_deref()
                .map(|p| p.to_ascii_uppercase().starts_with("SWD\\"))
                .unwrap_or(false);
        let protected =
            !is_physical || is_swd || is_protected_or_virtual_adapter(&conn_name, &driver_desc);
        let is_present = if !protected {
            is_pnp_device_present(&device_instance_id)
        } else {
            false
        };

        let mut props = Vec::new();
        if !protected {
            for &(json_key, reg_keyword, _, _) in NIC_GAMING_MAP {
                let current_val = reg_read_nic_prop(hk, reg_keyword);
                let params_path = format!(r"{}\Ndi\params\{}", sub_path, reg_keyword);
                let (has_ndi_param, ndi_default) = if let Some(hp) = reg_open(
                    win::HKEY_LOCAL_MACHINE,
                    &params_path,
                    win::KEY_READ | win::KEY_WOW64_64KEY,
                ) {
                    let def_v = reg_read_sz(hp, "default");
                    win::RegCloseKey(hp);
                    (true, def_v)
                } else {
                    (false, None)
                };
                let supported = current_val.is_some() || has_ndi_param;
                props.push(NicPropSlot {
                    json_key,
                    current_val,
                    ndi_default,
                    supported,
                });
            }
        }
        win::RegCloseKey(hk);

        out.push(DiscoveredNic {
            class_key: sub,
            guid: format_braced_guid(&guid),
            driver_desc,
            conn_name,
            device_instance_id,
            props,
            is_physical,
            is_present,
            protected,
        });
    }
    win::RegCloseKey(hk_class);
    out
}

/// Active, connected-to-bus, non-protected physical gaming NICs only.
#[cfg(target_os = "windows")]
fn gaming_nics() -> Vec<DiscoveredNic> {
    unsafe {
        discover_all_nics()
            .into_iter()
            .filter(|n| n.is_physical && n.is_present && !n.protected)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Windows native layer: TCP global helpers
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
unsafe fn read_tcp1323_from_registry() -> Option<String> {
    let hk = reg_open(
        win::HKEY_LOCAL_MACHINE,
        win::TCPIP_PARAMS,
        win::KEY_READ | win::KEY_WOW64_64KEY,
    )?;
    let v = reg_read_dword(hk, "Tcp1323Opts");
    win::RegCloseKey(hk);
    v.map(|val| {
        if val & 2 != 0 {
            "enabled"
        } else {
            "disabled"
        }
        .to_string()
    })
}

#[cfg(target_os = "windows")]
unsafe fn snapshot_tcp_global() -> TcpStackSnapshot {
    let mut snap = TcpStackSnapshot::default();
    let out = run_netsh(&["int", "tcp", "show", "global"]);
    if !out.trim().is_empty() {
        let (ts, ecn, rss) = parse_netsh_tcp_global(&out);
        if ts.is_some() || ecn.is_some() || rss.is_some() {
            snap.timestamps = ts;
            snap.ecn = ecn;
            snap.rss = rss;
        }
    }
    if snap.timestamps.is_none() {
        snap.timestamps = read_tcp1323_from_registry();
    }
    snap
}

#[cfg(target_os = "windows")]
fn msi_props_path(device_instance_id: &str) -> String {
    format!(
        r"SYSTEM\CurrentControlSet\Enum\{}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties",
        device_instance_id
    )
}

#[cfg(target_os = "windows")]
fn is_pci_instance(device_instance_id: &str) -> bool {
    let trimmed = device_instance_id.trim();
    let bytes = trimmed.as_bytes();
    bytes.len() > 4
        && bytes[..4].eq_ignore_ascii_case(b"PCI\\")
        && !trimmed.contains("..")
}

/// Full snapshot of the current network gaming state: TCP global settings,
/// per-interface latency values, 11 NIC advanced properties, PCIe MSI state.
#[cfg(target_os = "windows")]
pub fn snapshot_network_gaming_state_native() -> (
    TcpStackSnapshot,
    Vec<NetworkAdapterPropsEntry>,
    Vec<NetAdapterMsiEntry>,
) {
    unsafe {
        let mut tcp = snapshot_tcp_global();
        let mut props_out = Vec::new();
        let mut msi_out = Vec::new();
        for nic in gaming_nics() {
            // Per-interface latency values.
            if let Some(hk) =
                open_tcp_interface_key(&nic.guid, win::KEY_READ | win::KEY_WOW64_64KEY)
            {
                tcp.interfaces.push(TcpInterfaceLatencyEntry {
                    guid: nic.guid.clone(),
                    tcp_ack_frequency: reg_read_dword(hk, "TcpAckFrequency"),
                    tcp_no_delay: reg_read_dword(hk, "TCPNoDelay"),
                });
                win::RegCloseKey(hk);
            }
            // 11 NIC advanced properties (1-to-1 with PowerShell active_state.json).
            let mut map = BTreeMap::new();
            for &(json_key, _reg_keyword, _, _) in NIC_GAMING_MAP {
                let current = nic
                    .props
                    .iter()
                    .find(|p| p.json_key == json_key)
                    .and_then(|p| p.current_val.clone());
                map.insert(json_key.to_string(), current);
            }
            props_out.push(NetworkAdapterPropsEntry {
                adapter_name: nic.conn_name.clone(),
                interface_desc: nic.driver_desc.clone(),
                properties: map,
            });
            // PCIe MSI state.
            if is_pci_instance(&nic.device_instance_id) {
                let rel = msi_props_path(&nic.device_instance_id);
                let orig = reg_open(
                    win::HKEY_LOCAL_MACHINE,
                    &rel,
                    win::KEY_READ | win::KEY_WOW64_64KEY,
                )
                .and_then(|h| {
                    let v = reg_read_dword(h, "MSISupported");
                    win::RegCloseKey(h);
                    v
                });
                msi_out.push(NetAdapterMsiEntry {
                    adapter_name: nic.conn_name.clone(),
                    pnp_device_id: nic.device_instance_id.clone(),
                    registry_path: format!("HKLM:\\{}", rel),
                    original_msi: orig,
                });
            }
        }
        (tcp, props_out, msi_out)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_network_gaming_state_native() -> (
    TcpStackSnapshot,
    Vec<NetworkAdapterPropsEntry>,
    Vec<NetAdapterMsiEntry>,
) {
    (TcpStackSnapshot::default(), Vec::new(), Vec::new())
}

/// Applies the gaming stack to every non-protected physical NIC and returns
/// the MSI backup entries (with the original `MSISupported` values).
#[cfg(target_os = "windows")]
pub fn apply_network_gaming_optimizations_native() -> Vec<NetAdapterMsiEntry> {
    unsafe {
        let nics = gaming_nics();
        let (dpi_bypass, _) = detect_zapret_windivert_probe();

        // Per-interface latency values (existing physical gaming NIC interfaces only).
        for nic in &nics {
            if let Some(hk) =
                open_tcp_interface_key(&nic.guid, win::KEY_WRITE | win::KEY_WOW64_64KEY)
            {
                let _ = reg_write_dword(hk, "TCPNoDelay", 1);
                let _ = reg_write_dword(hk, "TcpAckFrequency", 1);
                win::RegCloseKey(hk);
            }
        }

        // Global TCP settings; never downgrade timestamps when DPI bypass is
        // active (Zapret / WinDivert / winws) or when timestamps are already enabled.
        let current_ts = snapshot_tcp_global().timestamps;
        let ts_val = if should_preserve_tcp_timestamps(current_ts.as_deref(), dpi_bypass) {
            "enabled"
        } else {
            "disabled"
        };
        let ts_arg = format!("timestamps={ts_val}");
        let _ = run_netsh(&[
            "int",
            "tcp",
            "set",
            "global",
            &ts_arg,
            "ecncapability=disabled",
            "rss=enabled",
        ]);

        // 11 NIC advanced properties (gaming value "0" on supported driver keywords only).
        let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
        for nic in &nics {
            let sub_path = format!(r"{}\{}", class_root, nic.class_key);
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                &sub_path,
                win::KEY_WRITE | win::KEY_WOW64_64KEY,
            ) {
                for &(json_key, reg_keyword, gaming_val, _) in NIC_GAMING_MAP {
                    if nic.props.iter().any(|p| p.json_key == json_key && p.supported) {
                        let _ = reg_write_sz(hk, reg_keyword, gaming_val);
                    }
                }
                win::RegCloseKey(hk);
            }
        }

        // PCIe MSI enablement with backup of the original value.
        let mut msi_out = Vec::new();
        for nic in &nics {
            if !is_pci_instance(&nic.device_instance_id) {
                continue;
            }
            let rel = msi_props_path(&nic.device_instance_id);
            let orig = reg_open(
                win::HKEY_LOCAL_MACHINE,
                &rel,
                win::KEY_READ | win::KEY_WOW64_64KEY,
            )
            .and_then(|h| {
                let v = reg_read_dword(h, "MSISupported");
                win::RegCloseKey(h);
                v
            });
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                &rel,
                win::KEY_WRITE | win::KEY_WOW64_64KEY,
            )
            .or_else(|| reg_create_key(win::HKEY_LOCAL_MACHINE, &rel))
            {
                let _ = reg_write_dword(hk, "MSISupported", 1);
                win::RegCloseKey(hk);
            }
            msi_out.push(NetAdapterMsiEntry {
                adapter_name: nic.conn_name.clone(),
                pnp_device_id: nic.device_instance_id.clone(),
                registry_path: format!("HKLM:\\{}", rel),
                original_msi: orig,
            });
        }
        msi_out
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_network_gaming_optimizations_native() -> Vec<NetAdapterMsiEntry> {
    Vec::new()
}

/// Restores the network gaming state from previously captured snapshots.
#[cfg(target_os = "windows")]
pub fn restore_network_gaming_state_native(
    tcp: Option<&TcpStackSnapshot>,
    legacy_ifaces: &[TcpInterfaceLatencyEntry],
    nic_props: &[NetworkAdapterPropsEntry],
    nic_msi: &[NetAdapterMsiEntry],
) {
    unsafe {
        let all_nics = discover_all_nics();

        // 1) Per-interface TCPNoDelay / TcpAckFrequency restore.
        let mut entries: Vec<&TcpInterfaceLatencyEntry> = Vec::new();
        if let Some(t) = tcp {
            entries.extend(t.interfaces.iter());
        }
        entries.extend(legacy_ifaces.iter());
        let mut seen: HashSet<String> = HashSet::new();
        for e in entries {
            if !is_valid_interface_guid(&e.guid) {
                continue;
            }
            let canonical_bare = strip_guid_braces(&e.guid).to_ascii_lowercase();
            if !seen.insert(canonical_bare) {
                continue;
            }
            // Never touch adapters that are protected or virtual (Wintun, TAP, WireGuard, Apple, etc.).
            if all_nics
                .iter()
                .any(|n| n.protected && guids_equal(&n.guid, &e.guid))
            {
                continue;
            }
            if let Some(hk) =
                open_tcp_interface_key(&e.guid, win::KEY_WRITE | win::KEY_WOW64_64KEY)
            {
                match e.tcp_no_delay {
                    Some(v) => {
                        let _ = reg_write_dword(hk, "TCPNoDelay", v);
                    }
                    None => {
                        let _ = reg_delete_value(hk, "TCPNoDelay");
                    }
                }
                match e.tcp_ack_frequency {
                    Some(v) => {
                        let _ = reg_write_dword(hk, "TcpAckFrequency", v);
                    }
                    None => {
                        let _ = reg_delete_value(hk, "TcpAckFrequency");
                    }
                }
                win::RegCloseKey(hk);
            }
        }

        // 2) Global TCP settings restore (validated values with PowerShell safe fallbacks).
        // Protect Zapret/WinDivert if installed after the snapshot was taken.
        if let Some(t) = tcp {
            let (dpi_bypass, _) = detect_zapret_windivert_probe();
            let ts_mode = if dpi_bypass {
                "enabled"
            } else {
                sanitize_netsh_restore_mode(t.timestamps.as_deref(), "enabled")
            };
            let ts_arg = format!("timestamps={ts_mode}");
            let ecn_arg = format!(
                "ecncapability={}",
                sanitize_netsh_restore_mode(t.ecn.as_deref(), "disabled")
            );
            let rss_arg = format!(
                "rss={}",
                sanitize_netsh_restore_mode(t.rss.as_deref(), "enabled")
            );
            let _ = run_netsh(&[
                "int", "tcp", "set", "global", &ts_arg, &ecn_arg, &rss_arg,
            ]);
        }

        // 3) 11 NIC advanced properties restore (non-protected physical NICs only).
        let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
        if nic_props.is_empty() {
            for nic in all_nics.iter().filter(|n| !n.protected && n.is_present) {
                let sub_path = format!(r"{}\{}", class_root, nic.class_key);
                let Some(hk) = reg_open(
                    win::HKEY_LOCAL_MACHINE,
                    &sub_path,
                    win::KEY_WRITE | win::KEY_WOW64_64KEY,
                ) else {
                    continue;
                };
                for &(json_key, reg_keyword, _, default_restore) in NIC_GAMING_MAP {
                    if let Some(slot) = nic.props.iter().find(|p| p.json_key == json_key) {
                        if slot.supported && slot.current_val.is_some() {
                            if let Some(dv) = default_restore.or(slot.ndi_default.as_deref()) {
                                let _ = reg_write_sz(hk, reg_keyword, dv);
                            }
                        }
                    }
                }
                win::RegCloseKey(hk);
            }
        } else {
            for entry in nic_props {
                if is_protected_or_virtual_adapter(&entry.adapter_name, &entry.interface_desc) {
                    continue;
                }
                let name_matches: Vec<&DiscoveredNic> = if !entry.adapter_name.is_empty() {
                    all_nics
                        .iter()
                        .filter(|n| {
                            !n.protected && n.conn_name.eq_ignore_ascii_case(&entry.adapter_name)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let matched_nics: Vec<&DiscoveredNic> = if !name_matches.is_empty() {
                    name_matches
                } else if !entry.interface_desc.is_empty() {
                    all_nics
                        .iter()
                        .filter(|n| {
                            !n.protected
                                && n.driver_desc.eq_ignore_ascii_case(&entry.interface_desc)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                for nic in matched_nics {
                    let sub_path = format!(r"{}\{}", class_root, nic.class_key);
                    let Some(hk) = reg_open(
                        win::HKEY_LOCAL_MACHINE,
                        &sub_path,
                        win::KEY_WRITE | win::KEY_WOW64_64KEY,
                    ) else {
                        continue;
                    };
                    for (json_key, orig) in &entry.properties {
                        let Some(&(_, reg_keyword, _, default_restore)) = NIC_GAMING_MAP
                            .iter()
                            .find(|&&(jk, _, _, _)| jk == json_key.as_str())
                        else {
                            continue;
                        };
                        let Some(slot) = nic.props.iter().find(|p| p.json_key == json_key.as_str())
                        else {
                            continue;
                        };
                        if !slot.supported {
                            continue;
                        }
                        match orig {
                            Some(v) => {
                                let _ = reg_write_sz(hk, reg_keyword, v);
                            }
                            None => {
                                if let Some(dv) = slot.ndi_default.as_deref().or(default_restore) {
                                    if slot.current_val.is_some() {
                                        let _ = reg_write_sz(hk, reg_keyword, dv);
                                    }
                                } else {
                                    let _ = reg_delete_value(hk, reg_keyword);
                                }
                            }
                        }
                    }
                    win::RegCloseKey(hk);
                }
            }
        }

        // 4) MSI restore (strictly validated existing Enum\PCI MSI subkeys only).
        for entry in nic_msi {
            let Some(rel) = validated_nic_msi_subkey(&entry.registry_path) else {
                continue;
            };
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                rel,
                win::KEY_WRITE | win::KEY_WOW64_64KEY,
            ) {
                match entry.original_msi {
                    Some(v) => {
                        let _ = reg_write_dword(hk, "MSISupported", v);
                    }
                    None => {
                        let _ = reg_delete_value(hk, "MSISupported");
                    }
                }
                win::RegCloseKey(hk);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn restore_network_gaming_state_native(
    _tcp: Option<&TcpStackSnapshot>,
    _legacy_ifaces: &[TcpInterfaceLatencyEntry],
    _nic_props: &[NetworkAdapterPropsEntry],
    _nic_msi: &[NetAdapterMsiEntry],
) {
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic only — zero live registry / netsh access)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_adapter_and_guid_validation() {
        // Protected connection names (Apple iPhone USB / WWAN placeholder).
        assert!(is_protected_or_virtual_adapter("Ethernet 2", ""));
        assert!(is_protected_or_virtual_adapter("  ethernet 2  ", "Apple iPhone USB"));
        assert!(is_protected_or_virtual_adapter("wwan99", ""));
        assert!(is_protected_or_virtual_adapter("WWAN99", ""));
        // Protected by substring (conn name or driver description).
        assert!(is_protected_or_virtual_adapter("Wintun Userspace Tunnel", "Wintun Adapter"));
        assert!(is_protected_or_virtual_adapter("Hyper-V Virtual Ethernet", "Microsoft"));
        assert!(is_protected_or_virtual_adapter("WireGuard Tunnel", "WireGuard Tunnel Adapter"));
        assert!(is_protected_or_virtual_adapter("Local Area Connection", "Bluetooth Device"));
        assert!(is_protected_or_virtual_adapter("Something", "VMware Virtual Ethernet Adapter"));
        assert!(is_protected_or_virtual_adapter("Loopback Pseudo-Interface", ""));
        // Allowed physical gaming NICs.
        assert!(!is_protected_or_virtual_adapter(
            "Ethernet",
            "Realtek PCIe 2.5GbE Family Controller"
        ));
        assert!(!is_protected_or_virtual_adapter("Wi-Fi", "Intel(R) Wi-Fi 6E AX210 160MHz"));
        // GUID validation (including mismatched single-brace rejection).
        assert!(is_valid_interface_guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"));
        assert!(is_valid_interface_guid("{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}"));
        assert!(is_valid_interface_guid("12345678-1234-1234-1234-123456789abc"));
        assert!(!is_valid_interface_guid("{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"));
        assert!(!is_valid_interface_guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}"));
        assert!(!is_valid_interface_guid(""));
        assert!(!is_valid_interface_guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeee")); // 35 chars
        assert!(!is_valid_interface_guid("zzzzzzzz-bbbb-cccc-dddd-eeeeeeeeeeee")); // non-hex
        assert!(!is_valid_interface_guid("aaaaaaaa_bbbb-cccc-dddd-eeeeeeeeeeee")); // wrong separator
        assert!(!is_valid_interface_guid("aaaaaaaa-bbbb-cccc-eeeeeeeeeeee")); // too short

        // Canonical braced formatting & brace-insensitive comparison.
        assert_eq!(
            format_braced_guid("6a5c1d19-3d79-4f75-a2cb-4fd972e51726"),
            "{6a5c1d19-3d79-4f75-a2cb-4fd972e51726}"
        );
        assert_eq!(
            format_braced_guid("{6A5C1D19-3D79-4F75-A2CB-4FD972E51726}"),
            "{6A5C1D19-3D79-4F75-A2CB-4FD972E51726}"
        );
        assert!(guids_equal(
            "{6A5C1D19-3D79-4F75-A2CB-4FD972E51726}",
            "6a5c1d19-3d79-4f75-a2cb-4fd972e51726"
        ));
    }

    #[test]
    fn test_zapret_timestamps_guard_and_netsh_parser() {
        let en = "Global parameters\n\
-----------------------------------------------\n\
Receive Window (RWIN) scaling state:          enabled\n\
Receive Window Auto-Tuning Level:             normal\n\
RFC 1323 windows scaling:                     enabled\n\
ECN capability:                               disabled\n\
ECN on receiving:                             disabled\n\
Receive-Side Scaling State:                   enabled\n";
        let ru = "Глобальные параметры\n\
-----------------------------------------------\n\
Окно приема (RWIN) масштабирования состояния: включено\n\
Автоматическая настройка окна приема:         обычная\n\
Масштабирование окон RFC 1323:                включено\n\
ECN возможности:                              отключено\n\
Состояние масштабирования стороны приема:     включено\n";
        let expected = (
            Some("enabled".to_string()),
            Some("disabled".to_string()),
            Some("enabled".to_string()),
        );
        assert_eq!(parse_netsh_tcp_global(en), expected);
        assert_eq!(parse_netsh_tcp_global(ru), expected);
        assert_eq!(parse_netsh_tcp_global(""), (None, None, None));
        // Garbage in, nothing out (no crash).
        assert_eq!(parse_netsh_tcp_global("random output"), (None, None, None));

        // Real Windows 11 netsh format + Russian two-word "по умолчанию" + unknown locale fallback.
        let win11_real = "Querying active state...\n\n\
TCP Global Parameters\n\
----------------------------------------------\n\
Receive-Side Scaling State          : enabled \n\
ECN Capability                      : по умолчанию \n\
RFC 1323 Timestamps                 : disabled \n";
        assert_eq!(
            parse_netsh_tcp_global(win11_real),
            (
                Some("disabled".to_string()),
                Some("default".to_string()),
                Some("enabled".to_string()),
            )
        );
        let de_unknown = "RFC 1323-Zeitstempel : aktiviert\nECN-Funktion : deaktiviert\n";
        assert_eq!(parse_netsh_tcp_global(de_unknown), (None, None, None));

        // Zapret guard: DPI bypass always preserves timestamps.
        assert!(should_preserve_tcp_timestamps(None, true));
        assert!(should_preserve_tcp_timestamps(Some("disabled"), true));
        // Already-enabled timestamps are never downgraded.
        assert!(should_preserve_tcp_timestamps(Some("enabled"), false));
        assert!(should_preserve_tcp_timestamps(Some("ENABLED"), false));
        assert!(should_preserve_tcp_timestamps(Some(" enabled "), false));
        // Otherwise timestamps may be disabled.
        assert!(!should_preserve_tcp_timestamps(Some("disabled"), false));
        assert!(!should_preserve_tcp_timestamps(None, false));
    }

    #[test]
    fn test_powershell_active_state_network_json_compat() {
        // TcpStackSnapshot as written by active_state.json (including signed -1 DWORD & null Interfaces).
        let tcp_json = r#"{
            "Timestamps": "disabled",
            "ECN": "disabled",
            "RSS": "enabled",
            "Interfaces": [
                { "Guid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "TcpAckFrequency": 1, "TCPNoDelay": 1 },
                { "Guid": "11111111-2222-3333-4444-555555555555" },
                { "Guid": "{22222222-3333-4444-5555-666666666666}", "TcpAckFrequency": -1, "TCPNoDelay": null }
            ]
        }"#;
        let tcp: TcpStackSnapshot = serde_json::from_str(tcp_json).unwrap();
        assert_eq!(tcp.timestamps.as_deref(), Some("disabled"));
        assert_eq!(tcp.ecn.as_deref(), Some("disabled"));
        assert_eq!(tcp.rss.as_deref(), Some("enabled"));
        assert_eq!(tcp.interfaces.len(), 3);
        assert_eq!(tcp.interfaces[0].tcp_ack_frequency, Some(1));
        assert_eq!(tcp.interfaces[0].tcp_no_delay, Some(1));
        assert_eq!(tcp.interfaces[1].tcp_ack_frequency, None);
        assert_eq!(tcp.interfaces[1].tcp_no_delay, None);
        assert_eq!(tcp.interfaces[2].tcp_ack_frequency, Some(0xFFFF_FFFF));
        assert_eq!(tcp.interfaces[2].tcp_no_delay, None);
        let tcp_round = serde_json::to_string(&tcp).unwrap();
        assert_eq!(serde_json::from_str::<TcpStackSnapshot>(&tcp_round).unwrap(), tcp);

        let tcp_null_ifaces: TcpStackSnapshot =
            serde_json::from_str(r#"{ "Timestamps": "ENABLED", "Interfaces": null }"#).unwrap();
        assert!(tcp_null_ifaces.interfaces.is_empty());
        assert_eq!(
            sanitize_netsh_restore_mode(tcp_null_ifaces.timestamps.as_deref(), "disabled"),
            "enabled"
        );

        // NetworkAdapterPropsEntry: PowerShell flat hashtable (null = absent, numeric / array tolerated).
        let props_json = r#"{
            "AdapterName": "Ethernet",
            "InterfaceDesc": "Realtek Gaming 2.5GbE Family Controller",
            "FlowControl": "3",
            "InterruptModeration": "0",
            "EEE": 1,
            "RscIPv4": ["1"],
            "GreenEthernet": null
        }"#;
        let props: NetworkAdapterPropsEntry = serde_json::from_str(props_json).unwrap();
        assert_eq!(props.adapter_name, "Ethernet");
        assert_eq!(props.interface_desc, "Realtek Gaming 2.5GbE Family Controller");
        assert_eq!(props.properties.get("FlowControl"), Some(&Some("3".to_string())));
        assert_eq!(props.properties.get("InterruptModeration"), Some(&Some("0".to_string())));
        assert_eq!(props.properties.get("EEE"), Some(&Some("1".to_string())));
        assert_eq!(props.properties.get("RscIPv4"), Some(&Some("1".to_string())));
        assert_eq!(props.properties.get("GreenEthernet"), Some(&None));
        let props_round = serde_json::to_string(&props).unwrap();
        assert!(props_round.contains("\"FlowControl\":\"3\""));
        assert!(props_round.contains("\"GreenEthernet\":null"));
        assert_eq!(
            serde_json::from_str::<NetworkAdapterPropsEntry>(&props_round).unwrap(),
            props
        );

        // NetAdapterMsiEntry (NetAdapterMsiConfig) + strict MSI registry path validation.
        let msi_json = r#"{
            "AdapterName": "Ethernet",
            "PnpDeviceId": "PCI\\VEN_10EC&DEV_8168&SUBSYS_C0771462&REV_15\\4&2B0E4D2&0&00E4",
            "RegistryPath": "HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10EC&DEV_8168&SUBSYS_C0771462&REV_15\\000000\\Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties",
            "OriginalMsi": 0
        }"#;
        let msi: NetAdapterMsiEntry = serde_json::from_str(msi_json).unwrap();
        assert_eq!(msi.adapter_name, "Ethernet");
        assert_eq!(msi.original_msi, Some(0));
        assert!(msi.registry_path.starts_with("HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\"));
        assert_eq!(
            validated_nic_msi_subkey(&msi.registry_path),
            Some("SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10EC&DEV_8168&SUBSYS_C0771462&REV_15\\000000\\Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties")
        );
        assert_eq!(
            validated_nic_msi_subkey("HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\..\\Services\\Tcpip"),
            None
        );
        assert_eq!(
            validated_nic_msi_subkey("HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10EC\\0000\\WrongSubkey"),
            None
        );
        // Non-ASCII UTF-8 paths must never panic on prefix slicing.
        assert_eq!(validated_nic_msi_subkey("€€€"), None);
        assert_eq!(validated_nic_msi_subkey("абвгдеж"), None);
        assert_eq!(validated_nic_msi_subkey("HKLMé\\SYSTEM"), None);
        let msi_round = serde_json::to_string(&msi).unwrap();
        assert_eq!(serde_json::from_str::<NetAdapterMsiEntry>(&msi_round).unwrap(), msi);

        // Out-of-range / invalid DWORD rejection.
        assert!(serde_json::from_str::<TcpInterfaceLatencyEntry>(
            r#"{ "Guid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "TCPNoDelay": 5000000000 }"#
        )
        .is_err());
        assert!(serde_json::from_str::<TcpInterfaceLatencyEntry>(
            r#"{ "Guid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "TCPNoDelay": -3000000000 }"#
        )
        .is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_live_readonly_network_snapshot_win32_ffi() {
        let (tcp, props, msi) = snapshot_network_gaming_state_native();
        assert!(matches!(
            tcp.timestamps.as_deref(),
            Some("enabled" | "disabled" | "default") | None
        ));
        for iface in &tcp.interfaces {
            assert!(is_valid_interface_guid(&iface.guid));
            assert!(iface.guid.starts_with('{') && iface.guid.ends_with('}'));
        }
        for p in &props {
            assert!(!is_protected_or_virtual_adapter(
                &p.adapter_name,
                &p.interface_desc
            ));
            assert_eq!(p.properties.len(), NIC_GAMING_MAP.len());
            let js = serde_json::to_string(p).expect("serialize live NIC props");
            let back: NetworkAdapterPropsEntry =
                serde_json::from_str(&js).expect("roundtrip live NIC props");
            assert_eq!(&back, p);
        }
        for m in &msi {
            assert!(validated_nic_msi_subkey(&m.registry_path).is_some());
            let js = serde_json::to_string(m).expect("serialize live NIC MSI");
            let back: NetAdapterMsiEntry =
                serde_json::from_str(&js).expect("roundtrip live NIC MSI");
            assert_eq!(&back, m);
        }
    }
}
