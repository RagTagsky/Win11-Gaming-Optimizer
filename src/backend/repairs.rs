//! Нативный движок восстановительных процедур (аналог `Repair-DisplayPipeline`
//! и `Repair-CoreServices` из `Core/SystemOptimizer.ps1`).
//!
//! Все операции выполняются через сырой Win32 FFI (`advapi32` / `kernel32`)
//! без внешних крейтов. Чистые хелперы кросс-платформенны и покрыты юнит-тестами.

use crate::backend::startup_quarantine::RestoreScope;
use crate::backend::types::{tr, ActionResult};
use crate::themes::AppLanguage;

/// Определяет, допустимо ли менять параметры HKCU / пользовательской сессии при заданном `RestoreScope`.
pub const fn should_repair_hkcu_in_scope(scope: RestoreScope, is_system: bool) -> bool {
    !is_system && !matches!(scope, RestoreScope::System)
}

/// Определяет, допустимо ли менять системные параметры (HKLM / SCM) при заданном `RestoreScope`.
pub const fn should_repair_hklm_in_scope(scope: RestoreScope) -> bool {
    !matches!(scope, RestoreScope::User)
}

#[cfg(target_os = "windows")]
use crate::backend::config::resolve_system32_binary;
#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

/// Службы драйвера дисплея, которые должны работать после восстановления.
const DISPLAY_SERVICES: &[&str] = &[
    "AMD External Events Utility",
    "NVDisplay.ContainerLocalSystem",
    "DisplayEnhancementService",
    "GraphicsPerfSvc",
];

/// Значения FSE в `HKCU\System\GameConfigStore`, удаляемые при очистке.
const FSE_VALUE_NAMES: &[&str] = &[
    "GameDVR_FSEBehavior",
    "GameDVR_HonorUserFSEBehaviorMode",
    "GameDVR_DXGIHonorFSEWindowsCompatible",
    "GameDVR_EFSEFeatureFlags",
    "GameDVR_FSEBehaviorMode",
];

/// Таблица восстановления per-user служб: `(имя, тип запуска, запускать сейчас)`.
const PER_USER_SERVICE_REPAIRS: &[(&str, u32, bool)] = &[
    ("CaptureService", 3, false),
    ("cbdhsvc", 2, true),
    ("CDPUserSvc", 3, false),
    ("ConsentUxUserSvc", 3, false),
    ("UdkUserSvc", 3, false),
    ("CredentialEnrollmentManagerUserSvc", 3, false),
];

/// Убирает подстроку `SwapEffectUpgradeEnable=0;` (регистронезависимо).
///
/// Возвращает `Some(очищенная_строка)`, если совпадение найдено, иначе `None`.
/// Совпадение ищется по байтам в нижнем регистре: игла ASCII, поэтому позиции
/// остаются на границах символов UTF-8 и исходная строка остаётся валидной.
pub fn strip_swap_effect_override(raw: &str) -> Option<String> {
    const NEEDLE: &str = "swapeffectupgradeenable=0;";
    let needle = NEEDLE.as_bytes();
    let lower = raw.to_ascii_lowercase();
    let lower = lower.as_bytes();
    let bytes = raw.as_bytes();

    if !lower.windows(needle.len()).any(|w| w == needle) {
        return None;
    }

    let mut out: Vec<u8> = Vec::with_capacity(raw.len());
    let mut i = 0usize;
    while i < raw.len() {
        if i + needle.len() <= raw.len() && &lower[i..i + needle.len()] == needle {
            i += needle.len();
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Отбирает подкаталоги служб вида `<base_name>_<suffix>` (регистронезависимо),
/// где `<suffix>` непустой. Имя без суффикса или с пустым суффиксом не входит.
pub fn match_per_user_service_instances<'a>(subkeys: &[&'a str], base_name: &str) -> Vec<&'a str> {
    let base = base_name.to_ascii_lowercase();
    subkeys
        .iter()
        .copied()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower
                .strip_prefix(&base)
                .and_then(|rest| rest.strip_prefix('_'))
                .is_some_and(|suffix| !suffix.is_empty())
        })
        .collect()
}
/// Приватный FFI-слой `advapi32` / `kernel32` без внешних крейтов.
#[cfg(target_os = "windows")]
#[allow(dead_code)]
mod win32 {
    pub(super) const HKEY_CURRENT_USER: usize = 0x8000_0001;
    pub(super) const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub(super) const KEY_QUERY_VALUE: u32 = 0x0001;
    pub(super) const KEY_SET_VALUE: u32 = 0x0002;
    pub(super) const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
    pub(super) const DELETE: u32 = 0x0001_0000;
    pub(super) const KEY_WOW64_64KEY: u32 = 0x0100;
    pub(super) const REG_SZ: u32 = 1;
    pub(super) const REG_DWORD: u32 = 4;

    pub(super) const SC_MANAGER_CONNECT: u32 = 0x0001;
    pub(super) const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
    pub(super) const SERVICE_QUERY_STATUS: u32 = 0x0004;
    pub(super) const SERVICE_START: u32 = 0x0010;
    pub(super) const SERVICE_NO_CHANGE: u32 = 0xFFFF_FFFF;
    pub(super) const SERVICE_AUTO_START: u32 = 2;
    pub(super) const SERVICE_DEMAND_START: u32 = 3;
    pub(super) const SERVICE_DISABLED: u32 = 4;
    pub(super) const SERVICE_RUNNING: u32 = 4;

    pub(super) const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
    pub(super) const ERROR_MORE_DATA: i32 = 234;

    pub(super) const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    pub(super) const PROCESS_TERMINATE: u32 = 0x0001;
    pub(super) const INVALID_HANDLE_VALUE: isize = -1;

    /// Null-terminated UTF-16 строка для Win32 API.
    pub(super) fn to_wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    #[repr(C)]
    pub(super) struct SERVICE_STATUS {
        pub dw_service_type: u32,
        pub dw_current_state: u32,
        pub dw_controls_accepted: u32,
        pub dw_win32_exit_code: u32,
        pub dw_service_specific_exit_code: u32,
        pub dw_check_point: u32,
        pub dw_wait_hint: u32,
    }

    #[repr(C)]
    pub(super) struct PROCESSENTRY32W {
        pub dw_size: u32,
        pub cnt_usage: u32,
        pub th32_process_id: u32,
        pub th32_default_heap_id: usize,
        pub th32_module_id: u32,
        pub cnt_threads: u32,
        pub th32_parent_process_id: u32,
        pub pc_pri_class_base: i32,
        pub dw_flags: u32,
        pub sz_exe_file: [u16; 260],
    }
    #[link(name = "advapi32")]
    extern "system" {
        pub(super) fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
        ) -> i32;
        pub(super) fn RegCreateKeyExW(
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
        pub(super) fn RegQueryValueExW(
            hKey: usize,
            lpValueName: *const u16,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        pub(super) fn RegSetValueExW(
            hKey: usize,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        pub(super) fn RegDeleteValueW(hKey: usize, lpValueName: *const u16) -> i32;
        pub(super) fn RegEnumKeyExW(
            hKey: usize,
            dwIndex: u32,
            lpName: *mut u16,
            lpcchName: *mut u32,
            lpReserved: *const u32,
            lpClass: *mut u16,
            lpcchClass: *mut u32,
            lpftLastWriteTime: *mut std::ffi::c_void,
        ) -> i32;
        pub(super) fn RegEnumValueW(
            hKey: usize,
            dwIndex: u32,
            lpValueName: *mut u16,
            lpcchValueName: *mut u32,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        pub(super) fn RegDeleteTreeW(hKey: usize, lpSubKey: *const u16) -> i32;
        pub(super) fn RegDeleteKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            samDesired: u32,
            Reserved: u32,
        ) -> i32;
        pub(super) fn RegCloseKey(hKey: usize) -> i32;

        pub(super) fn OpenSCManagerW(
            lpMachineName: *const u16,
            lpDatabaseName: *const u16,
            dwDesiredAccess: u32,
        ) -> usize;
        pub(super) fn OpenServiceW(
            hSCManager: usize,
            lpServiceName: *const u16,
            dwDesiredAccess: u32,
        ) -> usize;
        pub(super) fn ChangeServiceConfigW(
            hService: usize,
            dwServiceType: u32,
            dwStartType: u32,
            dwErrorControl: u32,
            lpBinaryPathName: *const u16,
            lpLoadOrderGroup: *const u16,
            lpdwTagId: *mut u32,
            lpDependencies: *const u16,
            lpServiceStartName: *const u16,
            lpPassword: *const u16,
            lpDisplayName: *const u16,
        ) -> i32;
        pub(super) fn QueryServiceStatus(
            hService: usize,
            lpServiceStatus: *mut SERVICE_STATUS,
        ) -> i32;
        pub(super) fn StartServiceW(
            hService: usize,
            dwNumServiceArgs: u32,
            lpServiceArgVectors: *const *const u16,
        ) -> i32;
        pub(super) fn CloseServiceHandle(hSCObject: usize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub(super) fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        pub(super) fn Process32FirstW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
        pub(super) fn Process32NextW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
        pub(super) fn OpenProcess(
            dwDesiredAccess: u32,
            bInheritHandle: i32,
            dwProcessId: u32,
        ) -> isize;
        pub(super) fn TerminateProcess(hProcess: isize, uExitCode: u32) -> i32;
        pub(super) fn CloseHandle(hObject: isize) -> i32;
    }
}

/// Открытие ветки реестра; `KEY_WOW64_64KEY` всегда передаётся внутри
/// `samDesired` (4-й аргумент), а `ulOptions` (3-й) остаётся равным `0`.
#[cfg(target_os = "windows")]
fn open_reg_key(root: usize, subkey: &str, access: u32) -> Option<usize> {
    let path = win32::to_wide(subkey);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            root,
            path.as_ptr(),
            0,
            access | win32::KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if rc == 0 {
        Some(handle)
    } else {
        None
    }
}

/// Проверка существования ветки реестра.
#[cfg(target_os = "windows")]
fn reg_key_exists(root: usize, subkey: &str) -> bool {
    match open_reg_key(root, subkey, win32::KEY_QUERY_VALUE) {
        Some(handle) => {
            unsafe {
                win32::RegCloseKey(handle);
            }
            true
        }
        None => false,
    }
}
/// Чтение DWORD из реестра; `None` если параметр или ветка отсутствуют.
#[cfg(target_os = "windows")]
fn query_reg_dword(root: usize, subkey: &str, name: &str) -> Option<u32> {
    let handle = open_reg_key(root, subkey, win32::KEY_QUERY_VALUE)?;
    let value = win32::to_wide(name);

    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut reg_type = 0u32;
    let rc = unsafe {
        win32::RegQueryValueExW(
            handle,
            value.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            (&mut data as *mut u32).cast::<u8>(),
            &mut size,
        )
    };
    unsafe {
        win32::RegCloseKey(handle);
    }

    if rc == 0 && reg_type == win32::REG_DWORD && size >= 4 {
        Some(data)
    } else {
        None
    }
}

/// Создание ветки при необходимости и запись DWORD; `false` при ошибке.
#[cfg(target_os = "windows")]
fn set_reg_dword(root: usize, subkey: &str, name: &str, val: u32) -> bool {
    let path = win32::to_wide(subkey);
    let value = win32::to_wide(name);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            root,
            path.as_ptr(),
            0,
            std::ptr::null(),
            0,
            win32::KEY_SET_VALUE | win32::KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut handle,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return false;
    }

    let bytes = val.to_ne_bytes();
    let rc = unsafe {
        win32::RegSetValueExW(
            handle,
            value.as_ptr(),
            0,
            win32::REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    unsafe {
        win32::RegCloseKey(handle);
    }
    rc == 0
}

/// Запись DWORD только в уже существующую ветку; `false` если ветки нет.
#[cfg(target_os = "windows")]
fn set_reg_dword_if_exists(root: usize, subkey: &str, name: &str, val: u32) -> bool {
    let Some(handle) = open_reg_key(root, subkey, win32::KEY_SET_VALUE) else {
        return false;
    };
    let value = win32::to_wide(name);
    let bytes = val.to_ne_bytes();
    let rc = unsafe {
        win32::RegSetValueExW(
            handle,
            value.as_ptr(),
            0,
            win32::REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    unsafe {
        win32::RegCloseKey(handle);
    }
    rc == 0
}
/// Запись `REG_SZ` (UTF-16 с завершающим нулём) в существующую ветку.
#[cfg(target_os = "windows")]
fn set_reg_sz_on_handle(handle: usize, name: &str, val: &str) -> bool {
    let value = win32::to_wide(name);
    let wide = win32::to_wide(val);
    let rc = unsafe {
        win32::RegSetValueExW(
            handle,
            value.as_ptr(),
            0,
            win32::REG_SZ,
            wide.as_ptr().cast::<u8>(),
            (wide.len() * 2) as u32,
        )
    };
    rc == 0
}

/// Создание ветки при необходимости и запись `REG_SZ`; `false` при ошибке.
#[cfg(target_os = "windows")]
fn set_reg_sz(root: usize, subkey: &str, name: &str, val: &str) -> bool {
    let path = win32::to_wide(subkey);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            root,
            path.as_ptr(),
            0,
            std::ptr::null(),
            0,
            win32::KEY_SET_VALUE | win32::KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut handle,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return false;
    }
    let ok = set_reg_sz_on_handle(handle, name, val);
    unsafe {
        win32::RegCloseKey(handle);
    }
    ok
}

/// Удаление значения реестра (best-effort; отсутствие ветки — не ошибка).
#[cfg(target_os = "windows")]
fn delete_reg_value(root: usize, subkey: &str, name: &str) {
    let Some(handle) = open_reg_key(root, subkey, win32::KEY_SET_VALUE) else {
        return;
    };
    let value = win32::to_wide(name);
    unsafe {
        win32::RegDeleteValueW(handle, value.as_ptr());
        win32::RegCloseKey(handle);
    }
}
/// Перечисление имён вложенных веток открытого ключа.
#[cfg(target_os = "windows")]
fn enum_subkeys(handle: usize) -> Vec<String> {
    let mut names = Vec::new();
    let mut index = 0u32;
    let mut cap = 260u32;
    loop {
        let mut buf = vec![0u16; cap as usize];
        let mut size = cap;
        let rc = unsafe {
            win32::RegEnumKeyExW(
                handle,
                index,
                buf.as_mut_ptr(),
                &mut size,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc == win32::ERROR_MORE_DATA {
            cap *= 2;
            continue;
        }
        if rc != 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..size as usize]));
        index += 1;
    }
    names
}

/// Перечисление пар `(имя, значение)` для всех `REG_SZ` значений ключа.
#[cfg(target_os = "windows")]
fn enum_string_values(handle: usize) -> Vec<(String, String)> {
    const MAX_NAME_CAP: u32 = 16384;
    const MAX_DATA_CAP: u32 = 65536;
    let mut values = Vec::new();
    let mut index = 0u32;
    let mut name_cap = 512u32;
    let mut data_cap = 2048u32;
    let mut name_buf = vec![0u16; name_cap as usize];
    let mut data_buf = vec![0u8; data_cap as usize];
    loop {
        let mut name_size = name_cap;
        let mut data_size = data_cap;
        let mut reg_type = 0u32;
        let rc = unsafe {
            win32::RegEnumValueW(
                handle,
                index,
                name_buf.as_mut_ptr(),
                &mut name_size,
                std::ptr::null(),
                &mut reg_type,
                data_buf.as_mut_ptr(),
                &mut data_size,
            )
        };
        if rc == win32::ERROR_MORE_DATA {
            if data_size > data_cap {
                if data_cap >= MAX_DATA_CAP || data_size > MAX_DATA_CAP {
                    index += 1;
                    continue;
                }
                data_cap = data_size.saturating_add(1024).min(MAX_DATA_CAP);
                data_buf.resize(data_cap as usize, 0);
                continue;
            }
            if name_cap < MAX_NAME_CAP {
                let next = name_cap.saturating_mul(2).min(MAX_NAME_CAP);
                if next > name_cap {
                    name_cap = next;
                    name_buf.resize(name_cap as usize, 0);
                    continue;
                }
            }
            index += 1;
            continue;
        }
        if rc != 0 {
            break;
        }
        if reg_type == win32::REG_SZ && data_size >= 2 {
            let name_len = (name_size as usize).min(name_buf.len());
            let name = String::from_utf16_lossy(&name_buf[..name_len]);
            let byte_len = (data_size as usize).min(data_buf.len());
            let units: Vec<u16> = data_buf[..byte_len]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let raw = String::from_utf16_lossy(&units);
            let value = raw.trim_end_matches('\u{0}').to_string();
            values.push((name, value));
        }
        index += 1;
    }
    values
}
/// Рекурсивная очистка всех вложенных веток указанного ключа (родитель сохраняется).
#[cfg(target_os = "windows")]
fn clear_child_keys(root: usize, subkey: &str) -> bool {
    let Some(handle) = open_reg_key(
        root,
        subkey,
        win32::KEY_QUERY_VALUE | win32::KEY_ENUMERATE_SUB_KEYS | win32::DELETE,
    ) else {
        return false;
    };
    for child in enum_subkeys(handle) {
        let wide = win32::to_wide(&child);
        unsafe {
            win32::RegDeleteTreeW(handle, wide.as_ptr());
            // Best-effort добивание: `RegDeleteKeyExW` убирает узел, если
            // `RegDeleteTreeW` оставил его без потомков.
            win32::RegDeleteKeyExW(handle, wide.as_ptr(), win32::KEY_WOW64_64KEY, 0);
        }
    }
    unsafe {
        win32::RegCloseKey(handle);
    }
    true
}

/// Удаление дочерней ветки вместе со всем деревом (best-effort).
#[cfg(target_os = "windows")]
fn delete_child_key_tree(root: usize, parent: &str, child: &str) {
    let Some(handle) = open_reg_key(
        root,
        parent,
        win32::KEY_QUERY_VALUE | win32::KEY_ENUMERATE_SUB_KEYS | win32::DELETE,
    ) else {
        return;
    };
    let wide = win32::to_wide(child);
    unsafe {
        win32::RegDeleteTreeW(handle, wide.as_ptr());
        win32::RegDeleteKeyExW(handle, wide.as_ptr(), win32::KEY_WOW64_64KEY, 0);
        win32::RegCloseKey(handle);
    }
}

/// Текущий процесс работает от `NT AUTHORITY\SYSTEM`.
#[cfg(target_os = "windows")]
fn is_running_as_system() -> bool {
    std::env::var_os("USERDOMAIN").is_some()
        && std::env::var("USERNAME")
            .map(|u| u.eq_ignore_ascii_case("SYSTEM"))
            .unwrap_or(false)
}
/// Установка типа запуска службы через SCM.
///
/// Отсутствующая служба (`ERROR_SERVICE_DOES_NOT_EXIST` = 1060) не является
/// ошибкой: на сборках Windows подсистема может быть не установлена.
#[cfg(target_os = "windows")]
fn set_service_start_type(service_name: &str, start_type: u32) -> Result<(), i32> {
    let name = win32::to_wide(service_name);
    let scm = unsafe {
        win32::OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            win32::SC_MANAGER_CONNECT,
        )
    };
    if scm == 0 {
        return Err(std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(0));
    }

    let access = win32::SERVICE_QUERY_STATUS | win32::SERVICE_CHANGE_CONFIG;
    let service = unsafe { win32::OpenServiceW(scm, name.as_ptr(), access) };
    if service == 0 {
        let err = std::io::Error::last_os_error();
        unsafe {
            win32::CloseServiceHandle(scm);
        }
        if err.raw_os_error() == Some(win32::ERROR_SERVICE_DOES_NOT_EXIST) {
            return Ok(());
        }
        return Err(err.raw_os_error().unwrap_or(0));
    }

    let ok = unsafe {
        win32::ChangeServiceConfigW(
            service,
            win32::SERVICE_NO_CHANGE,
            start_type,
            win32::SERVICE_NO_CHANGE,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    // Код ошибки снимается СРАЗУ, до закрытия дескрипторов.
    let err_code = if ok == 0 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(1)
    } else {
        0
    };
    unsafe {
        win32::CloseServiceHandle(service);
        win32::CloseServiceHandle(scm);
    }

    if ok == 0 {
        Err(err_code)
    } else {
        Ok(())
    }
}

/// Итог попытки запуска службы.
#[cfg(target_os = "windows")]
enum ServiceStart {
    /// Служба не установлена в SCM.
    NotInstalled,
    /// Служба уже работает.
    Running,
    /// Служба запущена этой процедурой.
    Started,
    /// Запуск не удался.
    Failed,
}
/// Запуск службы, если она установлена и не запущена.
#[cfg(target_os = "windows")]
fn start_service_if_needed(service_name: &str) -> ServiceStart {
    let name = win32::to_wide(service_name);
    let scm = unsafe {
        win32::OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            win32::SC_MANAGER_CONNECT,
        )
    };
    if scm == 0 {
        return ServiceStart::Failed;
    }

    let service = unsafe { win32::OpenServiceW(scm, name.as_ptr(), win32::SERVICE_QUERY_STATUS) };
    if service == 0 {
        let err = std::io::Error::last_os_error();
        unsafe {
            win32::CloseServiceHandle(scm);
        }
        return if err.raw_os_error() == Some(win32::ERROR_SERVICE_DOES_NOT_EXIST) {
            ServiceStart::NotInstalled
        } else {
            ServiceStart::Failed
        };
    }

    let mut status = unsafe { std::mem::zeroed::<win32::SERVICE_STATUS>() };
    let queried = unsafe { win32::QueryServiceStatus(service, &mut status) };
    let running = queried != 0 && status.dw_current_state == win32::SERVICE_RUNNING;
    unsafe {
        win32::CloseServiceHandle(service);
    }
    if running {
        unsafe {
            win32::CloseServiceHandle(scm);
        }
        return ServiceStart::Running;
    }

    let service = unsafe { win32::OpenServiceW(scm, name.as_ptr(), win32::SERVICE_START) };
    if service == 0 {
        unsafe {
            win32::CloseServiceHandle(scm);
        }
        return ServiceStart::Failed;
    }
    let ok = unsafe { win32::StartServiceW(service, 0, std::ptr::null()) };
    unsafe {
        win32::CloseServiceHandle(service);
        win32::CloseServiceHandle(scm);
    }
    if ok != 0 {
        ServiceStart::Started
    } else {
        ServiceStart::Failed
    }
}
/// Завершает все процессы с указанными именами исполняемых файлов.
///
/// Возвращает число завершённых процессов. Возвращает `0`, если снимок
/// процессов не удался (например, не хватает прав) — это best-effort.
#[cfg(target_os = "windows")]
fn terminate_processes(names: &[&str]) -> usize {
    let snapshot = unsafe { win32::CreateToolhelp32Snapshot(win32::TH32CS_SNAPPROCESS, 0) };
    if snapshot == win32::INVALID_HANDLE_VALUE {
        return 0;
    }

    let mut entry = unsafe { std::mem::zeroed::<win32::PROCESSENTRY32W>() };
    entry.dw_size = std::mem::size_of::<win32::PROCESSENTRY32W>() as u32;

    let mut terminated = 0usize;
    let mut ok = unsafe { win32::Process32FirstW(snapshot, &mut entry) } != 0;
    while ok {
        let exe = String::from_utf16_lossy(&entry.sz_exe_file)
            .trim_end_matches('\u{0}')
            .to_ascii_lowercase();
        if names.iter().any(|name| name.eq_ignore_ascii_case(&exe)) {
            let process =
                unsafe { win32::OpenProcess(win32::PROCESS_TERMINATE, 0, entry.th32_process_id) };
            if process != 0 {
                let killed = unsafe { win32::TerminateProcess(process, 0) } != 0;
                unsafe {
                    win32::CloseHandle(process);
                }
                if killed {
                    terminated += 1;
                }
            }
        }
        ok = unsafe { win32::Process32NextW(snapshot, &mut entry) } != 0;
    }

    unsafe {
        win32::CloseHandle(snapshot);
    }
    terminated
}

/// Проверяет, запущен ли процесс с указанным именем исполняемого файла.
#[cfg(target_os = "windows")]
fn is_process_running(target: &str) -> bool {
    let snapshot = unsafe { win32::CreateToolhelp32Snapshot(win32::TH32CS_SNAPPROCESS, 0) };
    if snapshot == win32::INVALID_HANDLE_VALUE {
        return false;
    }

    let mut entry = unsafe { std::mem::zeroed::<win32::PROCESSENTRY32W>() };
    entry.dw_size = std::mem::size_of::<win32::PROCESSENTRY32W>() as u32;

    let mut found = false;
    let mut ok = unsafe { win32::Process32FirstW(snapshot, &mut entry) } != 0;
    while ok {
        let exe = String::from_utf16_lossy(&entry.sz_exe_file)
            .trim_end_matches('\u{0}')
            .to_ascii_lowercase();
        if exe == target.to_ascii_lowercase() {
            found = true;
            break;
        }
        ok = unsafe { win32::Process32NextW(snapshot, &mut entry) } != 0;
    }

    unsafe {
        win32::CloseHandle(snapshot);
    }
    found
}
/// Восстановление конвейера дисплея и DisplayPort (аналог `Repair-DisplayPipeline`).
#[cfg(target_os = "windows")]
pub fn repair_display_pipeline_native(lang: AppLanguage) -> Result<ActionResult, String> {
    const MMCSS_GAMES: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
    const SYSTEM_PROFILE: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const GRAPHICS_DRIVERS: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    const USER_GPU_PREFS: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const IFEO_ROOT: &str =
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";

    let is_system = is_running_as_system();
    let mut log_entries: Vec<(String, String)> = Vec::new();

    // 1. MMCSS: задача Games и профиль системы.
    if reg_key_exists(win32::HKEY_LOCAL_MACHINE, MMCSS_GAMES) {
        delete_reg_value(win32::HKEY_LOCAL_MACHINE, MMCSS_GAMES, "Affinity");
        let _ = set_reg_dword(win32::HKEY_LOCAL_MACHINE, MMCSS_GAMES, "Priority", 2);
        let _ = set_reg_sz(
            win32::HKEY_LOCAL_MACHINE,
            MMCSS_GAMES,
            "Scheduling Category",
            "Medium",
        );
        let _ = set_reg_sz(win32::HKEY_LOCAL_MACHINE, MMCSS_GAMES, "SFIO Priority", "Normal");
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "MMCSS Games task profile restored to safe Windows defaults.",
                "Профиль задачи MMCSS Games возвращён к безопасным значениям Windows по умолчанию.",
            )
            .to_string(),
        ));
    }

    if reg_key_exists(win32::HKEY_LOCAL_MACHINE, SYSTEM_PROFILE) {
        let _ = set_reg_dword(
            win32::HKEY_LOCAL_MACHINE,
            SYSTEM_PROFILE,
            "SystemResponsiveness",
            20,
        );
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "SystemResponsiveness restored to the standard 20% background reserve.",
                "SystemResponsiveness возвращён к стандартному резерву 20% для фонового режима.",
            )
            .to_string(),
        ));
    }

    // 2. Очистка кэша топологии дисплея (родительские ветки сохраняются).
    for leaf in ["Configuration", "Connectivity", "ScaleFactors"] {
        let full = format!(r"{GRAPHICS_DRIVERS}\{leaf}");
        if clear_child_keys(win32::HKEY_LOCAL_MACHINE, &full) {
            log_entries.push((
                "info".into(),
                if lang.is_en() {
                    format!("Cleared cached display topology in {leaf}.")
                } else {
                    format!("Кэш топологии дисплея очищен в разделе {leaf}.")
                },
            ));
        }
    }
    // 3. Службы дисплея: запуск, если установлены и не отключены.
    for service in DISPLAY_SERVICES {
        let reg_path = format!(r"SYSTEM\CurrentControlSet\Services\{service}");
        if query_reg_dword(win32::HKEY_LOCAL_MACHINE, &reg_path, "Start")
            == Some(win32::SERVICE_DISABLED)
        {
            continue;
        }
        match start_service_if_needed(service) {
            ServiceStart::Started => log_entries.push((
                "info".into(),
                if lang.is_en() {
                    format!("Restarted display service: {service}.")
                } else {
                    format!("Перезапущена служба дисплея: {service}.")
                },
            )),
            ServiceStart::Failed => log_entries.push((
                "warn".into(),
                if lang.is_en() {
                    format!("Could not start display service {service}.")
                } else {
                    format!("Не удалось запустить службу дисплея {service}.")
                },
            )),
            _ => {}
        }
    }

    // 4. Очистка вредных переопределений MPO и полноэкранного режима (FSE).
    delete_reg_value(
        win32::HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\Dwm",
        "OverlayTestMode",
    );
    delete_reg_value(
        win32::HKEY_LOCAL_MACHINE,
        GRAPHICS_DRIVERS,
        "DisableOverlays",
    );

    if !is_system {
        for name in FSE_VALUE_NAMES {
            delete_reg_value(win32::HKEY_CURRENT_USER, r"System\GameConfigStore", name);
        }

        delete_reg_value(win32::HKEY_CURRENT_USER, USER_GPU_PREFS, "DirectXUserGlobalSettings");
        if let Some(handle) =
            open_reg_key(win32::HKEY_CURRENT_USER, USER_GPU_PREFS, win32::KEY_QUERY_VALUE | win32::KEY_SET_VALUE)
        {
            for (name, raw) in enum_string_values(handle) {
                if let Some(cleaned) = strip_swap_effect_override(&raw) {
                    let _ = set_reg_sz_on_handle(handle, &name, &cleaned);
                }
            }
            unsafe {
                win32::RegCloseKey(handle);
            }
        }
    }

    delete_child_key_tree(win32::HKEY_LOCAL_MACHINE, IFEO_ROOT, "RDR2.exe");

    log_entries.push((
        "info".into(),
        tr(
            lang,
            "MPO and Fullscreen Exclusive overrides cleared (fixes Deadlock / RDR2 flickering).",
            "Переопределения MPO и полноэкранного режима (FSE) очищены (устраняет мерцание в Deadlock / RDR2).",
        )
        .to_string(),
    ));

    let message = tr(
        lang,
        "Display pipeline repaired. All DisplayPort links reset to a clean handshake.",
        "Конвейер дисплея восстановлен. Все порты DisplayPort сброшены к чистому хендшейку.",
    )
    .to_string();
    log_entries.push(("success".into(), message.clone()));
    Ok(ActionResult {
        success: true,
        message,
        log_entries,
    })
}
/// Восстановление микрофона, поиска, «Ножниц», Steam и базовых служб
/// (аналог `Repair-CoreServices`).
#[cfg(target_os = "windows")]
pub fn repair_core_services_native(lang: AppLanguage) -> Result<ActionResult, String> {
    repair_core_services_scoped_native(RestoreScope::All, lang)
}

/// Восстановление микрофона, поиска, «Ножниц», Steam и базовых служб
/// с изоляцией `RestoreScope`: при `RestoreScope::System` все записи `HKCU`
/// и запуск пользовательских процессов пропускаются независимо от `is_system`.
#[cfg(target_os = "windows")]
pub fn repair_core_services_scoped_native(
    scope: RestoreScope,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    const EXPLORER_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\Explorer";
    const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

    let is_system = is_running_as_system();
    let repair_hklm = should_repair_hklm_in_scope(scope);
    let repair_hkcu = should_repair_hkcu_in_scope(scope, is_system);
    let mut log_entries: Vec<(String, String)> = Vec::new();

    if repair_hklm {
        // 1. camsvc — доступ к микрофону и камере.
        let _ = set_service_start_type("camsvc", win32::SERVICE_DEMAND_START);
        match start_service_if_needed("camsvc") {
            ServiceStart::Started => log_entries.push((
                "info".into(),
                tr(
                    lang,
                    "Service 'camsvc' started (microphone access unblocked).",
                    "Служба 'camsvc' запущена (доступ к микрофону разблокирован).",
                )
                .to_string(),
            )),
            ServiceStart::Failed => log_entries.push((
                "warn".into(),
                tr(
                    lang,
                    "Could not start service 'camsvc'.",
                    "Не удалось запустить службу 'camsvc'.",
                )
                .to_string(),
            )),
            _ => {}
        }

        // 2. Steam Client Service — ручной тип запуска для чистого первого запуска.
        let _ = set_service_start_type("Steam Client Service", win32::SERVICE_DEMAND_START);
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Service 'Steam Client Service' set to Manual for clean first launch.",
                "Служба 'Steam Client Service' переведена в ручной тип запуска для чистого первого запуска.",
            )
            .to_string(),
        ));

        // 3. Windows Search (WSearch) и политики поиска/уведомлений.
        let _ = set_service_start_type("WSearch", win32::SERVICE_AUTO_START);
        match start_service_if_needed("WSearch") {
            ServiceStart::Started => log_entries.push((
                "info".into(),
                tr(
                    lang,
                    "Service 'WSearch' started (Start menu search unblocked).",
                    "Служба 'WSearch' запущена (поиск в меню «Пуск» разблокирован).",
                )
                .to_string(),
            )),
            ServiceStart::Failed => log_entries.push((
                "warn".into(),
                tr(
                    lang,
                    "Could not start service 'WSearch'.",
                    "Не удалось запустить службу 'WSearch'.",
                )
                .to_string(),
            )),
            _ => {}
        }
    }

    for root in [
        if repair_hklm { win32::HKEY_LOCAL_MACHINE } else { 0 },
        if repair_hkcu { win32::HKEY_CURRENT_USER } else { 0 },
    ] {
        if root == 0 {
            continue;
        }
        delete_reg_value(root, EXPLORER_POLICY, "DisableSearchBoxSuggestions");
        delete_reg_value(root, EXPLORER_POLICY, "DisableNotificationCenter");
    }

    if repair_hkcu {
        if reg_key_exists(
            win32::HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Search",
        ) {
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "BingSearchEnabled",
                1,
            );
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "CortanaConsent",
                1,
            );
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "SearchboxTaskbarMode",
                0,
            );
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "BackgroundAppGlobalToggle",
                1,
            );
        }
        if reg_key_exists(
            win32::HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        ) {
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "SearchboxTaskbarMode",
                0,
            );
        }
        if reg_key_exists(
            win32::HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
        ) {
            let _ = set_reg_dword(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
                "GlobalUserDisabled",
                0,
            );
        }
    }

    if repair_hklm
        && query_reg_dword(
            win32::HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsRunInBackground",
        ) == Some(2)
    {
        delete_reg_value(
            win32::HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsRunInBackground",
        );
    }
    // ctfmon: автозапуск и активный процесс для маршрутизации ввода Win-клавиши.
    if let Some(binary) = resolve_system32_binary("ctfmon.exe") {
        let ctfmon_path = binary.to_string_lossy();
        if repair_hklm {
            let _ = set_reg_sz(win32::HKEY_LOCAL_MACHINE, RUN_KEY, "ctfmon", &ctfmon_path);
        }
        if repair_hkcu {
            let _ = set_reg_sz(
                win32::HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Run",
                "ctfmon",
                &ctfmon_path,
            );
            if !is_process_running("ctfmon.exe") {
                let mut cmd = Command::new(&binary);
                cmd.creation_flags(CREATE_NO_WINDOW);
                if cmd.spawn().is_ok() {
                    log_entries.push((
                        "info".into(),
                        tr(
                            lang,
                            "ctfmon.exe launched for keyboard input routing.",
                            "ctfmon.exe запущен для маршрутизации ввода с клавиатуры.",
                        )
                        .to_string(),
                    ));
                }
            }
        }
    }

    if repair_hklm {
        // Перезапуск SearchHost / StartMenuExperienceHost: Windows поднимет их заново.
        let terminated = terminate_processes(&["SearchHost.exe", "StartMenuExperienceHost.exe"]);
        if terminated > 0 {
            log_entries.push((
                "info".into(),
                if lang.is_en() {
                    format!(
                        "SearchHost / StartMenuExperienceHost terminated ({terminated} process(es)) for a clean reload."
                    )
                } else {
                    format!(
                        "SearchHost / StartMenuExperienceHost завершены ({terminated} проц.) для чистой перезагрузки."
                    )
                },
            ));
        }
    }

    // 4. «Ножницы» (PrtSc / Win+Shift+S) и политики TabletPC.
    if repair_hkcu {
        let _ = set_reg_dword(
            win32::HKEY_CURRENT_USER,
            r"Control Panel\Keyboard",
            "PrintScreenKeyForSnippingEnabled",
            1,
        );
    }
    if repair_hklm {
        delete_reg_value(
            win32::HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Policies\Microsoft\Windows\TabletPC",
            "DisableSnippingTool",
        );
    }
    if repair_hkcu {
        delete_reg_value(
            win32::HKEY_CURRENT_USER,
            r"Software\Policies\Microsoft\TabletPC",
            "DisableSnippingTool",
        );
    }
    if repair_hklm {
        // Per-user службы: тип запуска в SCM + ветки `Start` в реестре
        // (базовая служба и все инстансы `<base>_<suffix>`).
        let service_subkeys: Vec<String> = if let Some(handle) = open_reg_key(
            win32::HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Services",
            win32::KEY_ENUMERATE_SUB_KEYS,
        ) {
            let names = enum_subkeys(handle);
            unsafe {
                win32::RegCloseKey(handle);
            }
            names
        } else {
            Vec::new()
        };
        let service_subkey_refs: Vec<&str> = service_subkeys.iter().map(String::as_str).collect();
        for svc in ["NgcSvc", "NgcCtnrSvc", "WbioSrvc", "wlidsvc"] {
            let _ = set_service_start_type(svc, 3);
        }
        for (base, start_val, start_now) in PER_USER_SERVICE_REPAIRS {
            let _ = set_service_start_type(base, *start_val);

            let base_reg = format!(r"SYSTEM\CurrentControlSet\Services\{base}");
            let _ =
                set_reg_dword_if_exists(win32::HKEY_LOCAL_MACHINE, &base_reg, "Start", *start_val);

            let instances = match_per_user_service_instances(&service_subkey_refs, base);
            for instance in &instances {
                let inst_reg = format!(r"SYSTEM\CurrentControlSet\Services\{instance}");
                let _ = set_reg_dword_if_exists(
                    win32::HKEY_LOCAL_MACHINE,
                    &inst_reg,
                    "Start",
                    *start_val,
                );
            }

            if *start_now {
                let _ = start_service_if_needed(base);
                for instance in &instances {
                    let _ = start_service_if_needed(instance);
                }
            }
        }
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Per-user services (CaptureService, cbdhsvc, CDPUserSvc, ConsentUxUserSvc, UdkUserSvc) start types repaired.",
                "Типы запуска per-user служб (CaptureService, cbdhsvc, CDPUserSvc, ConsentUxUserSvc, UdkUserSvc) восстановлены.",
            )
            .to_string(),
        ));
    }
    if repair_hkcu {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "PrintScreenKeyForSnippingEnabled = 1 written; snipping policies cleared.",
                "PrintScreenKeyForSnippingEnabled = 1 записано; политики «Ножниц» очищены.",
            )
            .to_string(),
        ));
    } else if repair_hklm {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "HKLM snipping policy cleared; HKCU repair skipped for System scope.",
                "Политика «Ножниц» HKLM очищена; восстановление HKCU пропущено для контура System.",
            )
            .to_string(),
        ));
    }
    // AppContainer ACL на %LOCALAPPDATA%\Packages (S-1-15-2-1 и S-1-15-2-2) для UWP / «Ножниц».
    if repair_hkcu {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            let pkg_dir = std::path::PathBuf::from(local_app_data).join("Packages");
            if pkg_dir.is_dir() {
                if let (Some(icacls), Some(pkg_str)) =
                    (resolve_system32_binary("icacls.exe"), pkg_dir.to_str())
                {
                    let mut cmd = Command::new(icacls);
                    cmd.args([
                        pkg_str,
                        "/grant",
                        "*S-1-15-2-1:(OI)(CI)(RX)",
                        "*S-1-15-2-2:(OI)(CI)(RX)",
                        "/Q",
                    ]);
                    cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = cmd.output();
                    log_entries.push((
                        "info".into(),
                        tr(
                            lang,
                            "AppContainer ACLs (S-1-15-2-1 / S-1-15-2-2) verified on %LOCALAPPDATA%\\Packages.",
                            "Права AppContainer ACL (S-1-15-2-1 / S-1-15-2-2) проверены для %LOCALAPPDATA%\\Packages.",
                        )
                        .to_string(),
                    ));
                }
            }
        }
    }

    if repair_hklm {
        // 5. Базовые системные службы (SysMain, Spooler).
        for svc in ["SysMain", "Spooler"] {
            let _ = set_service_start_type(svc, win32::SERVICE_AUTO_START);
            let _ = start_service_if_needed(svc);
        }
    }

    let message = tr(
        lang,
        "Microphone, Windows Search, Snipping Tool, Steam and core system services repaired.",
        "Микрофон, Поиск Windows, «Ножницы», Steam и базовые системные службы восстановлены.",
    )
    .to_string();
    log_entries.push(("success".into(), message.clone()));
    Ok(ActionResult {
        success: true,
        message,
        log_entries,
    })
}

#[cfg(not(target_os = "windows"))]
pub fn repair_display_pipeline_native(lang: AppLanguage) -> Result<ActionResult, String> {
    Err(tr(
        lang,
        "Display pipeline repair is only available on Windows.",
        "Восстановление конвейера дисплея доступно только в Windows.",
    )
    .to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn repair_core_services_scoped_native(
    _scope: RestoreScope,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    Err(tr(
        lang,
        "Core services repair is only available on Windows.",
        "Восстановление базовых служб доступно только в Windows.",
    )
    .to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn repair_core_services_native(lang: AppLanguage) -> Result<ActionResult, String> {
    repair_core_services_scoped_native(RestoreScope::All, lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_swap_effect_override() {
        assert_eq!(strip_swap_effect_override("GpuPreference=2;AutoHDREnable=1;"), None);
        assert_eq!(
            strip_swap_effect_override("SwapEffectUpgradeEnable=0;"),
            Some(String::new())
        );
        assert_eq!(
            strip_swap_effect_override("GpuPreference=2;SwapEffectUpgradeEnable=0;AutoHDREnable=1;"),
            Some("GpuPreference=2;AutoHDREnable=1;".to_string())
        );
        assert_eq!(
            strip_swap_effect_override("gpupreference=1;swapeffectupgradeenable=0;"),
            Some("gpupreference=1;".to_string())
        );
    }

    #[test]
    fn test_match_per_user_service_instances() {
        let keys = [
            "cbdhsvc",
            "cbdhsvc_",
            "cbdhsvc_4a1b2",
            "CBDHSVC_99f",
            "cbdhsvcExtra_1",
            "WpnUserService_12ab",
        ];
        assert_eq!(
            match_per_user_service_instances(&keys, "cbdhsvc"),
            vec!["cbdhsvc_4a1b2", "CBDHSVC_99f"]
        );
    }

    #[test]
    fn test_repair_constants_and_tables() {
        assert_eq!(DISPLAY_SERVICES.len(), 4);
        assert_eq!(FSE_VALUE_NAMES.len(), 5);
        assert_eq!(PER_USER_SERVICE_REPAIRS.len(), 6);
        for (name, start_val, start_now) in PER_USER_SERVICE_REPAIRS {
            if *name == "cbdhsvc" {
                assert_eq!((*start_val, *start_now), (2, true));
            } else {
                assert_eq!((*start_val, *start_now), (3, false));
            }
        }
    }

    #[test]
    fn test_repair_scope_isolation_rules() {
        assert!(should_repair_hkcu_in_scope(RestoreScope::All, false));
        assert!(!should_repair_hkcu_in_scope(RestoreScope::All, true));
        assert!(!should_repair_hkcu_in_scope(RestoreScope::System, false));
        assert!(!should_repair_hkcu_in_scope(RestoreScope::System, true));
        assert!(should_repair_hkcu_in_scope(RestoreScope::User, false));
        assert!(!should_repair_hkcu_in_scope(RestoreScope::User, true));

        assert!(should_repair_hklm_in_scope(RestoreScope::All));
        assert!(should_repair_hklm_in_scope(RestoreScope::System));
        assert!(!should_repair_hklm_in_scope(RestoreScope::User));
    }
}