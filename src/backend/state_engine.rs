//! Оркестратор нативного состояния игрового режима.
//!
//! Управляет жизненным циклом `active_state.json`: снимки служб, автозагрузки,
//! сетевых параметров, ядра/GPU и реестра выполняются до применения твиков,
//! а восстановление идёт в обратном порядке с учётом `RestoreScope`.

use std::path::Path;

use crate::backend::debloat::{apply_windows11_debloat_native, restore_windows11_debloat_native};
use crate::backend::kernel_power_gpu::{
    apply_kernel_power_gpu_gaming_native, restore_kernel_power_gpu_native,
    snapshot_kernel_power_gpu_native, KernelPowerGpuBundle,
};
use crate::backend::net_stack::{
    apply_network_gaming_optimizations_native, restore_network_gaming_state_native,
    snapshot_network_gaming_state_native, NetAdapterMsiEntry, NetworkAdapterPropsEntry,
    TcpInterfaceLatencyEntry, TcpStackSnapshot,
};
use crate::backend::registry_tweaks::{
    apply_extended_gaming_optimizations_native, probe_extended_targets_context_native,
    restore_registry_snapshot_native, snapshot_registry_targets_native,
    build_extended_gaming_targets, GpuVendorKind, RegistrySnapshotEntry,
};
use crate::backend::repairs::repair_core_services_native;
use crate::backend::scm_manager::{
    disable_gaming_services_batch_native, restore_services_from_snapshot_native,
    snapshot_blacklist_services_native, ServiceSnapshotEntry,
};
use crate::backend::startup_quarantine::{
    restore_startup_state_native, snapshot_startup_state_native,
    suppress_startup_for_gaming_native, AppModelStartupTaskEntry, RestoreScope,
    StartupRegistryEntry, StartupShortcutEntry,
};
use crate::backend::types::{write_json_no_bom, ActionResult};
use crate::themes::AppLanguage;

/// Полный снимок состояния для `Backups\active_state.json` (совместим со схемой PowerShell).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct ActiveStateSnapshot {
    #[serde(rename = "State", default)]
    pub state: String,
    #[serde(rename = "GamingBootId", default)]
    pub gaming_boot_id: Option<String>,
    #[serde(rename = "GamingBootTime", default)]
    pub gaming_boot_time: Option<String>,
    #[serde(rename = "BootRunCount", default)]
    pub boot_run_count: u32,
    #[serde(rename = "SessionLogonHandled", default)]
    pub session_logon_handled: bool,
    #[serde(rename = "UserSessionHandled", default)]
    pub user_session_handled: bool,
    #[serde(rename = "SystemSessionHandled", default)]
    pub system_session_handled: bool,
    #[serde(rename = "SystemRestored", default)]
    pub system_restored: bool,
    #[serde(rename = "UserRestored", default)]
    pub user_restored: bool,
    #[serde(rename = "LastBootError", default)]
    pub last_boot_error: Option<String>,
    #[serde(rename = "Services", default)]
    pub services: Vec<ServiceSnapshotEntry>,
    #[serde(rename = "StartupItems", default)]
    pub startup_items: Vec<StartupRegistryEntry>,
    #[serde(rename = "StartupShortcuts", default)]
    pub startup_shortcuts: Vec<StartupShortcutEntry>,
    #[serde(rename = "AppModelStartupTasks", default)]
    pub app_model_startup_tasks: Vec<AppModelStartupTaskEntry>,
    #[serde(rename = "NetworkLatencyConfig", default)]
    pub network_latency_config: Vec<TcpInterfaceLatencyEntry>,
    #[serde(rename = "NetworkAdapterProperties", default)]
    pub network_adapter_properties: Vec<NetworkAdapterPropsEntry>,
    #[serde(rename = "NetAdapterMsiConfig", default)]
    pub net_adapter_msi_config: Vec<NetAdapterMsiEntry>,
    #[serde(rename = "TcpStackConfig", default)]
    pub tcp_stack_config: Option<TcpStackSnapshot>,
    #[serde(rename = "ExtendedRegistryConfig", default)]
    pub extended_registry_config: Vec<RegistrySnapshotEntry>,
    // Legacy-файлы PowerShell не содержат этого вложенного блока: `default`
    // сохраняет обратную совместимость парсинга.
    #[serde(rename = "KernelPowerGpu", default)]
    pub kernel_power_gpu: Option<KernelPowerGpuBundle>,
}

fn active_state_path(root: &Path) -> std::path::PathBuf {
    root.join("Backups").join("active_state.json")
}

/// Загрузка `active_state.json` (допускается BOM от PowerShell-скриптов).
pub fn load_active_state(root: &Path) -> Option<ActiveStateSnapshot> {
    let path = active_state_path(root);
    let raw = std::fs::read_to_string(&path).ok()?;
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    serde_json::from_str(cleaned).ok()
}

/// Сохранение `active_state.json` без BOM.
pub fn save_active_state(root: &Path, state: &ActiveStateSnapshot) -> Result<(), String> {
    let path = active_state_path(root);
    write_json_no_bom(&path, state)
}

/// Текущий процесс работает от `NT AUTHORITY\SYSTEM` (зеркало `debloat.rs`).
#[cfg(target_os = "windows")]
fn is_running_as_system() -> bool {
    std::env::var_os("USERDOMAIN").is_some()
        && std::env::var("USERNAME")
            .map(|u| u.eq_ignore_ascii_case("SYSTEM"))
            .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
fn is_running_as_system() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
mod runonce_ffi {
    pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub const KEY_SET_VALUE: u32 = 0x0002;
    pub const KEY_WOW64_64KEY: u32 = 0x0100;
    pub const REG_SZ: u32 = 1;

    extern "system" {
        pub fn RegCreateKeyExW(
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
        pub fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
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
        pub fn RegCloseKey(hKey: usize) -> i32;
    }
}

/// Армирование watchdog-восстановления через `HKLM\...\RunOnce` (один раз после перезагрузки).
#[cfg(target_os = "windows")]
fn write_runonce_restore_watchdog(command_line: &str) -> Result<(), String> {
    use runonce_ffi::*;
    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\RunOnce");
    let name = to_wide("*UltraGamingModeRestore");
    let mut hkey: usize = 0;
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(format!("RegCreateKeyExW failed (0x{status:08X})"));
    }
    let value = to_wide(command_line);
    let bytes: Vec<u8> = value.iter().flat_map(|u| u.to_le_bytes()).collect();
    let rc = unsafe {
        RegSetValueExW(hkey, name.as_ptr(), 0, REG_SZ, bytes.as_ptr(), bytes.len() as u32)
    };
    unsafe { RegCloseKey(hkey) };
    if rc != 0 {
        return Err(format!("RegSetValueExW failed (0x{rc:08X})"));
    }
    Ok(())
}

/// Удаление watchdog-значения `*UltraGamingModeRestore` из `RunOnce`.
#[cfg(target_os = "windows")]
fn clear_runonce_restore_watchdog() {
    use runonce_ffi::*;
    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\RunOnce");
    let name = to_wide("*UltraGamingModeRestore");
    let mut hkey: usize = 0;
    // `ulOptions` всегда 0; `KEY_WOW64_64KEY` передаётся внутри `samDesired`.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status == 0 {
        unsafe { RegDeleteValueW(hkey, name.as_ptr()) };
        unsafe { RegCloseKey(hkey) };
    }
}

fn tr(lang: AppLanguage, ru: &str, en: &str) -> String {
    match lang {
        AppLanguage::En => en.to_string(),
        _ => ru.to_string(),
    }
}

/// Включение игрового режима: снимки -> `active_state.json` -> применение твиков -> RunOnce watchdog.
pub fn enable_gaming_mode_native(
    root: &Path,
    gpu_vendor: GpuVendorKind,
    low_ram: bool,
    blacklist_svcs: &[String],
    whitelist_svcs: &[String],
    blacklist_procs: &[String],
    protected_procs: &[String],
    input_queue_size: u32,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let is_system = is_running_as_system();
    let mut log_entries: Vec<(String, String)> = Vec::new();

    // 1) Снимки текущего состояния (до любых изменений).
    let services = snapshot_blacklist_services_native(blacklist_svcs, whitelist_svcs);
    let (startup_items, startup_shortcuts, app_model_startup_tasks) =
        snapshot_startup_state_native(root, is_system);
    let (tcp_snapshot, nic_props, nic_msi) = snapshot_network_gaming_state_native();
    let network_latency_config = tcp_snapshot.interfaces.clone();
    let kernel_snap = snapshot_kernel_power_gpu_native();
    let ctx = probe_extended_targets_context_native(gpu_vendor, low_ram, whitelist_svcs);
    let targets = build_extended_gaming_targets(&ctx);
    let extended_registry_config = snapshot_registry_targets_native(&targets, is_system);

    // 2) Сохранение снимка в `active_state.json`.
    let state = ActiveStateSnapshot {
        state: "Armed".to_string(),
        services,
        startup_items,
        startup_shortcuts,
        app_model_startup_tasks,
        network_latency_config,
        network_adapter_properties: nic_props,
        net_adapter_msi_config: nic_msi,
        tcp_stack_config: Some(tcp_snapshot),
        extended_registry_config,
        kernel_power_gpu: Some(kernel_snap),
        ..Default::default()
    };
    save_active_state(root, &state)?;
    log_entries.push(("success".to_string(), tr(
        lang,
        "Снимок состояния сохранён в Backups\\active_state.json",
        "State snapshot saved to Backups\\active_state.json",
    )));

    // 3) Применение твиков.
    let (disabled, skipped) = disable_gaming_services_batch_native(blacklist_svcs, whitelist_svcs);
    log_entries.push(("info".to_string(), tr(
        lang,
        &format!("Службы: отключено {disabled}, пропущено {skipped}"),
        &format!("Services: disabled {disabled}, skipped {skipped}"),
    )));

    let (removed, quarantined, uwp_disabled) =
        suppress_startup_for_gaming_native(root, blacklist_procs, protected_procs, is_system);
    log_entries.push(("info".to_string(), tr(
        lang,
        &format!("Автозагрузка: удалено {removed}, в карантине {quarantined}, отключено UWP {uwp_disabled}"),
        &format!("Startup: removed {removed}, quarantined {quarantined}, UWP disabled {uwp_disabled}"),
    )));

    let _msi_applied = apply_network_gaming_optimizations_native();
    log_entries.push(("info".to_string(), tr(
        lang,
        "Сетевые игровые оптимизации применены",
        "Network gaming optimizations applied",
    )));

    if let Some(bundle) = state.kernel_power_gpu.as_ref() {
        apply_kernel_power_gpu_gaming_native(gpu_vendor, low_ram, input_queue_size, bundle);
    }
    log_entries.push(("info".to_string(), tr(
        lang,
        "Оптимизации ядра/GPU применены",
        "Kernel/GPU optimizations applied",
    )));

    let reg_applied = apply_extended_gaming_optimizations_native(&targets, is_system);
    log_entries.push(("info".to_string(), tr(
        lang,
        &format!("Применено параметров реестра: {reg_applied}"),
        &format!("Registry parameters applied: {reg_applied}"),
    )));

    let mut success = true;
    match apply_windows11_debloat_native(root, lang) {
        Ok(r) => {
            if !r.success {
                success = false;
            }
            log_entries.extend(r.log_entries);
        }
        Err(e) => {
            success = false;
            log_entries.push(("error".to_string(), e));
        }
    }

    // 4) Watchdog-восстановление при следующей загрузке.
    #[cfg(target_os = "windows")]
    {
        let command = std::env::current_exe()
            .ok()
            .map(|p| format!("\"{}\" --boot-gaming", p.display()))
            .unwrap_or_else(|| "\"UltraGamingMode\" --boot-gaming".to_string());
        match write_runonce_restore_watchdog(&command) {
            Ok(()) => log_entries.push(("info".to_string(), tr(
                lang,
                "Watchdog restore armed (RunOnce)",
                "Watchdog-восстановление активировано (RunOnce)",
            ))),
            Err(e) => log_entries.push(("warn".to_string(), tr(
                lang,
                &format!("Не удалось активировать watchdog: {e}"),
                &format!("Failed to arm watchdog restore: {e}"),
            ))),
        }
    }

    Ok(ActionResult {
        success,
        message: if success {
            tr(
                lang,
                "Gaming mode armed. Reboot PC to enter the clean gaming session.",
                "Игровой режим подготовлен. Перезагрузите ПК для входа в чистую игровую сессию.",
            )
        } else {
            tr(
                lang,
                "Gaming mode armed with errors (see log)",
                "Игровой режим подготовлен с ошибками (см. журнал)",
            )
        },
        log_entries,
    })
}

/// Переход из `Armed` в `GameMode_Active` на первой перезагрузке (`--boot-gaming`)
/// и постановка одноразового отката `--watchdog-restore` на следующую перезагрузку.
pub fn activate_boot_gaming_native(root: &Path, lang: AppLanguage) -> Result<ActionResult, String> {
    let mut state = load_active_state(root).ok_or_else(|| {
        tr(
            lang,
            "active_state.json not found.",
            "Файл active_state.json не найден.",
        )
    })?;
    if state.state != "Armed" {
        return Ok(ActionResult {
            success: true,
            message: tr(
                lang,
                "Boot gaming transition skipped (not armed).",
                "Переход в игровой режим пропущен (режим не в ожидании).",
            ),
            log_entries: Vec::new(),
        });
    }
    state.state = "GameMode_Active".to_string();
    state.boot_run_count = state.boot_run_count.saturating_add(1);
    save_active_state(root, &state)?;

    #[cfg(target_os = "windows")]
    {
        let command = std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(|s| format!("\"{s}\" --watchdog-restore")))
            .unwrap_or_else(|| "\"UltraGamingMode\" --watchdog-restore".to_string());
        let _ = write_runonce_restore_watchdog(&command);
    }

    Ok(ActionResult {
        success: true,
        message: tr(
            lang,
            "Gaming session active. Next reboot will restore normal mode.",
            "Игровая сессия активна. Следующая перезагрузка вернёт штатный режим.",
        ),
        log_entries: Vec::new(),
    })
}

/// Восстановление игрового режима с учётом `RestoreScope` и обновлением `active_state.json`.
pub fn restore_gaming_mode_native(
    root: &Path,
    scope: RestoreScope,
    gpu_vendor: GpuVendorKind,
    whitelist_svcs: &[String],
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let is_system = is_running_as_system();
    let mut log_entries: Vec<(String, String)> = Vec::new();
    let mut success = true;

    // Снимок может отсутствовать (legacy/первый запуск) — базовое восстановление всё равно выполняется.
    let snapshot = load_active_state(root);
    if snapshot.is_none() {
        log_entries.push(("warn".to_string(), tr(
            lang,
            "active_state.json не найден или повреждён — выполняется базовое восстановление",
            "active_state.json missing or corrupt — running baseline restore only",
        )));
    }

    let system_scope = !matches!(scope, RestoreScope::User);

    if let Some(snap) = snapshot.as_ref() {
        // 1) Службы (кроме пользовательской области).
        if system_scope {
            let (restored, failed) =
                restore_services_from_snapshot_native(&snap.services, whitelist_svcs);
            log_entries.push(("info".to_string(), tr(
                lang,
                &format!("Службы восстановлены: {restored}, ошибок: {failed}"),
                &format!("Services restored: {restored}, failed: {failed}"),
            )));
        }

        // 2) Автозагрузка (всегда).
        let (run_restored, shortcuts_restored, uwp_restored) = restore_startup_state_native(
            root,
            &snap.startup_items,
            &snap.startup_shortcuts,
            &snap.app_model_startup_tasks,
            scope,
            is_system,
        );
        log_entries.push(("info".to_string(), tr(
            lang,
            &format!("Автозагрузка: Run {run_restored}, ярлыков {shortcuts_restored}, UWP {uwp_restored}"),
            &format!("Startup: Run {run_restored}, shortcuts {shortcuts_restored}, UWP {uwp_restored}"),
        )));

        // 3) Сеть (кроме пользовательской области).
        if system_scope {
            restore_network_gaming_state_native(
                snap.tcp_stack_config.as_ref(),
                &snap.network_latency_config,
                &snap.network_adapter_properties,
                &snap.net_adapter_msi_config,
            );
            log_entries.push(("info".to_string(), tr(
                lang,
                "Сетевые параметры восстановлены",
                "Network settings restored",
            )));
        }

        // 4) Ядро/GPU (кроме пользовательской области).
        if system_scope {
            if let Some(bundle) = snap.kernel_power_gpu.as_ref() {
                restore_kernel_power_gpu_native(gpu_vendor, bundle);
            }
            log_entries.push(("info".to_string(), tr(
                lang,
                "Параметры ядра/GPU восстановлены",
                "Kernel/GPU settings restored",
            )));
        }

        // 5) Реестр.
        let reg_restored =
            restore_registry_snapshot_native(&snap.extended_registry_config, None, is_system);
        log_entries.push(("info".to_string(), tr(
            lang,
            &format!("Восстановлено параметров реестра: {reg_restored}"),
            &format!("Registry values restored: {reg_restored}"),
        )));
    }

    // 6) Ремонт служб + откат дебloat (кроме пользовательской области).
    if system_scope {
        match repair_core_services_native(lang) {
            Ok(r) => {
                if !r.success {
                    success = false;
                }
                log_entries.extend(r.log_entries);
            }
            Err(e) => {
                success = false;
                log_entries.push(("error".to_string(), e));
            }
        }
        match restore_windows11_debloat_native(root, lang) {
            Ok(r) => {
                if !r.success {
                    success = false;
                }
                log_entries.extend(r.log_entries);
            }
            Err(e) => {
                success = false;
                log_entries.push(("error".to_string(), e));
            }
        }
    }

    // 7) Обновление `active_state.json` и снятие watchdog при полном восстановлении.
    let mut updated = snapshot.unwrap_or_default();
    updated.state = match scope {
        RestoreScope::All => "Restored".to_string(),
        RestoreScope::System => "Restoring_SystemDone".to_string(),
        RestoreScope::User => "Restoring_UserDone".to_string(),
    };
    match scope {
        RestoreScope::All => {
            updated.system_restored = true;
            updated.user_restored = true;
        }
        RestoreScope::System => updated.system_restored = true,
        RestoreScope::User => updated.user_restored = true,
    }
    match save_active_state(root, &updated) {
        Ok(()) => log_entries.push(("success".to_string(), tr(
            lang,
            &format!("Состояние обновлено: {}", updated.state),
            &format!("State updated: {}", updated.state),
        ))),
        Err(e) => {
            success = false;
            log_entries.push(("error".to_string(), format!("active_state.json: {e}")));
        }
    }
    if updated.state == "Restored" {
        #[cfg(target_os = "windows")]
        clear_runonce_restore_watchdog();
        log_entries.push(("info".to_string(), tr(
            lang,
            "Watchdog-восстановление снято",
            "Watchdog restore disarmed",
        )));
    }

    Ok(ActionResult {
        success,
        message: if success {
            tr(
                lang,
                "Игровой режим отключён, состояние восстановлено",
                "Gaming mode disabled, state restored",
            )
        } else {
            tr(
                lang,
                "Восстановление завершено с ошибками (см. журнал)",
                "Restore completed with errors (see log)",
            )
        },
        log_entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Legacy-файл PowerShell `active_state.json` (с BOM и без `KernelPowerGpu`)
    /// должен успешно разбираться: отсутствующий вложенный блок получает `None`
    /// благодаря `#[serde(default)]`.
    #[test]
    fn test_active_state_legacy_powershell_json_compat() {
        let legacy = "\u{feff}{\n  \"State\": \"Gaming\",\n  \"GamingBootId\": \"boot-123\",\n  \"GamingBootTime\": \"2026-01-01T00:00:00\",\n  \"BootRunCount\": 2,\n  \"SessionLogonHandled\": true,\n  \"UserSessionHandled\": false,\n  \"SystemSessionHandled\": false,\n  \"SystemRestored\": false,\n  \"UserRestored\": false,\n  \"LastBootError\": null,\n  \"Services\": [],\n  \"StartupItems\": [],\n  \"StartupShortcuts\": [],\n  \"AppModelStartupTasks\": [],\n  \"NetworkLatencyConfig\": [],\n  \"NetworkAdapterProperties\": [],\n  \"NetAdapterMsiConfig\": [],\n  \"TcpStackConfig\": null,\n  \"ExtendedRegistryConfig\": []\n}";
        let cleaned = legacy.strip_prefix('\u{feff}').unwrap();
        let parsed: ActiveStateSnapshot =
            serde_json::from_str(cleaned).expect("legacy PowerShell JSON must parse");
        assert_eq!(parsed.state, "Gaming");
        assert_eq!(parsed.gaming_boot_id.as_deref(), Some("boot-123"));
        assert_eq!(parsed.boot_run_count, 2);
        assert!(parsed.session_logon_handled);
        assert!(parsed.tcp_stack_config.is_none());
        // Ключевой момент обратной совместимости: блока `KernelPowerGpu` в JSON нет.
        assert!(parsed.kernel_power_gpu.is_none());
    }

    /// Round-trip save/load во временном каталоге: файл пишется без BOM, значения сохранены.
    #[test]
    fn test_save_and_load_active_state_temp_dir() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir must be created");

        let state = ActiveStateSnapshot {
            state: "Gaming".to_string(),
            gaming_boot_id: Some("boot-42".to_string()),
            boot_run_count: 7,
            session_logon_handled: true,
            user_restored: true,
            last_boot_error: Some("none".to_string()),
            ..Default::default()
        };

        save_active_state(&dir, &state).expect("save must succeed");

        let path = dir.join("Backups").join("active_state.json");
        let bytes = std::fs::read(&path).expect("file must exist");
        assert!(
            !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "BOM must not be written"
        );

        let loaded = load_active_state(&dir).expect("load must succeed");
        assert_eq!(loaded.state, state.state);
        assert_eq!(loaded.gaming_boot_id, state.gaming_boot_id);
        assert_eq!(loaded.boot_run_count, state.boot_run_count);
        assert!(loaded.session_logon_handled);
        assert!(loaded.user_restored);
        assert_eq!(loaded.last_boot_error.as_deref(), Some("none"));
        assert!(loaded.kernel_power_gpu.is_none());
        assert!(loaded.services.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}


