//! Нативный менеджер служб Windows (SCM): снимок/восстановление состояний служб для игрового режима —
//! порт `Core/ServiceManager.ps1` и секции `Services` из `Core/StateEngine.ps1` на чистый Rust (Win32 FFI, без WMI/PS).

use std::collections::HashSet;
use ServiceStartMode::*;
use crate::backend::types::{canonical_service_name, is_immutable_core_service, service_names_match};
#[cfg(target_os = "windows")]
use crate::backend::win_hw::{enumerate_live_services, read_service_start_type};

/// Одна запись снимка служб в формате PowerShell `active_state.json`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ServiceSnapshotEntry {
    #[serde(rename = "Name")] pub name: String,
    #[serde(rename = "DisplayName", default)] pub display_name: String,
    #[serde(rename = "OriginalStartupType")] pub original_startup_type: String,
    #[serde(rename = "OriginalStatus")] pub original_status: String,
}

/// Тип запуска службы (значения совпадают с Win32 `SERVICE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceStartMode { Automatic, Manual, Disabled }

impl ServiceStartMode {
    /// Разбор строкового режима; `"Auto"` нормализуется в `"Automatic"`.
    pub fn parse_start_mode(raw: &str) -> Option<ServiceStartMode> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" | "automatic" => Some(Automatic),
            "manual" | "demand" => Some(Manual),
            "disabled" => Some(Disabled),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Automatic => "Automatic",
            Manual => "Manual",
            Disabled => "Disabled",
        }
    }

    pub fn to_dword(&self) -> u32 {
        match self {
            Automatic => 2,
            Manual => 3,
            Disabled => 4,
        }
    }
}

/// Значения по умолчанию из `$defaultServiceModes` (`StateEngine.ps1`, строки 540-569).
const DEFAULT_SERVICE_MODES: &[(&str, ServiceStartMode)] = &[
    ("WSearch", Automatic), ("SysMain", Automatic), ("Spooler", Automatic), ("defragsvc", Manual),
    ("cbdhsvc", Automatic), ("CaptureService", Manual), ("CDPUserSvc", Manual), ("ConsentUxUserSvc", Manual),
    ("UdkUserSvc", Manual), ("BcastDVRUserService", Manual), ("AppXSvc", Manual), ("ClipSVC", Manual),
    ("LicenseManager", Manual), ("WpnService", Automatic), ("WpnUserService", Automatic), ("XboxGipSvc", Manual),
    ("swprv", Manual), ("VSS", Manual), ("NgcSvc", Manual), ("NgcCtnrSvc", Manual),
    ("WbioSrvc", Manual), ("wlidsvc", Manual), ("CredentialEnrollmentManagerUserSvc", Manual),
    ("CDPSvc", Automatic), ("LanmanServer", Automatic), ("bthserv", Manual), ("BthHFSrv", Manual),
    ("Audiosrv", Automatic), ("AudioEndpointBuilder", Automatic), ("AudioEndpointBldr", Automatic), ("camsvc", Manual),
];

/// Безопасный идентификатор службы (зеркало `Test-SafeServiceName`, строки 149-167).
pub fn is_safe_service_identifier(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && !t.contains("..")
        && t.chars().count() <= 128
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
}

/// Режим по умолчанию для стандартных компонентов Windows.
pub fn default_windows_service_mode(service_name: &str) -> Option<ServiceStartMode> {
    let canon = canonical_service_name(service_name);
    DEFAULT_SERVICE_MODES.iter().find(|(n, _)| canon.eq_ignore_ascii_case(n)).map(|(_, m)| *m)
}

/// Должна ли служба быть отключена в игровом режиме (зеркало `Test-ServiceShouldDisableInGaming`, строки 77-102).
pub fn should_disable_service_in_gaming(service_name: &str, blacklist: &[String], whitelist: &[String]) -> bool {
    if !is_safe_service_identifier(service_name) || is_immutable_core_service(service_name) {
        return false;
    }
    if whitelist.iter().any(|w| service_names_match(service_name, w)) {
        return false;
    }
    blacklist.iter().any(|b| service_names_match(service_name, b))
}

/// Очистка режима из снимка: отравленные `"Disabled"` для стандартных служб (`WSearch`/`Spooler`/`Audiosrv` и т.д.) исцеляются безопасным значением.
pub fn sanitize_snapshot_start_mode(canonical_name: &str, raw_mode: &str) -> ServiceStartMode {
    let mode = ServiceStartMode::parse_start_mode(raw_mode).unwrap_or(Manual);
    if mode == Disabled {
        if let Some(safe) = default_windows_service_mode(canonical_name) {
            return safe;
        }
        if is_immutable_core_service(canonical_name) {
            return Automatic;
        }
    }
    mode
}

/// Разрешение запрашиваемого имени в установленные службы (зеркало `Find-MatchingLiveServices`, строки 104-147): `_LUID`-экземпляры приоритетнее базового шаблона.
pub fn resolve_matching_service_names(requested: &str, installed_names: &[String]) -> Vec<String> {
    if !is_safe_service_identifier(requested) {
        return Vec::new();
    }
    let canon = canonical_service_name(requested).to_ascii_lowercase();
    let mut luid_matches: Vec<String> = Vec::new();
    let mut exact_matches: Vec<String> = Vec::new();
    for inst in installed_names {
        if inst.eq_ignore_ascii_case(requested) {
            exact_matches.push(inst.clone());
        } else if canonical_service_name(inst).eq_ignore_ascii_case(&canon) {
            luid_matches.push(inst.clone());
        }
    }
    let source = if !luid_matches.is_empty() { luid_matches } else { exact_matches };
    let mut seen: HashSet<String> = HashSet::new();
    source.into_iter().filter(|n| seen.insert(n.to_ascii_lowercase())).collect()
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    pub(super) fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub(super) const KEY_SET_VALUE: u32 = 0x0002;
    pub(super) const KEY_WOW64_64KEY: u32 = 0x0100;
    pub(super) const REG_DWORD: u32 = 4;
    pub(super) const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub(super) const SC_MANAGER_CONNECT: u32 = 0x0001;
    pub(super) const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
    pub(super) const SERVICE_QUERY_STATUS: u32 = 0x0004;
    pub(super) const SERVICE_START: u32 = 0x0010;
    pub(super) const SERVICE_STOP: u32 = 0x0020;
    pub(super) const SERVICE_NO_CHANGE: u32 = 0xFFFF_FFFF;
    pub(super) const SERVICE_CONTROL_STOP: u32 = 1;

    #[repr(C)]
    pub(super) struct SERVICE_STATUS {
        dw_service_type: u32, dw_current_state: u32, dw_controls_accepted: u32, dw_win32_exit_code: u32,
        dw_service_specific_exit_code: u32, dw_check_point: u32, dw_wait_hint: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        pub(super) fn RegOpenKeyExW(hKey: usize, lpSubKey: *const u16, ulOptions: u32, samDesired: u32, phkResult: *mut usize) -> i32;
        pub(super) fn RegSetValueExW(hKey: usize, lpValueName: *const u16, Reserved: u32, dwType: u32, lpData: *const u8, cbData: u32) -> i32;
        pub(super) fn RegCloseKey(hKey: usize) -> i32;
        pub(super) fn OpenSCManagerW(lpMachineName: *const u16, lpDatabaseName: *const u16, dwDesiredAccess: u32) -> usize;
        pub(super) fn OpenServiceW(hSCManager: usize, lpServiceName: *const u16, dwDesiredAccess: u32) -> usize;
        pub(super) fn ChangeServiceConfigW(hService: usize, dwServiceType: u32, dwStartType: u32, dwErrorControl: u32, lpBinaryPathName: *const u16, lpLoadOrderGroup: *const u16, lpdwTagId: *mut u32, lpDependencies: *const u16, lpServiceStartName: *const u16, lpPassword: *const u16, lpDisplayName: *const u16) -> i32;
        pub(super) fn ControlService(hService: usize, dwControl: u32, lpServiceStatus: *mut SERVICE_STATUS) -> i32;
        pub(super) fn StartServiceW(hService: usize, dwNumServiceArgs: u32, lpServiceArgVectors: *const *const u16) -> i32;
        pub(super) fn CloseServiceHandle(hSCObject: usize) -> i32;
    }
}

/// Прямая запись DWORD `"Start"` в реестр службы (запасной путь для защищённых per-user шаблонов и синхронизации `_LUID`-экземпляров).
#[cfg(target_os = "windows")]
fn write_start_dword_registry(name: &str, value: u32) -> bool {
    let path = win32::to_wide(&format!("SYSTEM\\CurrentControlSet\\Services\\{}", name));
    let val = win32::to_wide("Start");
    let mut hkey = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(win32::HKEY_LOCAL_MACHINE, path.as_ptr(), 0,
            win32::KEY_SET_VALUE | win32::KEY_WOW64_64KEY, &mut hkey)
    };
    if rc != 0 { return false; }
    let bytes = value.to_ne_bytes();
    let rc = unsafe {
        win32::RegSetValueExW(hkey, val.as_ptr(), 0, win32::REG_DWORD,
            bytes.as_ptr(), bytes.len() as u32)
    };
    unsafe { win32::RegCloseKey(hkey); }
    rc == 0
}

/// Применение типа запуска через SCM; `false` при ошибке открытия/конфигурации. Код ошибки фиксируется до закрытия дескриптора.
#[cfg(target_os = "windows")]
fn apply_start_type_via_scm(scm: usize, name: &str, mode: ServiceStartMode) -> bool {
    let name_w = win32::to_wide(name);
    let service = unsafe {
        win32::OpenServiceW(scm, name_w.as_ptr(),
            win32::SERVICE_CHANGE_CONFIG | win32::SERVICE_QUERY_STATUS)
    };
    if service == 0 { return false; }
    let ok = unsafe {
        win32::ChangeServiceConfigW(service, win32::SERVICE_NO_CHANGE, mode.to_dword(),
            win32::SERVICE_NO_CHANGE, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(),
            std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null())
    };
    unsafe { win32::CloseServiceHandle(service); }
    ok != 0
}

/// Остановка службы через `ControlService(SERVICE_CONTROL_STOP)`.
#[cfg(target_os = "windows")]
fn stop_service_via_scm(scm: usize, name: &str) {
    let name_w = win32::to_wide(name);
    let service = unsafe {
        win32::OpenServiceW(scm, name_w.as_ptr(), win32::SERVICE_STOP | win32::SERVICE_QUERY_STATUS)
    };
    if service == 0 { return; }
    let mut status = unsafe { std::mem::zeroed::<win32::SERVICE_STATUS>() };
    unsafe { win32::ControlService(service, win32::SERVICE_CONTROL_STOP, &mut status); }
    unsafe { win32::CloseServiceHandle(service); }
}

/// Запуск службы через `StartServiceW`.
#[cfg(target_os = "windows")]
fn start_service_via_scm(scm: usize, name: &str) -> bool {
    let name_w = win32::to_wide(name);
    let service = unsafe { win32::OpenServiceW(scm, name_w.as_ptr(), win32::SERVICE_START) };
    if service == 0 { return false; }
    let ok = unsafe { win32::StartServiceW(service, 0, std::ptr::null()) };
    unsafe { win32::CloseServiceHandle(service); }
    ok != 0
}

#[cfg(target_os = "windows")]
fn build_canonical_service_index(
    live: &std::collections::HashMap<String, (String, String, String)>,
) -> std::collections::HashMap<String, Vec<String>> {
    let mut index: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::with_capacity(live.len());
    for (exact, _, _) in live.values() {
        let canon_lc = canonical_service_name(exact).to_ascii_lowercase();
        index.entry(canon_lc).or_default().push(exact.clone());
    }
    index
}

/// Снимок состояния чёрного списка служб (быстрая пакетная выборка SCM: одна enumeration вместо сотен вызовов WMI).
#[cfg(target_os = "windows")]
pub fn snapshot_blacklist_services_native(
    blacklist: &[String], whitelist: &[String],
) -> Vec<ServiceSnapshotEntry> {
    let live = enumerate_live_services();
    let canon_index = build_canonical_service_index(&live);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<ServiceSnapshotEntry> = Vec::new();
    for s_name in blacklist {
        if !should_disable_service_in_gaming(s_name, blacklist, whitelist) { continue; }
        let canon_str = canonical_service_name(s_name).to_string();
        let canon_lc = canon_str.to_ascii_lowercase();
        let found = live.get(&s_name.to_ascii_lowercase()).or_else(|| {
            canon_index
                .get(&canon_lc)
                .and_then(|names| names.first())
                .and_then(|exact| live.get(&exact.to_ascii_lowercase()))
        });
        let Some((exact_name, status, display_name)) = found else { continue };
        if !seen.insert(canon_lc) { continue; }
        let mode = sanitize_snapshot_start_mode(&canon_str, &read_service_start_type(exact_name));
        out.push(ServiceSnapshotEntry {
            name: canon_str, display_name: display_name.clone(),
            original_startup_type: mode.as_str().to_string(), original_status: status.clone(),
        });
    }
    out
}

#[cfg(target_os = "windows")]
fn configure_service_with_live(
    scm: usize,
    live: &std::collections::HashMap<String, (String, String, String)>,
    canon_index: &std::collections::HashMap<String, Vec<String>>,
    service_name: &str,
    mode: ServiceStartMode,
    stop_now: bool,
    whitelist: &[String],
    is_restoring: bool,
) -> bool {
    if !is_safe_service_identifier(service_name) { return false; }
    if mode == Disabled && is_immutable_core_service(service_name) { return false; }
    if !is_restoring && (is_immutable_core_service(service_name)
        || whitelist.iter().any(|w| service_names_match(service_name, w))) {
        return false;
    }
    let canon_str = canonical_service_name(service_name);
    let canon_lc = canon_str.to_ascii_lowercase();
    let candidates = canon_index.get(&canon_lc).map(Vec::as_slice).unwrap_or(&[]);
    let targets = resolve_matching_service_names(service_name, candidates);
    if targets.is_empty() { return false; }

    let mut applied = false;
    let mut synced: HashSet<String> = HashSet::new();
    for target in &targets {
        if mode == Disabled && is_immutable_core_service(target) {
            continue;
        }
        if !is_restoring && (is_immutable_core_service(target)
            || whitelist.iter().any(|w| service_names_match(target, w))) {
            continue;
        }
        synced.insert(target.to_ascii_lowercase());
        if apply_start_type_via_scm(scm, target, mode)
            || write_start_dword_registry(target, mode.to_dword()) {
            applied = true;
        }
    }
    if applied {
        if synced.insert(canon_lc.clone()) {
            let _ = write_start_dword_registry(canon_str, mode.to_dword());
        }
        for exact in candidates {
            let key = exact.to_ascii_lowercase();
            if !synced.contains(&key)
                && !(mode == Disabled && is_immutable_core_service(exact))
            {
                let _ = write_start_dword_registry(exact, mode.to_dword());
            }
        }
    }
    if stop_now && applied {
        for exact in candidates {
            if let Some((_, status, _)) = live.get(&exact.to_ascii_lowercase()) {
                if status.eq_ignore_ascii_case("Running") {
                    stop_service_via_scm(scm, exact);
                }
            }
        }
    }
    applied
}

/// Безопасная установка состояния службы (зеркало `Set-ServiceStateSafe`, строки 169-274): SCM-конфигурация с прямым реестром как запасным путём, синхронизация шаблона и `_LUID`-экземпляров, опциональная остановка.
#[cfg(target_os = "windows")]
pub fn set_service_state_safe_native(
    service_name: &str, mode: ServiceStartMode, stop_now: bool,
    whitelist: &[String], is_restoring: bool,
) -> bool {
    if !is_safe_service_identifier(service_name) { return false; }
    let live = enumerate_live_services();
    let canon_index = build_canonical_service_index(&live);
    let scm = unsafe {
        win32::OpenSCManagerW(std::ptr::null(), std::ptr::null(), win32::SC_MANAGER_CONNECT)
    };
    if scm == 0 { return false; }
    let applied = configure_service_with_live(
        scm, &live, &canon_index, service_name, mode, stop_now, whitelist, is_restoring,
    );
    unsafe { win32::CloseServiceHandle(scm); }
    applied
}

/// Пакетное отключение служб игрового режима (один общий `SC_HANDLE` на весь пакет для максимальной скорости).
#[cfg(target_os = "windows")]
pub fn disable_gaming_services_batch_native(
    blacklist: &[String], whitelist: &[String],
) -> (usize, usize) {
    let live = enumerate_live_services();
    let canon_index = build_canonical_service_index(&live);
    let scm = unsafe {
        win32::OpenSCManagerW(std::ptr::null(), std::ptr::null(), win32::SC_MANAGER_CONNECT)
    };
    if scm == 0 { return (0, blacklist.len()); }
    let mut disabled = 0usize;
    let mut skipped = 0usize;
    for s_name in blacklist {
        if !should_disable_service_in_gaming(s_name, blacklist, whitelist) {
            skipped += 1;
            continue;
        }
        if configure_service_with_live(scm, &live, &canon_index, s_name, Disabled, true, whitelist, false) {
            disabled += 1;
        } else {
            skipped += 1;
        }
    }
    unsafe { win32::CloseServiceHandle(scm); }
    (disabled, skipped)
}

/// Восстановление служб из снимка (зеркало `StateEngine.ps1`, строки 1407-1444): применение сохранённого режима БЕЗ остановки работающих служб и перезапуск при необходимости.
#[cfg(target_os = "windows")]
pub fn restore_services_from_snapshot_native(
    entries: &[ServiceSnapshotEntry], whitelist: &[String],
) -> (usize, usize) {
    let live = enumerate_live_services();
    let canon_index = build_canonical_service_index(&live);
    let scm = unsafe {
        win32::OpenSCManagerW(std::ptr::null(), std::ptr::null(), win32::SC_MANAGER_CONNECT)
    };
    if scm == 0 { return (0, entries.len()); }
    let mut restored = 0usize;
    let mut failed = 0usize;
    for entry in entries {
        let mode = sanitize_snapshot_start_mode(&entry.name, &entry.original_startup_type);
        let canon_lc = canonical_service_name(&entry.name).to_ascii_lowercase();
        let candidates = canon_index.get(&canon_lc).map(Vec::as_slice).unwrap_or(&[]);
        let targets = resolve_matching_service_names(&entry.name, candidates);
        let config_ok = configure_service_with_live(
            scm, &live, &canon_index, &entry.name, mode, false, whitelist, true,
        );
        if config_ok && !targets.is_empty() {
            restored += 1;
            let should_start = entry.original_status.eq_ignore_ascii_case("Running")
                || (mode == Automatic && default_windows_service_mode(&entry.name).is_some());
            if should_start {
                for t in &targets {
                    let already_running = live
                        .get(&t.to_ascii_lowercase())
                        .map(|v| v.1.eq_ignore_ascii_case("Running"))
                        .unwrap_or(false);
                    if !already_running {
                        let _ = start_service_via_scm(scm, t);
                    }
                }
            }
        } else {
            failed += 1;
        }
    }
    unsafe { win32::CloseServiceHandle(scm); }
    (restored, failed)
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_blacklist_services_native(_blacklist: &[String], _whitelist: &[String]) -> Vec<ServiceSnapshotEntry> { Vec::new() }
#[cfg(not(target_os = "windows"))]
pub fn set_service_state_safe_native(_service_name: &str, _mode: ServiceStartMode, _stop_now: bool,
    _whitelist: &[String], _is_restoring: bool) -> bool { false }
#[cfg(not(target_os = "windows"))]
pub fn disable_gaming_services_batch_native(_blacklist: &[String], _whitelist: &[String]) -> (usize, usize) { (0, 0) }
#[cfg(not(target_os = "windows"))]
pub fn restore_services_from_snapshot_native(_entries: &[ServiceSnapshotEntry], _whitelist: &[String]) -> (usize, usize) { (0, 0) }

#[cfg(test)]
mod tests {
    use super::*;

    fn svc(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn test_safe_service_identifier_and_protection_guards() {
        assert!(!is_safe_service_identifier("../Evil"));
        assert!(!is_safe_service_identifier("Spooler;whoami"));
        assert!(!is_safe_service_identifier(""));
        assert!(!is_safe_service_identifier(".."));
        assert!(!is_safe_service_identifier("foo..bar"));
        assert!(is_safe_service_identifier("Spooler"));
        assert!(is_safe_service_identifier("WpnUserService_5e3a4"));
        assert!(is_safe_service_identifier("FontCache3.0.0.0"));
        assert!(is_immutable_core_service("RpcSs"));
        assert!(is_immutable_core_service("Audiosrv"));
        assert!(is_immutable_core_service("MMCSS"));
        let empty: Vec<String> = Vec::new();
        let bl = svc(&["Spooler", "zapret", "WinDivert"]);
        assert!(should_disable_service_in_gaming("Spooler", &bl, &empty));
        assert!(!should_disable_service_in_gaming("SysMain", &bl, &empty));
        // Критически важные службы всегда защищены белым списком.
        for protected in ["zapret", "WinDivert", "WinDivert14", "FACEIT"] {
            let wl = svc(&[protected]);
            assert!(!should_disable_service_in_gaming(protected, &wl, &wl));
        }
        // Per-user экземпляр защищён шаблоном из белого списка.
        let cbd = svc(&["cbdhsvc"]);
        assert!(!should_disable_service_in_gaming("cbdhsvc_4a1b2", &cbd, &cbd));
    }

    #[test]
    fn test_poisoned_snapshot_sanitization_and_json_compat() {
        let json = r#"[
            {"Name":"WSearch","DisplayName":"Windows Search","OriginalStartupType":"Auto","OriginalStatus":"Running"},
            {"Name":"Spooler","DisplayName":"Print Spooler","OriginalStartupType":"Disabled","OriginalStatus":"Stopped"},
            {"Name":"Audiosrv","DisplayName":"Windows Audio","OriginalStartupType":"Disabled","OriginalStatus":"Running"},
            {"Name":"DiagTrack","DisplayName":"Connected User Experiences and Telemetry","OriginalStartupType":"Disabled","OriginalStatus":"Stopped"}
        ]"#;
        let entries: Vec<ServiceSnapshotEntry> = serde_json::from_str(json).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].original_startup_type, "Auto");
        assert_eq!(ServiceStartMode::parse_start_mode("Auto"), Some(ServiceStartMode::Automatic));
        assert_eq!(sanitize_snapshot_start_mode("WSearch", "Auto"), ServiceStartMode::Automatic);
        assert_eq!(sanitize_snapshot_start_mode("Spooler", "Disabled"), ServiceStartMode::Automatic);
        assert_eq!(sanitize_snapshot_start_mode("Audiosrv", "Disabled"), ServiceStartMode::Automatic);
        assert_eq!(sanitize_snapshot_start_mode("DiagTrack", "Disabled"), ServiceStartMode::Disabled);
        // Round-trip JSON с точными полями PowerShell.
        let out = serde_json::to_string(&entries[0]).unwrap();
        assert!(out.contains("\"Name\":\"WSearch\""));
        assert!(out.contains("\"DisplayName\":\"Windows Search\""));
        assert!(out.contains("\"OriginalStartupType\":\"Auto\""));
        assert!(out.contains("\"OriginalStatus\":\"Running\""));
        assert_eq!(serde_json::from_str::<ServiceSnapshotEntry>(&out).unwrap(), entries[0]);
    }

    #[test]
    fn test_resolve_matching_service_names_luid_and_versioned() {
        let installed = svc(&["WpnUserService_5e3a4", "Spooler", "FontCache3.0.0.0"]);
        assert_eq!(resolve_matching_service_names("WpnUserService", &installed),
            svc(&["WpnUserService_5e3a4"]));
        assert_eq!(resolve_matching_service_names("WpnUserService", &svc(&["WpnUserService"])),
            svc(&["WpnUserService"]));
        assert_eq!(resolve_matching_service_names("FontCache3.0.0.0", &installed),
            svc(&["FontCache3.0.0.0"]));
        assert!(resolve_matching_service_names("../Evil", &installed).is_empty());
        assert!(resolve_matching_service_names("", &installed).is_empty());
    }

    #[test]
    fn test_immutable_core_service_restore_refuses_disabled() {
        for core in [
            "RpcSs", "BFE", "mpssvc", "Dhcp", "Dnscache", "EventLog", "Winmgmt", "Power", "MMCSS",
            "Audiosrv", "AudioEndpointBuilder",
        ] {
            assert_eq!(
                sanitize_snapshot_start_mode(core, "Disabled"),
                ServiceStartMode::Automatic,
                "{core} must not restore as Disabled"
            );
        }
        #[cfg(target_os = "windows")]
        {
            let mut live = std::collections::HashMap::new();
            live.insert(
                "rpcss".to_string(),
                ("RpcSs".to_string(), "Running".to_string(), "Remote Procedure Call".to_string()),
            );
            let canon_index = build_canonical_service_index(&live);
            assert!(!configure_service_with_live(
                0, &live, &canon_index, "RpcSs", ServiceStartMode::Disabled, false, &[], true
            ));
        }
    }
}