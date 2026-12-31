//! Нативный движок глубокого деблоата Windows 11.
//!
//! Портирование декларативной таблицы `Get-Windows11DebloatRegistryTargets`
//! из `Core/SystemOptimizer.ps1`: запись политик через сырой `advapi32` FFI,
//! снимок исходных DWORD в `Backups\debloat_snapshot.json` и точный откат.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::backend::config::resolve_system32_binary;
use crate::backend::types::{
    is_immutable_core_service, service_names_match, tr, write_json_no_bom, ActionResult,
};
use crate::themes::AppLanguage;

#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

/// Область реестра (корневой ключ) для цели деблоата.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegScope {
    Hkcu,
    Hklm,
}

/// Логическая категория твиков (совпадает со `Category` в PowerShell).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DebloatCategory {
    GameBar,
    EdgeBoost,
    Ai,
    Widgets,
    BingSearch,
    OemBloat,
    DeliveryOpt,
    TelemetryAds,
    ShellQoL,
}

/// Одна декларативная цель глубокого деблоата.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebloatTarget {
    pub id: &'static str,
    pub scope: RegScope,
    /// Ветка реестра уже без префикса `HKCU:\` / `HKLM:\`.
    pub subkey: &'static str,
    pub value_name: &'static str,
    pub apply_dword: u32,
    pub default_restore: Option<u32>,
    pub category: DebloatCategory,
}

/// Таблица целей деблоата, 1-в-1 по `Get-Windows11DebloatRegistryTargets`.
pub const DEBLOAT_TARGETS: &[DebloatTarget] = &[
    // 1. GameDVR & background recording.
    DebloatTarget {
        id: "GameDVR_Enabled",
        scope: RegScope::Hkcu,
        subkey: r"System\GameConfigStore",
        value_name: "GameDVR_Enabled",
        apply_dword: 0,
        default_restore: Some(1),
        category: DebloatCategory::GameBar,
    },
    DebloatTarget {
        id: "AppCaptureEnabled",
        scope: RegScope::Hkcu,
        subkey: r"SOFTWARE\Microsoft\Windows\CurrentVersion\GameDVR",
        value_name: "AppCaptureEnabled",
        apply_dword: 0,
        default_restore: Some(1),
        category: DebloatCategory::GameBar,
    },
    DebloatTarget {
        id: "AllowGameDVR",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
        value_name: "AllowGameDVR",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::GameBar,
    },
    DebloatTarget {
        id: "PresenceWriterActivation",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId\Windows.Gaming.GameBar.PresenceServer.Internal.PresenceWriter",
        value_name: "ActivationType",
        apply_dword: 0,
        default_restore: Some(1),
        category: DebloatCategory::GameBar,
    },
    // 2. Microsoft Edge startup boost & background mode.
    DebloatTarget {
        id: "EdgeStartupBoost",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Edge",
        value_name: "StartupBoostEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::EdgeBoost,
    },
    DebloatTarget {
        id: "EdgeBackgroundMode",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Edge",
        value_name: "BackgroundModeEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::EdgeBoost,
    },
    // 3. Windows Copilot, Recall & 24H2 content generation policies.
    DebloatTarget {
        id: "TurnOffWindowsCopilot",
        scope: RegScope::Hkcu,
        subkey: r"Software\Policies\Microsoft\Windows\WindowsCopilot",
        value_name: "TurnOffWindowsCopilot",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "TurnOffWindowsCopilotMachine",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot",
        value_name: "TurnOffWindowsCopilot",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "DisableAIDataAnalysis",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
        value_name: "DisableAIDataAnalysis",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "ClickToDoEnabled",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        value_name: "ClickToDoEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "DisableNotepadAI",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\WindowsNotepad",
        value_name: "DisableAIFeatures",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "DisablePaintCocreator",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\Paint",
        value_name: "DisableCocreator",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    DebloatTarget {
        id: "DisablePaintImageCreator",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\Paint",
        value_name: "DisableImageCreator",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::Ai,
    },
    // 4. Widgets & news feeds.
    DebloatTarget {
        id: "TaskbarDa",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        value_name: "TaskbarDa",
        apply_dword: 0,
        default_restore: Some(1),
        category: DebloatCategory::Widgets,
    },
    DebloatTarget {
        id: "AllowNewsAndInterests",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Dsh",
        value_name: "AllowNewsAndInterests",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::Widgets,
    },
    // 5. Start Menu web search & suggestions.
    DebloatTarget {
        id: "BingSearchEnabled",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\Search",
        value_name: "BingSearchEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::BingSearch,
    },
    DebloatTarget {
        id: "DisableSearchBoxSuggestions",
        scope: RegScope::Hkcu,
        subkey: r"Software\Policies\Microsoft\Windows\Explorer",
        value_name: "DisableSearchBoxSuggestions",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::BingSearch,
    },
    // 6. OEM / peripheral auto-install bloat block.
    DebloatTarget {
        id: "DisableWPBTExecution",
        scope: RegScope::Hklm,
        subkey: r"SYSTEM\CurrentControlSet\Control\Session Manager",
        value_name: "DisableWPBTExecution",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::OemBloat,
    },
    DebloatTarget {
        id: "PreventDeviceMetadataFromNetwork",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata",
        value_name: "PreventDeviceMetadataFromNetwork",
        apply_dword: 1,
        default_restore: Some(0),
        category: DebloatCategory::OemBloat,
    },
    DebloatTarget {
        id: "DisableWindowsConsumerFeatures",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
        value_name: "DisableWindowsConsumerFeatures",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::OemBloat,
    },
    // 7. Windows Update P2P delivery optimization suppression.
    DebloatTarget {
        id: "DODownloadMode",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
        value_name: "DODownloadMode",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::DeliveryOpt,
    },
    // 8. Activity history & ContentDeliveryManager ads/tips.
    DebloatTarget {
        id: "PublishUserActivities",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\System",
        value_name: "PublishUserActivities",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "UploadUserActivities",
        scope: RegScope::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\System",
        value_name: "UploadUserActivities",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SilentInstalledAppsEnabled",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SilentInstalledAppsEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SystemPaneSuggestionsEnabled",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SystemPaneSuggestionsEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SoftLandingEnabled",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SoftLandingEnabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SubscribedContent338393",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SubscribedContent-338393Enabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SubscribedContent353694",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SubscribedContent-353694Enabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    DebloatTarget {
        id: "SubscribedContent353696",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        value_name: "SubscribedContent-353696Enabled",
        apply_dword: 0,
        default_restore: None,
        category: DebloatCategory::TelemetryAds,
    },
    // 9. Taskbar right-click "End Task" quick kill.
    DebloatTarget {
        id: "TaskbarEndTask",
        scope: RegScope::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
        value_name: "TaskbarEndTask",
        apply_dword: 1,
        default_restore: None,
        category: DebloatCategory::ShellQoL,
    },
];

/// Служебная служба подсистемы Windows, отключаемая вместе с ИИ-компонентами.
pub const WSAI_SERVICE_NAME: &str = "WSAIFabricSvc";
/// Ветка реестра `HKLM\SYSTEM\CurrentControlSet\Services\WSAIFabricSvc`.
pub const WSAI_SERVICE_SUBKEY: &str = r"SYSTEM\CurrentControlSet\Services\WSAIFabricSvc";
/// Имя DWORD-параметра типа запуска службы.
pub const WSAI_START_VALUE: &str = "Start";
/// Ключ снимка, в котором хранится исходный тип запуска службы.
pub const WSAI_SNAPSHOT_KEY: &str = "WSAIFabricSvcStart";
/// Ветка рекомендуемых политик Microsoft Edge.
pub const EDGE_RECOMMENDED_SUBKEY: &str = r"SOFTWARE\Policies\Microsoft\Edge\Recommended";
/// Политика разгона при старте Microsoft Edge.
pub const EDGE_STARTUP_BOOST_VALUE: &str = "StartupBoostEnabled";
/// Политика фоновых процессов Microsoft Edge.
pub const EDGE_BACKGROUND_MODE_VALUE: &str = "BackgroundModeEnabled";
/// Имя файла снимка деблоата в каталоге `Backups`.
pub const DEBLOAT_SNAPSHOT_FILE: &str = "debloat_snapshot.json";

/// Приватный FFI-слой `advapi32` без внешних крейтов.
#[cfg(target_os = "windows")]
#[allow(dead_code)]
mod win32 {
    pub(super) const HKEY_CURRENT_USER: usize = 0x8000_0001;
    pub(super) const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub(super) const KEY_QUERY_VALUE: u32 = 0x0001;
    pub(super) const KEY_SET_VALUE: u32 = 0x0002;
    pub(super) const KEY_WOW64_64KEY: u32 = 0x0100;
    pub(super) const REG_DWORD: u32 = 4;

    pub(super) const SC_MANAGER_CONNECT: u32 = 0x0001;
    pub(super) const SERVICE_QUERY_STATUS: u32 = 0x0004;
    pub(super) const SERVICE_STOP: u32 = 0x0020;
    pub(super) const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
    pub(super) const SERVICE_CONTROL_STOP: u32 = 0x0000_0001;
    pub(super) const SERVICE_NO_CHANGE: u32 = 0xFFFF_FFFF;
    pub(super) const SERVICE_DEMAND_START: u32 = 0x0000_0003;
    pub(super) const SERVICE_DISABLED: u32 = 0x0000_0004;

    pub(super) const ERROR_FILE_NOT_FOUND: i32 = 2;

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
        dw_service_type: u32,
        dw_current_state: u32,
        dw_controls_accepted: u32,
        dw_win32_exit_code: u32,
        dw_service_specific_exit_code: u32,
        dw_check_point: u32,
        dw_wait_hint: u32,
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
        pub(super) fn ControlService(
            hService: usize,
            dwControl: u32,
            lpServiceStatus: *mut SERVICE_STATUS,
        ) -> i32;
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
        pub(super) fn CloseServiceHandle(hSCObject: usize) -> i32;
    }
}

/// Корневой ключ `RegScope` как handle для Win32 API.
#[cfg(target_os = "windows")]
fn root_key(scope: RegScope) -> usize {
    match scope {
        RegScope::Hkcu => win32::HKEY_CURRENT_USER,
        RegScope::Hklm => win32::HKEY_LOCAL_MACHINE,
    }
}

/// Чтение DWORD из реестра; `None` если параметр или ветка отсутствуют.
#[cfg(target_os = "windows")]
fn read_reg_dword(scope: RegScope, subkey: &str, name: &str) -> Option<u32> {
    let path = win32::to_wide(subkey);
    let value = win32::to_wide(name);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            root_key(scope),
            path.as_ptr(),
            0,
            win32::KEY_QUERY_VALUE | win32::KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if rc != 0 {
        return None;
    }

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut reg_type: u32 = 0;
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

/// Создание ветки при необходимости и запись DWORD; возвращает Win32 код ошибки.
#[cfg(target_os = "windows")]
fn write_reg_dword(scope: RegScope, subkey: &str, name: &str, val: u32) -> Result<(), i32> {
    let path = win32::to_wide(subkey);
    let value = win32::to_wide(name);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            root_key(scope),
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
        return Err(rc);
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

    if rc == 0 {
        Ok(())
    } else {
        Err(rc)
    }
}

/// Удаление значения реестра; отсутствие параметра (`ERROR_FILE_NOT_FOUND`) — успех.
#[cfg(target_os = "windows")]
fn delete_reg_value(scope: RegScope, subkey: &str, name: &str) -> Result<(), i32> {
    let path = win32::to_wide(subkey);
    let value = win32::to_wide(name);
    let mut handle = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            root_key(scope),
            path.as_ptr(),
            0,
            win32::KEY_SET_VALUE | win32::KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if rc != 0 {
        // Ветки нет — удалять нечего, это штатная ситуация.
        return Ok(());
    }

    let rc = unsafe { win32::RegDeleteValueW(handle, value.as_ptr()) };
    unsafe {
        win32::RegCloseKey(handle);
    }

    if rc == 0 || rc == win32::ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(rc)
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

/// Итог попытки изменить тип запуска службы `WSAIFabricSvc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WsaiServiceOutcome {
    Changed,
    NotInstalled,
}

/// Разбор Win32-кода при открытии службы: `ERROR_SERVICE_DOES_NOT_EXIST` (1060)
/// означает, что служба не установлена в данной сборке Windows.
pub fn wsai_outcome_from_win32_open_error(raw_err: Option<i32>) -> Result<WsaiServiceOutcome, i32> {
    if raw_err == Some(1060) {
        Ok(WsaiServiceOutcome::NotInstalled)
    } else {
        Err(raw_err.unwrap_or(1))
    }
}

/// Формирование честной записи журнала для отключения `WSAIFabricSvc` при применении деблоата.
pub fn wsai_apply_log_entry(
    outcome: Result<WsaiServiceOutcome, i32>,
    lang: AppLanguage,
) -> ((String, String), bool) {
    match outcome {
        Ok(WsaiServiceOutcome::Changed) => (
            (
                "info".to_string(),
                tr(
                    lang,
                    "WSAIFabricSvc stopped and set to Disabled.",
                    "WSAIFabricSvc остановлена и переведена в Disabled.",
                )
                .to_string(),
            ),
            false,
        ),
        Ok(WsaiServiceOutcome::NotInstalled) => (
            (
                "info".to_string(),
                tr(
                    lang,
                    "WSAIFabricSvc is not installed on this Windows build; skipped.",
                    "Служба WSAIFabricSvc не установлена в этой сборке Windows; пропущено.",
                )
                .to_string(),
            ),
            false,
        ),
        Err(code) => (
            (
                "warn".to_string(),
                match lang {
                    AppLanguage::En => {
                        format!("WSAIFabricSvc not changed (Win32 error {code}).")
                    }
                    AppLanguage::Ru => {
                        format!("WSAIFabricSvc не изменена (ошибка Win32 {code}).")
                    }
                },
            ),
            true,
        ),
    }
}

/// Формирование честной записи журнала для отката `WSAIFabricSvc`.
pub fn wsai_restore_log_entry(
    outcome: Result<WsaiServiceOutcome, i32>,
    from_snapshot: bool,
    lang: AppLanguage,
) -> ((String, String), bool) {
    match outcome {
        Ok(WsaiServiceOutcome::Changed) => {
            let msg = if from_snapshot {
                tr(
                    lang,
                    "WSAIFabricSvc start type restored from snapshot.",
                    "Тип запуска WSAIFabricSvc восстановлен из снимка.",
                )
            } else {
                tr(
                    lang,
                    "WSAIFabricSvc set to Manual.",
                    "WSAIFabricSvc переведена в Manual.",
                )
            };
            (("info".to_string(), msg.to_string()), false)
        }
        Ok(WsaiServiceOutcome::NotInstalled) => (
            (
                "info".to_string(),
                tr(
                    lang,
                    "WSAIFabricSvc is not installed on this Windows build; restore skipped.",
                    "Служба WSAIFabricSvc не установлена в этой сборке Windows; восстановление пропущено.",
                )
                .to_string(),
            ),
            false,
        ),
        Err(code) => (
            (
                "warn".to_string(),
                match lang {
                    AppLanguage::En => {
                        format!("WSAIFabricSvc start type not restored (Win32 error {code}).")
                    }
                    AppLanguage::Ru => {
                        format!("Тип запуска WSAIFabricSvc не восстановлен (ошибка Win32 {code}).")
                    }
                },
            ),
            true,
        ),
    }
}

/// Останов службы и перевод её в указанный тип запуска.
///
/// Отсутствующая служба (`ERROR_SERVICE_DOES_NOT_EXIST` = 1060) возвращает
/// `Ok(WsaiServiceOutcome::NotInstalled)` вместо ошибки или ложного `Changed`.
#[cfg(target_os = "windows")]
fn set_service_start_type(service_name: &str, start_type: u32) -> Result<WsaiServiceOutcome, i32> {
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
            .unwrap_or(1));
    }

    let access = win32::SERVICE_QUERY_STATUS | win32::SERVICE_STOP | win32::SERVICE_CHANGE_CONFIG;
    let service = unsafe { win32::OpenServiceW(scm, name.as_ptr(), access) };
    if service == 0 {
        let err = std::io::Error::last_os_error();
        unsafe {
            win32::CloseServiceHandle(scm);
        }
        return wsai_outcome_from_win32_open_error(err.raw_os_error());
    }

    if start_type == win32::SERVICE_DISABLED {
        let mut status = unsafe { std::mem::zeroed::<win32::SERVICE_STATUS>() };
        unsafe {
            win32::ControlService(service, win32::SERVICE_CONTROL_STOP, &mut status);
        }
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
        Ok(WsaiServiceOutcome::Changed)
    }
}

/// Служба установлена в SCM (проверка по дескриптору с запросом статуса).
#[cfg(target_os = "windows")]
fn service_is_installed(service_name: &str) -> bool {
    let name = win32::to_wide(service_name);
    let scm = unsafe {
        win32::OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            win32::SC_MANAGER_CONNECT,
        )
    };
    if scm == 0 {
        return false;
    }
    let service = unsafe { win32::OpenServiceW(scm, name.as_ptr(), win32::SERVICE_QUERY_STATUS) };
    let installed = service != 0;
    unsafe {
        if installed {
            win32::CloseServiceHandle(service);
        }
        win32::CloseServiceHandle(scm);
    }
    installed
}

/// Путь к файлу снимка: `<root>\Backups\debloat_snapshot.json`.
pub fn debloat_snapshot_path(root: &Path) -> PathBuf {
    root.join("Backups").join(DEBLOAT_SNAPSHOT_FILE)
}

/// Разбор плоского JSON-снимка в стиле PowerShell `ConvertTo-Json`.
///
/// Формат: `{"<id>": <DWORD|null>, ...}`. Пропускает UTF-8 BOM, созданный
/// старыми версиями движка, и принимает знаковые/беззнаковые целые JSON-значения.
pub fn parse_debloat_snapshot(raw_json: &str) -> Result<BTreeMap<String, Option<u32>>, String> {
    let trimmed = raw_json.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(BTreeMap::new());
    }

    let parsed: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("Snapshot JSON parse error: {e}"))?;

    let obj = parsed
        .as_object()
        .ok_or_else(|| "Snapshot JSON must be a flat object of DWORD or null values".to_string())?;

    let mut map: BTreeMap<String, Option<u32>> = BTreeMap::new();
    for (key, value) in obj {
        match value {
            serde_json::Value::Null => {
                map.insert(key.clone(), None);
            }
            serde_json::Value::Number(num) => {
                let converted = if let Some(u) = num.as_u64() {
                    u32::try_from(u).ok()
                } else if let Some(i) = num.as_i64() {
                    i32::try_from(i).ok().map(|s| s as u32)
                } else {
                    None
                };
                match converted {
                    Some(dword) => {
                        map.insert(key.clone(), Some(dword));
                    }
                    None => {
                        return Err(format!(
                            "Snapshot key '{}' is not a valid DWORD value",
                            key
                        ));
                    }
                }
            }
            other => {
                return Err(format!(
                    "Snapshot key '{}' has unsupported value type: {other}",
                    key
                ));
            }
        }
    }

    Ok(map)
}

/// План отката с раздельным управлением системным (`HKLM`) и пользовательским (`HKCU`) контурами.
pub fn compute_converged_restore_plan(
    snapshot: Option<&BTreeMap<String, Option<u32>>>,
    restore_system: bool,
    restore_user: bool,
    is_system: bool,
) -> Vec<(&'static DebloatTarget, Option<u32>)> {
    let mut plan: Vec<(&'static DebloatTarget, Option<u32>)> = Vec::new();

    for target in DEBLOAT_TARGETS {
        if !restore_system && target.scope == RegScope::Hklm {
            continue;
        }
        if (!restore_user || is_system) && target.scope == RegScope::Hkcu {
            continue;
        }

        let snapshot_value = snapshot.and_then(|map| map.get(target.id)).copied().flatten();
        let resolved = match snapshot_value {
            Some(value) => Some(value),
            None => target.default_restore,
        };
        plan.push((target, resolved));
    }

    plan
}

/// План отката: `(цель, значение)`, где `None` означает удаление параметра.
///
/// Значения из снимка приоритетнее `default_restore`; снимок может отсутствовать
/// целиком, если пользователь запускал откат без предварительного сохранения.
pub fn compute_restore_plan(
    snapshot: Option<&BTreeMap<String, Option<u32>>>,
    user_only: bool,
    is_system: bool,
) -> Vec<(&'static DebloatTarget, Option<u32>)> {
    compute_converged_restore_plan(snapshot, !user_only, true, is_system)
}

/// Удаляет `Backups\debloat_snapshot.json` ТОЛЬКО если:
/// - использовался автономный файл снимка (`used_standalone_snap`),
/// - текущий процесс не работает от имени `SYSTEM` (`!is_system`),
/// - откат сошёлся к полностью восстановленному состоянию (`allow_delete_snapshot`),
/// - и не было ни одной ошибки восстановления (`failed == 0`).
pub fn finalize_debloat_snapshot_file(
    snap_path: &Path,
    used_standalone_snap: bool,
    is_system: bool,
    allow_delete_snapshot: bool,
    failed: usize,
    lang: AppLanguage,
    log_entries: &mut Vec<(String, String)>,
) {
    if !used_standalone_snap || is_system {
        return;
    }
    if failed > 0 {
        log_entries.push((
            "warn".into(),
            tr(
                lang,
                "Debloat snapshot kept because some values failed to restore.",
                "Файл снимка деблоата сохранён, так как не все значения удалось восстановить.",
            )
            .to_string(),
        ));
        return;
    }
    if !allow_delete_snapshot {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Debloat snapshot preserved because full restore is still pending.",
                "Файл снимка деблоата сохранён, так как полное восстановление ещё не завершено.",
            )
            .to_string(),
        ));
        return;
    }
    if let Err(e) = std::fs::remove_file(snap_path) {
        let detail = match lang {
            AppLanguage::En => {
                format!("Snapshot file not deleted '{}': {e}", snap_path.display())
            }
            AppLanguage::Ru => {
                format!("Файл снимка не удалён '{}': {e}", snap_path.display())
            }
        };
        log_entries.push(("warn".into(), detail));
    } else {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Debloat snapshot file deleted.",
                "Файл снимка деблоата удалён.",
            )
            .to_string(),
        ));
    }
}

/// Чтение `services_whitelist.json` -> `ProtectedServices`.
fn read_protected_services(root: &Path) -> Vec<String> {
    let path = root.join("Config").join("services_whitelist.json");
    read_json_string_array(&path, "ProtectedServices")
}

/// Чтение `services_blacklist.json` -> `TargetServices[].Name`.
fn read_blacklisted_services(root: &Path) -> Vec<String> {
    let path = root.join("Config").join("services_blacklist.json");
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(_) => return Vec::new(),
    };
    let value: serde_json::Value = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    let mut names = Vec::new();
    if let Some(list) = value.get("TargetServices").and_then(|v| v.as_array()) {
        for item in list {
            match item {
                serde_json::Value::String(name) => names.push(name.clone()),
                serde_json::Value::Object(map) => {
                    if let Some(name) = map.get("Name").and_then(|v| v.as_str()) {
                        names.push(name.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    names
}

/// Чтение массива строк из произвольного JSON-ключа файла конфигурации.
fn read_json_string_array(path: &Path, key: &str) -> Vec<String> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(_) => return Vec::new(),
    };
    let value: serde_json::Value = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    let mut names = Vec::new();
    if let Some(list) = value.get(key).and_then(|v| v.as_array()) {
        for item in list {
            if let Some(name) = item.as_str() {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// Разрешено ли отключить `WSAIFabricSvc` текущей конфигурацией служб.
///
/// Служба отключается только если её нет в `ProtectedServices` и при этом она
/// явно перечислена в `TargetServices` (сравнение без учёта регистра).
fn service_allowed_to_disable(root: &Path, service_name: &str) -> bool {
    if is_immutable_core_service(service_name) {
        return false;
    }
    let protected = read_protected_services(root);
    if protected
        .iter()
        .any(|name| service_names_match(name, service_name))
    {
        return false;
    }

    let blacklisted = read_blacklisted_services(root);
    blacklisted
        .iter()
        .any(|name| service_names_match(name, service_name))
}

/// Запуск `auditpol.exe` с заданными аргументами (best-effort, без окна).
#[cfg(target_os = "windows")]
fn run_auditpol(args: &[&str]) {
    if let Some(binary) = resolve_system32_binary("auditpol.exe") {
        let mut cmd = Command::new(binary);
        cmd.args(args);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
    }
}

/// Применение глубокого деблоата Windows 11 (аналог `-All` в PowerShell).
///
/// 1. Фиксирует исходные DWORD всех целей и типа запуска `WSAIFabricSvc`
///    в `Backups\debloat_snapshot.json` (только если снимка ещё нет).
/// 2. Пишет политики реестра, пропуская `HKCU` под `NT AUTHORITY\SYSTEM`.
/// 3. Блокирует Startup Boost и фоновый режим Microsoft Edge.
/// 4. Останавливает и отключает `WSAIFabricSvc`, если это разрешено
///    конфигурацией служб.
/// 5. Подавляет аудит событий безопасности через `auditpol`.
#[cfg(target_os = "windows")]
pub fn apply_windows11_debloat_native(
    root: &Path,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let is_system = is_running_as_system();

    let backups = root.join("Backups");
    if !backups.exists() {
        std::fs::create_dir_all(&backups).map_err(|e| match lang {
            AppLanguage::En => format!(
                "Failed to create Backups directory '{}': {e}",
                backups.display()
            ),
            AppLanguage::Ru => format!(
                "Не удалось создать каталог Backups '{}': {e}",
                backups.display()
            ),
        })?;
    }

    let mut log_entries: Vec<(String, String)> = Vec::new();

    // Снимок до деблоата — единственный источник точного отката.
    let snap_path = debloat_snapshot_path(root);
    if !snap_path.exists() {
        let mut snapshot: BTreeMap<String, Option<u32>> = BTreeMap::new();
        for target in DEBLOAT_TARGETS {
            if is_system && target.scope == RegScope::Hkcu {
                continue;
            }
            let current = read_reg_dword(target.scope, target.subkey, target.value_name);
            snapshot.insert(target.id.to_string(), current);
        }
        snapshot.insert(
            WSAI_SNAPSHOT_KEY.to_string(),
            read_reg_dword(RegScope::Hklm, WSAI_SERVICE_SUBKEY, WSAI_START_VALUE),
        );

        write_json_no_bom(&snap_path, &snapshot).map_err(|e| match lang {
            AppLanguage::En => format!(
                "Failed to write debloat snapshot '{}': {e}",
                snap_path.display()
            ),
            AppLanguage::Ru => format!(
                "Не удалось записать снимок деблоата '{}': {e}",
                snap_path.display()
            ),
        })?;
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Pre-debloat snapshot saved.",
                "Снимок до деблоата сохранён.",
            )
            .to_string(),
        ));
    } else {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Existing debloat snapshot reused.",
                "Существующий снимок деблоата переиспользован.",
            )
            .to_string(),
        ));
    }

    // Реестр: все цели таблицы, HKCU пропускается под SYSTEM.
    let mut applied = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    for target in DEBLOAT_TARGETS {
        if is_system && target.scope == RegScope::Hkcu {
            skipped += 1;
            continue;
        }
        match write_reg_dword(
            target.scope,
            target.subkey,
            target.value_name,
            target.apply_dword,
        ) {
            Ok(()) => applied += 1,
            Err(code) => {
                failed += 1;
                let detail = match lang {
                    AppLanguage::En => format!(
                        "Registry value '{}' not written (Win32 error {code}).",
                        target.id
                    ),
                    AppLanguage::Ru => format!(
                        "Параметр реестра '{}' не записан (ошибка Win32 {code}).",
                        target.id
                    ),
                };
                log_entries.push(("warn".into(), detail));
            }
        }
    }

    if skipped > 0 {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "HKCU targets skipped under the SYSTEM account.",
                "Цели HKCU пропущены под учётной записью SYSTEM.",
            )
            .to_string(),
        ));
    }

    let registry_summary = match lang {
        AppLanguage::En => format!("Registry policies written: {applied}."),
        AppLanguage::Ru => format!("Политик реестра записано: {applied}."),
    };
    log_entries.push(("info".into(), registry_summary));

    // Microsoft Edge: Startup Boost и фоновые процессы.
    for (value_name, english, russian) in [
        (
            EDGE_STARTUP_BOOST_VALUE,
            "Edge Startup Boost blocked.",
            "Startup Boost Edge заблокирован.",
        ),
        (
            EDGE_BACKGROUND_MODE_VALUE,
            "Edge background mode blocked.",
            "Фоновый режим Edge заблокирован.",
        ),
    ] {
        match write_reg_dword(RegScope::Hklm, EDGE_RECOMMENDED_SUBKEY, value_name, 0) {
            Ok(()) => {
                log_entries.push(("info".into(), tr(lang, english, russian).to_string()));
            }
            Err(code) => {
                failed += 1;
                let detail = match lang {
                    AppLanguage::En => format!(
                        "Edge policy '{value_name}' not written (Win32 error {code})."
                    ),
                    AppLanguage::Ru => format!(
                        "Политика Edge '{value_name}' не записана (ошибка Win32 {code})."
                    ),
                };
                log_entries.push(("warn".into(), detail));
            }
        }
    }

    // Служба подсистемы: отключение только при явном разрешении конфигурации.
    if service_allowed_to_disable(root, WSAI_SERVICE_NAME) {
        let (detail, svc_failed) = wsai_apply_log_entry(
            set_service_start_type(WSAI_SERVICE_NAME, win32::SERVICE_DISABLED),
            lang,
        );
        if svc_failed {
            failed += 1;
        }
        log_entries.push(detail);
    } else {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "WSAIFabricSvc retained per service configuration.",
                "WSAIFabricSvc сохранена согласно конфигурации служб.",
            )
            .to_string(),
        ));
    }

    // Аудит событий безопасности: полное подачение.
    run_auditpol(&["/set", "/category:*", "/success:disable", "/failure:disable"]);
    log_entries.push((
        "info".into(),
        tr(
            lang,
            "Security event auditing suppressed.",
            "Аудит событий безопасности подавлен.",
        )
        .to_string(),
    ));
    let success = failed == 0;
    let (level, message) = if success {
        (
            "success",
            tr(
                lang,
                "Windows 11 deep debloat applied successfully.",
                "Глубокий деблоат Windows 11 применён успешно.",
            )
            .to_string(),
        )
    } else {
        (
            "warn",
            match lang {
                AppLanguage::En => format!(
                    "Windows 11 deep debloat finished with {failed} failure(s) (see event log)."
                ),
                AppLanguage::Ru => format!(
                    "Глубокий деблоат Windows 11 завершён с ошибками: {failed} (см. журнал событий)."
                ),
            },
        )
    };
    log_entries.push((level.into(), message.clone()));
    Ok(ActionResult {
        success,
        message,
        log_entries,
    })
}

#[cfg(any(target_os = "windows", test))]
trait DebloatRestoreOps {
    fn write_reg_dword(&self, scope: RegScope, subkey: &str, name: &str, val: u32) -> Result<(), i32>;
    fn delete_reg_value(&self, scope: RegScope, subkey: &str, name: &str) -> Result<(), i32>;
    fn service_is_installed(&self, service_name: &str) -> bool;
    fn set_service_start_type(
        &self,
        service_name: &str,
        start_type: u32,
    ) -> Result<WsaiServiceOutcome, i32>;
    fn restore_logon_audit(&self);
}

#[cfg(target_os = "windows")]
struct RealDebloatRestoreOps;

#[cfg(target_os = "windows")]
impl DebloatRestoreOps for RealDebloatRestoreOps {
    fn write_reg_dword(&self, scope: RegScope, subkey: &str, name: &str, val: u32) -> Result<(), i32> {
        write_reg_dword(scope, subkey, name, val)
    }

    fn delete_reg_value(&self, scope: RegScope, subkey: &str, name: &str) -> Result<(), i32> {
        delete_reg_value(scope, subkey, name)
    }

    fn service_is_installed(&self, service_name: &str) -> bool {
        service_is_installed(service_name)
    }

    fn set_service_start_type(
        &self,
        service_name: &str,
        start_type: u32,
    ) -> Result<WsaiServiceOutcome, i32> {
        set_service_start_type(service_name, start_type)
    }

    fn restore_logon_audit(&self) {
        run_auditpol(&["/set", "/subcategory:Logon", "/success:enable", "/failure:enable"]);
    }
}

#[cfg(any(target_os = "windows", test))]
fn restore_windows11_debloat_converged_inner(
    root: &Path,
    restore_system: bool,
    restore_user: bool,
    allow_delete_snapshot: bool,
    is_system: bool,
    lang: AppLanguage,
    ops: &dyn DebloatRestoreOps,
) -> Result<ActionResult, String> {
    const DEMAND_START_CODE: u32 = 3;
    let snap_path = debloat_snapshot_path(root);

    let mut log_entries: Vec<(String, String)> = Vec::new();

    let mut snapshot: Option<BTreeMap<String, Option<u32>>> = None;
    let used_standalone_snap = snap_path.exists();
    if used_standalone_snap {
        match std::fs::read_to_string(&snap_path) {
            Ok(raw) => match parse_debloat_snapshot(&raw) {
                Ok(map) => snapshot = Some(map),
                Err(e) => {
                    let detail = match lang {
                        AppLanguage::En => format!("Snapshot ignored, using defaults: {e}"),
                        AppLanguage::Ru => format!("Снимок проигнорирован, взяты значения по умолчанию: {e}"),
                    };
                    log_entries.push(("warn".into(), detail));
                }
            },
            Err(e) => {
                let detail = match lang {
                    AppLanguage::En => format!("Snapshot unreadable, using defaults: {e}"),
                    AppLanguage::Ru => format!("Снимок недоступен, взяты значения по умолчанию: {e}"),
                };
                log_entries.push(("warn".into(), detail));
            }
        }
    } else {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "No debloat snapshot found, restoring defaults.",
                "Снимок деблоата не найден, выполняется откат к значениям по умолчанию.",
            )
            .to_string(),
        ));
    }

    // Реестр: восстановление значений из снимка или удаление параметров.
    let plan = compute_converged_restore_plan(
        snapshot.as_ref(),
        restore_system,
        restore_user,
        is_system,
    );
    let mut restored = 0usize;
    let mut removed = 0usize;
    let mut failed = 0usize;
    for (target, value) in plan {
        match value {
            Some(dword) => match ops.write_reg_dword(target.scope, target.subkey, target.value_name, dword) {
                Ok(()) => restored += 1,
                Err(code) => {
                    failed += 1;
                    let detail = match lang {
                        AppLanguage::En => format!(
                            "Registry value '{}' not restored (Win32 error {code}).",
                            target.id
                        ),
                        AppLanguage::Ru => format!(
                            "Параметр реестра '{}' не восстановлен (ошибка Win32 {code}).",
                            target.id
                        ),
                    };
                    log_entries.push(("warn".into(), detail));
                }
            },
            None => match ops.delete_reg_value(target.scope, target.subkey, target.value_name) {
                Ok(()) => removed += 1,
                Err(code) => {
                    failed += 1;
                    let detail = match lang {
                        AppLanguage::En => format!(
                            "Registry value '{}' not removed (Win32 error {code}).",
                            target.id
                        ),
                        AppLanguage::Ru => format!(
                            "Параметр реестра '{}' не удалён (ошибка Win32 {code}).",
                            target.id
                        ),
                    };
                    log_entries.push(("warn".into(), detail));
                }
            },
        }
    }
    let registry_summary = match lang {
        AppLanguage::En => {
            format!("Registry values restored: {restored}, removed: {removed}.")
        }
        AppLanguage::Ru => {
            format!("Значений реестра восстановлено: {restored}, удалено: {removed}.")
        }
    };
    log_entries.push(("info".into(), registry_summary));

    if !restore_user || is_system {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "HKCU debloat targets skipped (System-only scope or SYSTEM account).",
                "Цели HKCU деблоата пропущены (контур System или учётная запись SYSTEM).",
            )
            .to_string(),
        ));
    }

    if restore_system {
        // Политики Microsoft Edge снимаются полностью.
        for value_name in [EDGE_STARTUP_BOOST_VALUE, EDGE_BACKGROUND_MODE_VALUE] {
            if let Err(code) =
                ops.delete_reg_value(RegScope::Hklm, EDGE_RECOMMENDED_SUBKEY, value_name)
            {
                failed += 1;
                let detail = match lang {
                    AppLanguage::En => {
                        format!("Edge policy '{value_name}' not removed (Win32 error {code}).")
                    }
                    AppLanguage::Ru => {
                        format!("Политика Edge '{value_name}' не удалена (ошибка Win32 {code}).")
                    }
                };
                log_entries.push(("warn".into(), detail));
            }
        }
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Edge policies removed.",
                "Политики Edge удалены.",
            )
            .to_string(),
        ));

        // Служба подсистемы: исходный тип запуска из снимка либо Manual (через SCM).
        let wsai_start = snapshot
            .as_ref()
            .and_then(|map| map.get(WSAI_SNAPSHOT_KEY))
            .and_then(|value| *value);
        let desired_start = wsai_start.unwrap_or(DEMAND_START_CODE);
        let outcome = if wsai_start.is_some() || ops.service_is_installed(WSAI_SERVICE_NAME) {
            ops.set_service_start_type(WSAI_SERVICE_NAME, desired_start)
        } else {
            Ok(WsaiServiceOutcome::NotInstalled)
        };
        let (entry, svc_failed) = wsai_restore_log_entry(outcome, wsai_start.is_some(), lang);
        if svc_failed {
            failed += 1;
        }
        log_entries.push(entry);

        // Аудит входов в систему возвращается в исходное состояние.
        ops.restore_logon_audit();
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "Security event auditing for logon restored.",
                "Аудит событий входа в систему восстановлен.",
            )
            .to_string(),
        ));
    } else {
        log_entries.push((
            "info".into(),
            tr(
                lang,
                "User-scoped debloat restore: skipped HKLM Edge policies, WSAIFabricSvc, and auditpol.",
                "Откат деблоата уровня пользователя: политики Edge (HKLM), WSAIFabricSvc и auditpol пропущены.",
            )
            .to_string(),
        ));
    }

    finalize_debloat_snapshot_file(
        &snap_path,
        used_standalone_snap,
        is_system,
        allow_delete_snapshot,
        failed,
        lang,
        &mut log_entries,
    );

    let success = failed == 0;
    let (level, message) = if success {
        (
            "success",
            tr(
                lang,
                "Windows 11 debloat reverted to the original state.",
                "Деблоат Windows 11 возвращён в исходное состояние.",
            )
            .to_string(),
        )
    } else {
        (
            "warn",
            match lang {
                AppLanguage::En => format!(
                    "Windows 11 debloat restore finished with {failed} failure(s) (see event log)."
                ),
                AppLanguage::Ru => format!(
                    "Откат деблоата Windows 11 завершён с ошибками: {failed} (см. журнал событий)."
                ),
            },
        )
    };
    log_entries.push((level.into(), message.clone()));
    Ok(ActionResult {
        success,
        message,
        log_entries,
    })
}

/// Откат глубокого деблоата Windows 11
/// (аналог `Restore-Windows11DebloatOptimizations` в PowerShell).
///
/// Читает `Backups\debloat_snapshot.json`, восстанавливает исходные DWORD
/// (или удаляет параметры, которых не было), снимает политики Edge,
/// возвращает `WSAIFabricSvc` в исходный тип запуска и включает аудит входов.
#[cfg(target_os = "windows")]
pub fn restore_windows11_debloat_native(
    root: &Path,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    restore_windows11_debloat_scoped_native(root, false, lang)
}

/// Конвергентный откат глубокого деблоата Windows 11 с раздельным управлением
/// системным и пользовательским контурами и удалением `debloat_snapshot.json`
/// строго при `allow_delete_snapshot && !is_system && failed == 0`.
#[cfg(target_os = "windows")]
pub fn restore_windows11_debloat_converged_native(
    root: &Path,
    restore_system: bool,
    restore_user: bool,
    allow_delete_snapshot: bool,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let is_system = is_running_as_system();
    restore_windows11_debloat_converged_inner(
        root,
        restore_system,
        restore_user,
        allow_delete_snapshot,
        is_system,
        lang,
        &RealDebloatRestoreOps,
    )
}

/// Откат глубокого деблоата Windows 11 с выбором области:
/// при `user_only == true` восстанавливаются только параметры `HKCU`,
/// пропускаются операции уровня администратора (`HKLM` Edge, `WSAIFabricSvc`, `auditpol`),
/// а файл снимка `debloat_snapshot.json` сохраняется до системного отката.
#[cfg(target_os = "windows")]
pub fn restore_windows11_debloat_scoped_native(
    root: &Path,
    user_only: bool,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    restore_windows11_debloat_converged_native(root, !user_only, true, !user_only, lang)
}

/// Кросс-платформенная заглушка: реестр и SCM доступны только в Windows.
#[cfg(not(target_os = "windows"))]
pub fn apply_windows11_debloat_native(
    _root: &Path,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    Err(tr(
        lang,
        "Windows 11 debloat is only available on Windows.",
        "Деблоат Windows 11 доступен только в Windows.",
    )
    .to_string())
}

/// Кросс-платформенная заглушка: реестр и SCM доступны только в Windows.
#[cfg(not(target_os = "windows"))]
pub fn restore_windows11_debloat_converged_native(
    _root: &Path,
    _restore_system: bool,
    _restore_user: bool,
    _allow_delete_snapshot: bool,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    Err(tr(
        lang,
        "Windows 11 debloat restore is only available on Windows.",
        "Откат деблоата Windows 11 доступен только в Windows.",
    )
    .to_string())
}

/// Кросс-платформенная заглушка: реестр и SCM доступны только в Windows.
#[cfg(not(target_os = "windows"))]
pub fn restore_windows11_debloat_scoped_native(
    root: &Path,
    user_only: bool,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    restore_windows11_debloat_converged_native(root, !user_only, true, !user_only, lang)
}

/// Кросс-платформенная заглушка: реестр и SCM доступны только в Windows.
#[cfg(not(target_os = "windows"))]
pub fn restore_windows11_debloat_native(
    root: &Path,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    restore_windows11_debloat_scoped_native(root, false, lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Таблица целей: количество, уникальность и чистота путей реестра.
    #[test]
    fn test_debloat_targets_integrity() {
        assert_eq!(DEBLOAT_TARGETS.len(), 30);

        let mut ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for target in DEBLOAT_TARGETS {
            assert!(ids.insert(target.id), "duplicate debloat id: {}", target.id);
            assert!(
                !target.subkey.starts_with("HKCU"),
                "{} has HKCU prefix",
                target.id
            );
            assert!(
                !target.subkey.starts_with("HKLM"),
                "{} has HKLM prefix",
                target.id
            );
            assert!(
                !target.subkey.starts_with('\\'),
                "{} has leading backslash",
                target.id
            );
            assert!(!target.subkey.is_empty(), "{} has empty subkey", target.id);
            assert!(
                !target.value_name.is_empty(),
                "{} has empty value name",
                target.id
            );
        }
        assert_eq!(ids.len(), DEBLOAT_TARGETS.len());

        // Точечные проверки по источнику в Core/SystemOptimizer.ps1.
        let by_id = |id: &str| DEBLOAT_TARGETS.iter().find(|t| t.id == id).copied();

        let game_dvr = by_id("GameDVR_Enabled").expect("GameDVR_Enabled present");
        assert_eq!(game_dvr.scope, RegScope::Hkcu);
        assert_eq!(game_dvr.subkey, r"System\GameConfigStore");
        assert_eq!(game_dvr.value_name, "GameDVR_Enabled");
        assert_eq!(game_dvr.apply_dword, 0);
        assert_eq!(game_dvr.default_restore, Some(1));
        assert_eq!(game_dvr.category, DebloatCategory::GameBar);

        let copilot = by_id("TurnOffWindowsCopilot").expect("TurnOffWindowsCopilot present");
        assert_eq!(copilot.scope, RegScope::Hkcu);
        assert_eq!(
            copilot.subkey,
            r"Software\Policies\Microsoft\Windows\WindowsCopilot"
        );
        assert_eq!(copilot.apply_dword, 1);
        assert_eq!(copilot.default_restore, None);
        assert_eq!(copilot.category, DebloatCategory::Ai);

        let widgets = by_id("TaskbarDa").expect("TaskbarDa present");
        assert_eq!(
            widgets.subkey,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"
        );
        assert_eq!(widgets.apply_dword, 0);
        assert_eq!(widgets.default_restore, Some(1));
        assert_eq!(widgets.category, DebloatCategory::Widgets);

        let wpbt = by_id("DisableWPBTExecution").expect("DisableWPBTExecution present");
        assert_eq!(wpbt.scope, RegScope::Hklm);
        assert_eq!(wpbt.subkey, r"SYSTEM\CurrentControlSet\Control\Session Manager");
        assert_eq!(wpbt.apply_dword, 1);
        assert_eq!(wpbt.default_restore, None);
        assert_eq!(wpbt.category, DebloatCategory::OemBloat);

        let end_task = by_id("TaskbarEndTask").expect("TaskbarEndTask present");
        assert_eq!(end_task.scope, RegScope::Hkcu);
        assert_eq!(
            end_task.subkey,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings"
        );
        assert_eq!(end_task.apply_dword, 1);
        assert_eq!(end_task.default_restore, None);
        assert_eq!(end_task.category, DebloatCategory::ShellQoL);
    }

    /// Совместимость формата снимка PowerShell: BOM, `null` и числовые DWORD.
    #[test]
    fn test_powershell_snapshot_json_compat() {
        let raw = "\u{feff}{\"WSAIFabricSvcStart\": 3, \"GameDVR_Enabled\": 1, \"AllowGameDVR\": null}";
        let parsed = parse_debloat_snapshot(raw).expect("BOM + null + DWORD must parse");

        assert_eq!(parsed.get("WSAIFabricSvcStart"), Some(&Some(3)));
        assert_eq!(parsed.get("GameDVR_Enabled"), Some(&Some(1)));
        assert_eq!(parsed.get("AllowGameDVR"), Some(&None));

        // PowerShell [int] сохраняет старший бит REG_DWORD как знаковый Int32 (-1 == 0xFFFFFFFF).
        let signed_snap = parse_debloat_snapshot("{\"GameDVR_Enabled\": -1}")
            .expect("PowerShell signed Int32 DWORD must parse as u32");
        assert_eq!(signed_snap.get("GameDVR_Enabled"), Some(&Some(u32::MAX)));

        // Значения за пределами 32 бит и нечисловые типы отклоняются.
        assert!(parse_debloat_snapshot("{\"GameDVR_Enabled\": -2147483649}").is_err());
        assert!(parse_debloat_snapshot("{\"GameDVR_Enabled\": 4294967296}").is_err());
        assert!(parse_debloat_snapshot("[1,2,3]").is_err());
        assert!(parse_debloat_snapshot("{not json}").is_err());
        assert!(parse_debloat_snapshot("").is_ok());

        // Round-trip через write_json_no_bom: BOM не появляется, значения сохраняются.
        let dir =
            std::env::temp_dir().join(format!("ugm_debloat_snap_{}", std::process::id()));
        let path = debloat_snapshot_path(&dir);
        assert_eq!(
            path,
            dir.join("Backups").join(DEBLOAT_SNAPSHOT_FILE)
        );

        write_json_no_bom(&path, &parsed).expect("snapshot must be written");
        let bytes = std::fs::read(&path).expect("snapshot file must exist");
        assert!(
            !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "UTF-8 BOM must not be written"
        );

        let reloaded = std::fs::read_to_string(&path).expect("read snapshot back");
        let round_trip = parse_debloat_snapshot(&reloaded).expect("written snapshot must re-parse");
        assert_eq!(round_trip, parsed);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// План отката: приоритет снимка, фолбэк и фильтры области реестра.
    #[test]
    fn test_compute_restore_plan_filters_and_fallbacks() {
        let value_of = |plan: &[( &'static DebloatTarget, Option<u32>)], id: &str| {
            plan.iter()
                .find(|(t, _)| t.id == id)
                .map(|(_, v)| *v)
        };

        // Без снимка: только default_restore, иначе удаление параметра.
        let plan = compute_restore_plan(None, false, false);
        assert_eq!(plan.len(), DEBLOAT_TARGETS.len());
        assert_eq!(value_of(&plan, "GameDVR_Enabled"), Some(Some(1)));
        assert_eq!(value_of(&plan, "TaskbarDa"), Some(Some(1)));
        assert_eq!(value_of(&plan, "AllowGameDVR"), Some(None));
        assert_eq!(value_of(&plan, "TurnOffWindowsCopilot"), Some(None));
        assert_eq!(
            value_of(&plan, "PreventDeviceMetadataFromNetwork"),
            Some(Some(0))
        );

        // Снимок переопределяет default_restore и задаёт явное значение.
        let mut snapshot: BTreeMap<String, Option<u32>> = BTreeMap::new();
        snapshot.insert("AllowGameDVR".to_string(), Some(1));
        snapshot.insert("TaskbarDa".to_string(), Some(0));
        snapshot.insert("GameDVR_Enabled".to_string(), None);
        let plan = compute_restore_plan(Some(&snapshot), false, false);
        assert_eq!(value_of(&plan, "AllowGameDVR"), Some(Some(1)));
        assert_eq!(value_of(&plan, "TaskbarDa"), Some(Some(0)));
        // Явный null в снимке не отменяет default_restore (строки 4074-4077).
        assert_eq!(value_of(&plan, "GameDVR_Enabled"), Some(Some(1)));

        // user_only исключает все HKLM-цели.
        let plan = compute_restore_plan(None, true, false);
        assert_eq!(plan.iter().filter(|(t, _)| t.scope == RegScope::Hklm).count(), 0);
        assert!(plan.iter().any(|(t, _)| t.scope == RegScope::Hkcu));
        assert_eq!(
            plan.len(),
            DEBLOAT_TARGETS
                .iter()
                .filter(|t| t.scope == RegScope::Hkcu)
                .count()
        );

        // is_system исключает все HKCU-цели.
        let plan = compute_restore_plan(None, false, true);
        assert_eq!(plan.iter().filter(|(t, _)| t.scope == RegScope::Hkcu).count(), 0);
        assert!(plan.iter().any(|(t, _)| t.scope == RegScope::Hklm));
        assert_eq!(
            plan.len(),
            DEBLOAT_TARGETS
                .iter()
                .filter(|t| t.scope == RegScope::Hklm)
                .count()
        );
    }

    /// Scoped user_only=true со снимком: сохраняются только HKCU-цели, HKLM и SYSTEM+user_only отсекаются.
    #[test]
    fn test_compute_restore_plan_user_only_keeps_strictly_hkcu() {
        let mut snapshot: BTreeMap<String, Option<u32>> = BTreeMap::new();
        snapshot.insert("GameDVR_Enabled".to_string(), Some(0));
        snapshot.insert("AppCaptureEnabled".to_string(), Some(1));
        snapshot.insert("AllowGameDVR".to_string(), Some(1));
        snapshot.insert("PresenceWriterActivation".to_string(), Some(1));
        snapshot.insert(WSAI_SNAPSHOT_KEY.to_string(), Some(3));

        let user_plan = compute_restore_plan(Some(&snapshot), true, false);
        assert!(!user_plan.is_empty());
        assert!(user_plan.iter().all(|(t, _)| t.scope == RegScope::Hkcu));
        assert_eq!(
            user_plan.iter().filter(|(t, _)| t.scope == RegScope::Hklm).count(),
            0
        );
        assert_eq!(
            user_plan.len(),
            DEBLOAT_TARGETS
                .iter()
                .filter(|t| t.scope == RegScope::Hkcu)
                .count()
        );
        let game_dvr_val = user_plan
            .iter()
            .find(|(t, _)| t.id == "GameDVR_Enabled")
            .map(|(_, v)| *v);
        assert_eq!(game_dvr_val, Some(Some(0)));

        // Одновременно user_only=true и is_system=true даёт пустой план.
        assert!(compute_restore_plan(Some(&snapshot), true, true).is_empty());
    }

    /// Разрешение на отключение службы читается из локальных JSON-конфигов.
    #[test]
    fn test_service_allowed_to_disable_reads_config_files() {
        let dir =
            std::env::temp_dir().join(format!("ugm_debloat_svc_{}", std::process::id()));
        let config = dir.join("Config");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&config).expect("config dir must be created");

        // Файлов нет — отключать нельзя.
        assert!(!service_allowed_to_disable(&dir, WSAI_SERVICE_NAME));

        std::fs::write(
            config.join("services_blacklist.json"),
            format!(
                "{{\"TargetServices\": [{{\"Name\": \"{}\", \"Reason\": \"test\"}}]}}",
                WSAI_SERVICE_NAME
            ),
        )
        .expect("blacklist must be written");
        assert!(service_allowed_to_disable(&dir, WSAI_SERVICE_NAME));

        // Присутствие в ProtectedServices блокирует отключение.
        std::fs::write(
            config.join("services_whitelist.json"),
            "\u{feff}{\"ProtectedServices\": [\"wsaifabricsvc\"]}",
        )
        .expect("whitelist must be written");
        assert!(!service_allowed_to_disable(&dir, WSAI_SERVICE_NAME));

        // Повреждённый JSON трактуется как пустой список.
        std::fs::write(config.join("services_whitelist.json"), "{broken")
            .expect("broken whitelist must be written");
        assert!(service_allowed_to_disable(&dir, WSAI_SERVICE_NAME));

        // Неприкосновенная системная служба всегда запрещена, даже если добавлена в blacklist.
        std::fs::write(
            config.join("services_blacklist.json"),
            "{\"TargetServices\": [{\"Name\": \"RpcSs\", \"Reason\": \"test\"}]}",
        )
        .expect("blacklist must be written");
        assert!(!service_allowed_to_disable(&dir, "RpcSs"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    struct MockDebloatOps {
        fail_hklm: bool,
        wsai_installed: bool,
        wsai_outcome: Result<WsaiServiceOutcome, i32>,
        written: std::sync::Mutex<Vec<(RegScope, &'static str, u32)>>,
        deleted: std::sync::Mutex<Vec<(RegScope, &'static str)>>,
        audit_restored: std::sync::atomic::AtomicBool,
    }

    impl MockDebloatOps {
        fn new() -> Self {
            Self {
                fail_hklm: false,
                wsai_installed: false,
                wsai_outcome: Ok(WsaiServiceOutcome::NotInstalled),
                written: std::sync::Mutex::new(Vec::new()),
                deleted: std::sync::Mutex::new(Vec::new()),
                audit_restored: std::sync::atomic::AtomicBool::new(false),
            }
        }
    }

    impl DebloatRestoreOps for MockDebloatOps {
        fn write_reg_dword(
            &self,
            scope: RegScope,
            _subkey: &str,
            name: &str,
            val: u32,
        ) -> Result<(), i32> {
            if self.fail_hklm && scope == RegScope::Hklm {
                return Err(5);
            }
            let static_name = DEBLOAT_TARGETS
                .iter()
                .find(|t| t.value_name == name)
                .map(|t| t.value_name)
                .unwrap_or("unknown");
            self.written.lock().unwrap().push((scope, static_name, val));
            Ok(())
        }

        fn delete_reg_value(&self, scope: RegScope, _subkey: &str, name: &str) -> Result<(), i32> {
            if self.fail_hklm && scope == RegScope::Hklm {
                return Err(5);
            }
            let static_name = match name {
                EDGE_STARTUP_BOOST_VALUE => EDGE_STARTUP_BOOST_VALUE,
                EDGE_BACKGROUND_MODE_VALUE => EDGE_BACKGROUND_MODE_VALUE,
                other => DEBLOAT_TARGETS
                    .iter()
                    .find(|t| t.value_name == other)
                    .map(|t| t.value_name)
                    .unwrap_or("unknown"),
            };
            self.deleted.lock().unwrap().push((scope, static_name));
            Ok(())
        }

        fn service_is_installed(&self, _service_name: &str) -> bool {
            self.wsai_installed
        }

        fn set_service_start_type(
            &self,
            _service_name: &str,
            _start_type: u32,
        ) -> Result<WsaiServiceOutcome, i32> {
            self.wsai_outcome
        }

        fn restore_logon_audit(&self) {
            self.audit_restored
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn test_converged_debloat_snapshot_preservation_and_deletion_temp_dir() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_debloat_converged_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let snap_path = debloat_snapshot_path(&dir);

        let mut snapshot: BTreeMap<String, Option<u32>> = BTreeMap::new();
        snapshot.insert("GameDVR_Enabled".to_string(), Some(1));
        snapshot.insert("AllowGameDVR".to_string(), Some(1));
        write_json_no_bom(&snap_path, &snapshot).expect("write test snapshot");

        // 1. user_only / pending system (allow_delete_snapshot = false) MUST preserve snapshot.
        let mock_user = MockDebloatOps::new();
        let res_user = restore_windows11_debloat_converged_inner(
            &dir,
            false,
            true,
            false,
            false,
            AppLanguage::En,
            &mock_user,
        )
        .expect("user-only restore succeeds");
        assert!(res_user.success);
        assert!(
            snap_path.exists(),
            "debloat_snapshot.json must be preserved when system restore is pending"
        );
        assert!(mock_user
            .written
            .lock()
            .unwrap()
            .iter()
            .all(|(s, _, _)| *s == RegScope::Hkcu));
        assert!(!mock_user
            .audit_restored
            .load(std::sync::atomic::Ordering::SeqCst));

        // 2. System-only with pending user (allow_delete_snapshot = false) MUST preserve snapshot & skip HKCU.
        let mock_sys_pending = MockDebloatOps::new();
        let res_sys_pending = restore_windows11_debloat_converged_inner(
            &dir,
            true,
            false,
            false,
            false,
            AppLanguage::En,
            &mock_sys_pending,
        )
        .expect("system-only restore succeeds");
        assert!(res_sys_pending.success);
        assert!(
            snap_path.exists(),
            "debloat_snapshot.json must be preserved while user restore is pending"
        );
        assert!(mock_sys_pending
            .written
            .lock()
            .unwrap()
            .iter()
            .all(|(s, _, _)| *s == RegScope::Hklm));

        // 3. failed > 0 even when allow_delete_snapshot = true MUST preserve snapshot.
        let mut mock_fail = MockDebloatOps::new();
        mock_fail.fail_hklm = true;
        let res_fail = restore_windows11_debloat_converged_inner(
            &dir,
            true,
            true,
            true,
            false,
            AppLanguage::En,
            &mock_fail,
        )
        .expect("failing restore returns Ok(ActionResult)");
        assert!(!res_fail.success);
        assert!(
            snap_path.exists(),
            "debloat_snapshot.json must be preserved when failed > 0"
        );

        // 4. SYSTEM account with allow_delete_snapshot = true MUST preserve snapshot.
        let mock_system_acct = MockDebloatOps::new();
        let res_sys_acct = restore_windows11_debloat_converged_inner(
            &dir,
            true,
            true,
            true,
            true,
            AppLanguage::En,
            &mock_system_acct,
        )
        .expect("SYSTEM restore succeeds");
        assert!(res_sys_acct.success);
        assert!(
            snap_path.exists(),
            "debloat_snapshot.json must be preserved under SYSTEM account"
        );

        // 5. Converged Restored (allow_delete_snapshot = true, !is_system, failed == 0) MUST delete snapshot.
        let mock_done = MockDebloatOps::new();
        let res_done = restore_windows11_debloat_converged_inner(
            &dir,
            true,
            true,
            true,
            false,
            AppLanguage::En,
            &mock_done,
        )
        .expect("converged restore succeeds");
        assert!(res_done.success);
        assert!(
            !snap_path.exists(),
            "debloat_snapshot.json must be deleted once converged to Restored with failed == 0"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_wsai_service_outcome_and_honest_logs() {
        assert_eq!(
            wsai_outcome_from_win32_open_error(Some(1060)),
            Ok(WsaiServiceOutcome::NotInstalled)
        );
        assert_eq!(wsai_outcome_from_win32_open_error(Some(5)), Err(5));

        for lang in [AppLanguage::En, AppLanguage::Ru] {
            let ((lvl_apply, msg_apply), failed_apply) =
                wsai_apply_log_entry(Ok(WsaiServiceOutcome::NotInstalled), lang);
            assert_eq!(lvl_apply, "info");
            assert!(!failed_apply);
            assert!(!msg_apply.contains("Disabled"));
            assert!(!msg_apply.contains("остановлена"));

            let ((lvl_restore, msg_restore), failed_restore) =
                wsai_restore_log_entry(Ok(WsaiServiceOutcome::NotInstalled), true, lang);
            assert_eq!(lvl_restore, "info");
            assert!(!failed_restore);
            assert!(!msg_restore.contains("restored from snapshot"));
            assert!(!msg_restore.contains("восстановлен из снимка"));

            let ((lvl_chg, msg_chg), failed_chg) =
                wsai_restore_log_entry(Ok(WsaiServiceOutcome::Changed), true, lang);
            assert_eq!(lvl_chg, "info");
            assert!(!failed_chg);
            assert!(
                msg_chg.contains("restored from snapshot")
                    || msg_chg.contains("восстановлен из снимка")
            );

            let ((lvl_err, _), failed_err) = wsai_apply_log_entry(Err(5), lang);
            assert_eq!(lvl_err, "warn");
            assert!(failed_err);
        }
    }
}