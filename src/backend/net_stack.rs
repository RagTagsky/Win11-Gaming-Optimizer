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
use crate::backend::config::resolve_system32_binary;
#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use crate::backend::win_hw::is_service_registered;

// ---------------------------------------------------------------------------
// Data types (active_state.json compatible)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TcpInterfaceLatencyEntry {
    #[serde(rename = "Guid")]
    pub guid: String,
    #[serde(rename = "TcpAckFrequency", default)]
    pub tcp_ack_frequency: Option<u32>,
    #[serde(rename = "TCPNoDelay", default)]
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
    #[serde(rename = "Interfaces", default)]
    pub interfaces: Vec<TcpInterfaceLatencyEntry>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NetAdapterMsiEntry {
    #[serde(rename = "AdapterName")]
    pub adapter_name: String,
    #[serde(rename = "PnpDeviceId")]
    pub pnp_device_id: String,
    #[serde(rename = "RegistryPath")]
    pub registry_path: String, // "HKLM:\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\...\\Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties"
    #[serde(rename = "OriginalMsi", default)]
    pub original_msi: Option<u32>,
}

/// Flat JSON-compatible snapshot of the 11 NIC gaming properties.
/// Deserializes PowerShell's flat hashtable 1-to-1:
/// `{ "AdapterName": "Ethernet", "FlowControl": "3", "GreenEthernet": null, ... }`
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct NetworkAdapterPropsEntry {
    #[serde(rename = "AdapterName")]
    pub adapter_name: String,
    #[serde(rename = "InterfaceDesc", default)]
    pub interface_desc: String,
    #[serde(flatten, default)]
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

/// Accepts `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` or the same without braces
/// (hex digits + 4 hyphens in `8-4-4-4-12` layout).
pub fn is_valid_interface_guid(guid: &str) -> bool {
    let s = guid.trim();
    let s = s.strip_prefix('{').unwrap_or(s);
    let s = s.strip_suffix('}').unwrap_or(s);
    if s.len() != 36 {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if *c != '-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn normalize_netsh_value(raw: &str) -> String {
    let v = raw.trim();
    match v.to_lowercase().as_str() {
        "enabled" | "включено" => "enabled".to_string(),
        "disabled" | "отключено" => "disabled".to_string(),
        "default" | "по" => "default".to_string(),
        _ => v.to_string(),
    }
}

/// Parses `netsh int tcp show global` output (English + Russian).
/// Returns `(timestamps, ecn, rss)` normalized to
/// `"enabled" | "disabled" | "default"`.
pub fn parse_netsh_tcp_global(output: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut timestamps = None;
    let mut ecn = None;
    let mut rss = None;
    for line in output.lines() {
        let lower = line.to_lowercase();
        let Some(value) = line.split(':').nth(1) else {
            continue;
        };
        let value = normalize_netsh_value(value.trim());
        if lower.contains("rfc 1323") {
            timestamps = Some(value);
        } else if lower.contains("ecn") {
            ecn = Some(value);
        } else if lower.contains("receive-side scaling state")
            || lower.contains("масштабирования стороны приема")
        {
            rss = Some(value);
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
            .map(|s| s.eq_ignore_ascii_case("enabled"))
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Windows native layer: FFI declarations
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
#[allow(non_snake_case, clashing_extern_declarations)]
mod win {
    use std::ffi::c_void;

    pub type HKEY = usize;

    pub const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002 as usize;
    pub const KEY_READ: u32 = 0x0002_0019;
    pub const KEY_WRITE: u32 = 0x0002_0006;
    pub const KEY_WOW64_64KEY: u32 = 0x0000_0100;
    pub const REG_SZ: u32 = 1;
    pub const REG_DWORD: u32 = 4;

    pub const CLASS_GUID: &str = r"{4d36e972-e325-11ce-bfc1-08002be10318}";
    pub const CLASS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Class\";
    pub const NETWORK_ROOT: &str =
        r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}";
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

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateProcessW(
            lpApplicationName: *const u16,
            lpCommandLine: *mut u16,
            lpProcessAttributes: *mut c_void,
            lpThreadAttributes: *mut c_void,
            bInheritHandles: i32,
            dwCreationFlags: u32,
            lpEnvironment: *mut c_void,
            lpCurrentDirectory: *mut c_void,
            lpStartupInfo: *const STARTUPINFOW,
            lpProcessInformation: *mut PROCESS_INFORMATION,
        ) -> i32;
        pub fn CreatePipe(
            hReadPipe: *mut isize,
            hWritePipe: *mut isize,
            lpPipeAttributes: *mut SECURITY_ATTRIBUTES,
            nSize: u32,
        ) -> i32;
        pub fn ReadFile(
            hFile: isize,
            lpBuffer: *mut u8,
            nNumberOfBytesToRead: u32,
            lpNumberOfBytesRead: *mut u32,
            lpOverlapped: *mut c_void,
        ) -> i32;
        pub fn CloseHandle(hObject: isize) -> i32;
        pub fn WaitForSingleObject(hHandle: isize, dwMilliseconds: u32) -> u32;
        pub fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        pub fn Process32FirstW(hSnapshot: isize, lppe: *mut PROCESS32W) -> i32;
        pub fn Process32NextW(hSnapshot: isize, lppe: *mut PROCESS32W) -> i32;
    }

    #[repr(C)]
    pub struct SECURITY_ATTRIBUTES {
        pub nLength: u32,
        pub lpSecurityDescriptor: *mut c_void,
        pub bInheritHandle: i32,
    }

    #[repr(C)]
    pub struct STARTUPINFOW {
        pub cb: u32,
        pub lpReserved: *mut u8,
        pub lpDesktop: *mut u16,
        pub lpTitle: *mut u16,
        pub dwX: u32,
        pub dwY: u32,
        pub dwXSize: u32,
        pub dwYSize: u32,
        pub dwXCountChars: u32,
        pub dwYCountChars: u32,
        pub dwFillAttribute: u32,
        pub dwFlags: u32,
        pub wShowWindow: u16,
        pub cbReserved2: u16,
        pub lpReserved2: *mut u8,
        pub hStdInput: isize,
        pub hStdOutput: isize,
        pub hStdError: isize,
    }

    #[repr(C)]
    pub struct PROCESS_INFORMATION {
        pub hProcess: isize,
        pub hThread: isize,
        pub dwProcessId: u32,
        pub dwThreadId: u32,
    }

    #[repr(C)]
    pub struct PROCESS32W {
        pub dwSize: u32,
        pub cntUsage: u32,
        pub th32ProcessID: u32,
        pub th32DefaultHeapID: usize,
        pub th32ModuleID: u32,
        pub cntThreads: u32,
        pub th32ParentProcessID: u32,
        pub pcPriClassBase: i32,
        pub dwFlags: u32,
        pub szExeFile: [u16; 260],
    }
}

// ---------------------------------------------------------------------------
// Windows native layer: registry / process helpers
// ---------------------------------------------------------------------------

/// Builds a null-terminated UTF-16 string.
#[cfg(target_os = "windows")]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decodes a null-terminated UTF-16 buffer.
#[cfg(target_os = "windows")]
fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Strips surrounding braces from a GUID string.
#[cfg(target_os = "windows")]
fn strip_guid_braces(guid: &str) -> &str {
    let s = guid.trim();
    s.strip_prefix('{')
        .unwrap_or(s)
        .strip_suffix('}')
        .unwrap_or(s)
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
        std::ptr::null_mut(),
        &mut h,
        &mut disp,
    );
    if st == 0 {
        Some(h)
    } else {
        None
    }
}

/// Reads a `REG_SZ` value (two-pass: size query, then read).
#[cfg(target_os = "windows")]
unsafe fn reg_read_sz(h: usize, name: &str) -> Option<String> {
    let n = wide(name);
    let mut cb = 0u32;
    let st = win::RegQueryValueExW(
        h,
        n.as_ptr(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        &mut cb,
    );
    if st != 0 || cb == 0 {
        return None;
    }
    let mut buf = vec![0u16; cb as usize / 2];
    let st = win::RegQueryValueExW(
        h,
        n.as_ptr(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        buf.as_mut_ptr() as *mut u8,
        &mut cb,
    );
    if st != 0 {
        return None;
    }
    Some(wide_to_string(&buf))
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
        std::ptr::null_mut(),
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

/// Writes a `REG_DWORD` value.
#[cfg(target_os = "windows")]
unsafe fn reg_write_dword(h: usize, name: &str, val: u32) -> bool {
    let n = wide(name);
    win::RegSetValueExW(
        h,
        n.as_ptr(),
        0,
        win::REG_DWORD,
        &val as *const u32 as *const u8,
        4,
    ) == 0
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

/// Detects running `winws.exe` / `winws2.exe` via a Toolhelp32 snapshot.
#[cfg(target_os = "windows")]
fn is_winws_running() -> bool {
    unsafe {
        // TH32CS_SNAPPROCESS == 0x2
        let snap = win::CreateToolhelp32Snapshot(0x2, 0);
        if snap <= 0 {
            return false;
        }
        let mut pe: win::PROCESS32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<win::PROCESS32W>() as u32;
        let mut found = false;
        if win::Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let name = wide_to_string(&pe.szExeFile);
                if name.eq_ignore_ascii_case("winws.exe")
                    || name.eq_ignore_ascii_case("winws2.exe")
                {
                    found = true;
                    break;
                }
                if win::Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        win::CloseHandle(snap);
        found
    }
}

/// Runs `cmd_line` (netsh) with `CREATE_NO_WINDOW` and captures stdout.
#[cfg(target_os = "windows")]
fn run_capture(cmd_line: &str) -> String {
    unsafe {
        let Some(exe) = resolve_system32_binary("netsh.exe") else {
            return String::new();
        };
        let mut sa: win::SECURITY_ATTRIBUTES = std::mem::zeroed();
        sa.nLength = std::mem::size_of::<win::SECURITY_ATTRIBUTES>() as u32;
        sa.bInheritHandle = 1;
        let mut h_read: isize = 0;
        let mut h_write: isize = 0;
        if win::CreatePipe(&mut h_read, &mut h_write, &mut sa, 0) == 0 {
            return String::new();
        }
        let mut si: win::STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<win::STARTUPINFOW>() as u32;
        si.dwFlags = 0x0000_0100; // STARTF_USESTDHANDLES
        si.hStdOutput = h_write;
        si.hStdError = h_write;
        let mut pi: win::PROCESS_INFORMATION = std::mem::zeroed();
        let exe_w = wide(&exe.to_string_lossy());
        let cmd_w = wide(cmd_line);
        let ok = win::CreateProcessW(
            exe_w.as_ptr(),
            cmd_w.as_ptr() as *mut u16,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            CREATE_NO_WINDOW as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &si,
            &mut pi,
        );
        win::CloseHandle(h_write);
        let mut out = String::new();
        if ok != 0 {
            let mut buf = [0u8; 4096];
            loop {
                let mut got = 0u32;
                if win::ReadFile(
                    h_read,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                ) == 0
                    || got == 0
                {
                    break;
                }
                out.push_str(&String::from_utf8_lossy(&buf[..got as usize]));
            }
            win::WaitForSingleObject(pi.hProcess, 15_000);
            win::CloseHandle(pi.hThread);
            win::CloseHandle(pi.hProcess);
        }
        win::CloseHandle(h_read);
        out
    }
}

// ---------------------------------------------------------------------------
// Windows native layer: physical NIC discovery (pure registry, < 1 ms)
// ---------------------------------------------------------------------------

/// A physical adapter discovered under the network adapter class key.
#[cfg(target_os = "windows")]
struct DiscoveredNic {
    class_key: String,
    guid: String,
    driver_desc: String,
    conn_name: String,
    device_instance_id: String,
    /// `json_key -> current REG_SZ value` for keywords that already exist on
    /// the adapter (`None` when only `Ndi\params\<Keyword>` declares them).
    props: Vec<(String, Option<String>)>,
    protected: bool,
}

#[cfg(target_os = "windows")]
fn is_4digit_hex_subkey(name: &str) -> bool {
    name.len() == 4 && name.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(target_os = "windows")]
unsafe fn read_connection_name(guid: &str) -> Option<String> {
    let path = format!(r"{}\{}\Connection", win::NETWORK_ROOT, strip_guid_braces(guid));
    let h =
        reg_open(win::HKEY_LOCAL_MACHINE, &path, win::KEY_READ | win::KEY_WOW64_64KEY)?;
    let name = reg_read_sz(h, "Name");
    win::RegCloseKey(h);
    name
}

#[cfg(target_os = "windows")]
unsafe fn discover_physical_nics() -> Vec<DiscoveredNic> {
    let mut out = Vec::new();
    let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
    let Some(hk_class) = reg_open(
        win::HKEY_LOCAL_MACHINE,
        &class_root,
        win::KEY_READ | win::KEY_WOW64_64KEY,
    ) else {
        return out;
    };
    let mut idx = 0u32;
    loop {
        let mut name = [0u16; 16];
        let mut len = 15u32;
        let st = win::RegEnumKeyExW(
            hk_class,
            idx,
            name.as_mut_ptr(),
            &mut len,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if st != 0 {
            break;
        }
        idx += 1;
        let sub = wide_to_string(&name[..len as usize]);
        if !is_4digit_hex_subkey(&sub) {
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
        if characteristics & 0x04 == 0 {
            win::RegCloseKey(hk);
            continue;
        }
        let guid = reg_read_sz(hk, "NetCfgInstanceId").unwrap_or_default();
        let driver_desc = reg_read_sz(hk, "DriverDesc").unwrap_or_default();
        let device_instance_id = reg_read_sz(hk, "DeviceInstanceID").unwrap_or_default();
        let mut props = Vec::new();
        for (json_key, reg_keyword, _, _) in NIC_GAMING_MAP {
            if let Some(v) = reg_read_sz(hk, reg_keyword) {
                props.push((json_key.to_string(), Some(v)));
            } else {
                let params_path = format!(r"{}\Ndi\params\{}", sub_path, reg_keyword);
                if let Some(hp) = reg_open(
                    win::HKEY_LOCAL_MACHINE,
                    &params_path,
                    win::KEY_READ | win::KEY_WOW64_64KEY,
                ) {
                    win::RegCloseKey(hp);
                    props.push((json_key.to_string(), None));
                }
            }
        }
        win::RegCloseKey(hk);
        if !is_valid_interface_guid(&guid) {
            continue;
        }
        let conn_name = read_connection_name(&guid).unwrap_or_else(|| driver_desc.clone());
        let protected = is_protected_or_virtual_adapter(&conn_name, &driver_desc);
        out.push(DiscoveredNic {
            class_key: sub,
            guid,
            driver_desc,
            conn_name,
            device_instance_id,
            props,
            protected,
        });
    }
    win::RegCloseKey(hk_class);
    out
}

/// Non-protected physical gaming NICs only.
#[cfg(target_os = "windows")]
fn gaming_nics() -> Vec<DiscoveredNic> {
    unsafe { discover_physical_nics().into_iter().filter(|n| !n.protected).collect() }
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
    let out = run_capture("netsh.exe int tcp show global");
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

/// MSI properties subkey for a PCIe device instance.
#[cfg(target_os = "windows")]
fn msi_props_path(device_instance_id: &str) -> String {
    format!(
        r"SYSTEM\CurrentControlSet\Enum\{}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties",
        device_instance_id
    )
}

#[cfg(target_os = "windows")]
fn is_pci_instance(device_instance_id: &str) -> bool {
    device_instance_id
        .to_ascii_uppercase()
        .starts_with("PCI\\")
        && !device_instance_id.contains("..")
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
            let iface_path = format!(
                r"{}\{}",
                win::TCP_INTERFACES,
                strip_guid_braces(&nic.guid)
            );
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                &iface_path,
                win::KEY_READ | win::KEY_WOW64_64KEY,
            ) {
                tcp.interfaces.push(TcpInterfaceLatencyEntry {
                    guid: nic.guid.clone(),
                    tcp_ack_frequency: reg_read_dword(hk, "TcpAckFrequency"),
                    tcp_no_delay: reg_read_dword(hk, "TCPNoDelay"),
                });
                win::RegCloseKey(hk);
            }
            // 11 NIC advanced properties (only ones that exist on the adapter).
            let mut map = BTreeMap::new();
            for (json_key, _reg_keyword, _, _) in NIC_GAMING_MAP {
                if let Some((_, Some(v))) =
                    nic.props.iter().find(|(k, _)| k == json_key)
                {
                    map.insert(json_key.to_string(), Some(v.clone()));
                }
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
        let dpi_bypass = is_service_registered("zapret")
            || is_service_registered("WinDivert")
            || is_service_registered("WinDivert14")
            || is_winws_running();

        // Per-interface latency values (physical gaming NICs only).
        for nic in &nics {
            let iface_path = format!(
                r"{}\{}",
                win::TCP_INTERFACES,
                strip_guid_braces(&nic.guid)
            );
            if let Some(hk) = reg_create_key(win::HKEY_LOCAL_MACHINE, &iface_path) {
                let _ = reg_write_dword(hk, "TCPNoDelay", 1);
                let _ = reg_write_dword(hk, "TcpAckFrequency", 1);
                win::RegCloseKey(hk);
            }
        }

        // Global TCP settings; never downgrade timestamps when DPI bypass is
        // active (Zapret / WinDivert / winws).
        let current_ts = read_tcp1323_from_registry();
        let ts_val = if should_preserve_tcp_timestamps(current_ts.as_deref(), dpi_bypass) {
            "enabled"
        } else {
            "disabled"
        };
        let _ = run_capture(&format!(
            "netsh.exe int tcp set global timestamps={} ecncapability=disabled rss=enabled",
            ts_val
        ));

        // 11 NIC advanced properties (gaming value "0").
        let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
        for nic in &nics {
            let sub_path = format!(r"{}\{}", class_root, nic.class_key);
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                &sub_path,
                win::KEY_WRITE | win::KEY_WOW64_64KEY,
            ) {
                for (json_key, reg_keyword, gaming_val, _) in NIC_GAMING_MAP {
                    if nic.props.iter().any(|(k, _)| k == json_key) {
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
        let all_nics = discover_physical_nics();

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
            if !seen.insert(e.guid.to_lowercase()) {
                continue;
            }
            // Never touch adapters that are currently protected / virtual.
            if all_nics.iter().any(|n| {
                n.protected && n.guid.eq_ignore_ascii_case(&e.guid)
            }) {
                continue;
            }
            let iface_path = format!(
                r"{}\{}",
                win::TCP_INTERFACES,
                strip_guid_braces(&e.guid)
            );
            if let Some(hk) = reg_create_key(win::HKEY_LOCAL_MACHINE, &iface_path) {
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

        // 2) Global TCP settings restore (validated values only).
        if let Some(t) = tcp {
            let mut cmd = String::from("netsh.exe int tcp set global");
            let mut added = false;
            for (name, val) in [
                ("timestamps", t.timestamps.as_deref()),
                ("ecncapability", t.ecn.as_deref()),
                ("rss", t.rss.as_deref()),
            ] {
                if let Some(v) = val {
                    if matches!(v, "enabled" | "disabled" | "default") {
                        cmd.push(' ');
                        cmd.push_str(name);
                        cmd.push('=');
                        cmd.push_str(v);
                        added = true;
                    }
                }
            }
            if added {
                let _ = run_capture(&cmd);
            }
        }

        // 3) 11 NIC advanced properties restore.
        let class_root = format!(r"{}\{}", win::CLASS_ROOT, win::CLASS_GUID);
        if nic_props.is_empty() {
            // No snapshot: restore driver defaults for every gaming NIC.
            for nic in all_nics.iter().filter(|n| !n.protected) {
                let sub_path = format!(r"{}\{}", class_root, nic.class_key);
                let Some(hk) = reg_open(
                    win::HKEY_LOCAL_MACHINE,
                    &sub_path,
                    win::KEY_WRITE | win::KEY_WOW64_64KEY,
                ) else {
                    continue;
                };
                for (json_key, reg_keyword, _, default_restore) in NIC_GAMING_MAP {
                    if let Some((_, Some(_))) = nic.props.iter().find(|(k, _)| k == json_key) {
                        if let Some(dv) = default_restore {
                            let _ = reg_write_sz(hk, reg_keyword, dv);
                        }
                    }
                }
                win::RegCloseKey(hk);
            }
        } else {
            for entry in nic_props {
                for nic in all_nics.iter() {
                    let name_match =
                        nic.conn_name.eq_ignore_ascii_case(&entry.adapter_name);
                    let desc_match = !entry.interface_desc.is_empty()
                        && nic.driver_desc.eq_ignore_ascii_case(&entry.interface_desc);
                    if !name_match && !desc_match {
                        continue;
                    }
                    let sub_path = format!(r"{}\{}", class_root, nic.class_key);
                    let Some(hk) = reg_open(
                        win::HKEY_LOCAL_MACHINE,
                        &sub_path,
                        win::KEY_WRITE | win::KEY_WOW64_64KEY,
                    ) else {
                        continue;
                    };
                    for (json_key, orig) in &entry.properties {
                        let Some((_, reg_keyword, _, default_restore)) = NIC_GAMING_MAP
                            .iter()
                            .find(|(jk, _, _, _)| jk == json_key)
                        else {
                            continue;
                        };
                        if !nic.props.iter().any(|(k, _)| k == json_key) {
                            continue;
                        }
                        match orig {
                            Some(v) => {
                                let _ = reg_write_sz(hk, reg_keyword, v);
                            }
                            None => {
                                if let Some(dv) = default_restore {
                                    let _ = reg_write_sz(hk, reg_keyword, dv);
                                }
                            }
                        }
                    }
                    win::RegCloseKey(hk);
                }
            }
        }

        // 4) MSI restore (validated registry paths only).
        for entry in nic_msi {
            let lower = entry.registry_path.to_lowercase();
            if !lower
                .starts_with("hklm:\\system\\currentcontrolset\\enum\\pci\\")
            {
                continue;
            }
            if entry.registry_path.contains("..") {
                continue;
            }
            let rel = &entry.registry_path[6..]; // strip "HKLM:\"
            if let Some(hk) = reg_open(
                win::HKEY_LOCAL_MACHINE,
                rel,
                win::KEY_WRITE | win::KEY_WOW64_64KEY,
            )
            .or_else(|| reg_create_key(win::HKEY_LOCAL_MACHINE, rel))
            {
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
        // GUID validation.
        assert!(is_valid_interface_guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"));
        assert!(is_valid_interface_guid("{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}"));
        assert!(is_valid_interface_guid("12345678-1234-1234-1234-123456789abc"));
        assert!(!is_valid_interface_guid(""));
        assert!(!is_valid_interface_guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeee")); // 35 chars
        assert!(!is_valid_interface_guid("zzzzzzzz-bbbb-cccc-dddd-eeeeeeeeeeee")); // non-hex
        assert!(!is_valid_interface_guid("aaaaaaaa_bbbb-cccc-dddd-eeeeeeeeeeee")); // wrong separator
        assert!(!is_valid_interface_guid("aaaaaaaa-bbbb-cccc-eeeeeeeeeeee")); // too short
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
        // Zapret guard: DPI bypass always preserves timestamps.
        assert!(should_preserve_tcp_timestamps(None, true));
        assert!(should_preserve_tcp_timestamps(Some("disabled"), true));
        // Already-enabled timestamps are never downgraded.
        assert!(should_preserve_tcp_timestamps(Some("enabled"), false));
        assert!(should_preserve_tcp_timestamps(Some("ENABLED"), false));
        // Otherwise timestamps may be disabled.
        assert!(!should_preserve_tcp_timestamps(Some("disabled"), false));
        assert!(!should_preserve_tcp_timestamps(None, false));
    }

    #[test]
    fn test_powershell_active_state_network_json_compat() {
        // TcpStackSnapshot as written by active_state.json.
        let tcp_json = r#"{
            "Timestamps": "disabled",
            "ECN": "disabled",
            "RSS": "enabled",
            "Interfaces": [
                { "Guid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "TcpAckFrequency": 1, "TCPNoDelay": 1 },
                { "Guid": "11111111-2222-3333-4444-555555555555" }
            ]
        }"#;
        let tcp: TcpStackSnapshot = serde_json::from_str(tcp_json).unwrap();
        assert_eq!(tcp.timestamps.as_deref(), Some("disabled"));
        assert_eq!(tcp.ecn.as_deref(), Some("disabled"));
        assert_eq!(tcp.rss.as_deref(), Some("enabled"));
        assert_eq!(tcp.interfaces.len(), 2);
        assert_eq!(tcp.interfaces[0].tcp_ack_frequency, Some(1));
        assert_eq!(tcp.interfaces[0].tcp_no_delay, Some(1));
        assert_eq!(tcp.interfaces[1].tcp_ack_frequency, None);
        assert_eq!(tcp.interfaces[1].tcp_no_delay, None);
        let tcp_round = serde_json::to_string(&tcp).unwrap();
        assert_eq!(serde_json::from_str::<TcpStackSnapshot>(&tcp_round).unwrap(), tcp);

        // NetworkAdapterPropsEntry: PowerShell flat hashtable (null = absent).
        let props_json = r#"{
            "AdapterName": "Ethernet",
            "InterfaceDesc": "Realtek Gaming 2.5GbE Family Controller",
            "FlowControl": "3",
            "InterruptModeration": "0",
            "GreenEthernet": null
        }"#;
        let props: NetworkAdapterPropsEntry = serde_json::from_str(props_json).unwrap();
        assert_eq!(props.adapter_name, "Ethernet");
        assert_eq!(props.interface_desc, "Realtek Gaming 2.5GbE Family Controller");
        assert_eq!(props.properties.get("FlowControl"), Some(&Some("3".to_string())));
        assert_eq!(props.properties.get("InterruptModeration"), Some(&Some("0".to_string())));
        assert_eq!(props.properties.get("GreenEthernet"), Some(&None));
        let props_round = serde_json::to_string(&props).unwrap();
        assert!(props_round.contains("\"FlowControl\":\"3\""));
        assert!(props_round.contains("\"GreenEthernet\":null"));
        assert_eq!(
            serde_json::from_str::<NetworkAdapterPropsEntry>(&props_round).unwrap(),
            props
        );

        // NetAdapterMsiEntry (NetAdapterMsiConfig) as written by active_state.json.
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
        let msi_round = serde_json::to_string(&msi).unwrap();
        assert_eq!(serde_json::from_str::<NetAdapterMsiEntry>(&msi_round).unwrap(), msi);
    }
}