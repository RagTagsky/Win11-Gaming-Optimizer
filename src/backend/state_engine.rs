//! Оркестратор нативного состояния игрового режима.
//!
//! Управляет жизненным циклом `active_state.json`: снимки служб, автозагрузки,
//! сетевых параметров, ядра/GPU и реестра выполняются до применения твиков,
//! а восстановление идёт в обратном порядке с учётом `RestoreScope` и
//! двухшагового повышенного `UltraGamingMode_Watchdog` в Планировщике задач.

use std::path::Path;

use crate::backend::amd_adlx::{
    apply_amd_adlx_gaming_native, reassert_amd_adlx_gaming_native, restore_amd_adlx_native,
    snapshot_amd_adlx_native, AmdAdlxSnapshot,
};
use crate::backend::autostart::{register_watchdog_task_sync, unregister_watchdog_tasks_sync};
use crate::backend::config::current_local_iso8601;
use crate::backend::debloat::{
    apply_windows11_debloat_native, debloat_snapshot_path,
    restore_windows11_debloat_converged_native,
};
use crate::backend::gpu_preferences::{
    apply_gpu_preferences_gaming_native, restore_gpu_preferences_native,
    snapshot_gpu_preferences_native, GpuPreferenceSnapshotEntry,
};
use crate::backend::irq_affinity::{
    apply_irq_affinity_with_baseline_native, restore_irq_affinity_native,
    snapshot_irq_affinity_native, IrqAffinitySnapshotEntry,
};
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
    apply_extended_gaming_optimizations_native, build_extended_gaming_targets,
    probe_extended_targets_context_native, restore_registry_snapshot_native,
    snapshot_registry_targets_native, GpuVendorKind, RegistrySnapshotEntry,
};
use crate::backend::repairs::repair_core_services_scoped_native;
use crate::backend::scm_manager::{
    disable_gaming_services_batch_native, restore_services_from_snapshot_native,
    snapshot_blacklist_services_native, ServiceSnapshotEntry,
};
use crate::backend::startup_quarantine::{
    restore_startup_state_native, snapshot_startup_state_native,
    suppress_startup_for_gaming_native, AppModelStartupTaskEntry, RestoreScope,
    StartupRegistryEntry, StartupShortcutEntry,
};
use crate::backend::storage_input::{
    apply_storage_input_with_baseline_native, restore_storage_input_native,
    snapshot_storage_input_native, StorageInputApplyOptions, StorageInputSnapshot,
};
use crate::backend::types::{tr, write_json_no_bom, ActionResult};
use crate::themes::AppLanguage;

/// Полный снимок состояния для `Backups\active_state.json`
/// (совместим и с плоской схемой `v4.3.x`, и с вложенным `KernelPowerGpu` из `v5.0.0–5.0.2`).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct ActiveStateSnapshot {
    #[serde(rename = "State", default)]
    pub state: String,
    #[serde(rename = "Timestamp", default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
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
    #[serde(flatten, default)]
    pub kernel_power_gpu_flat: KernelPowerGpuBundle,
    #[serde(
        rename = "KernelPowerGpu",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub kernel_power_gpu: Option<KernelPowerGpuBundle>,
    #[serde(rename = "IrqAffinityConfig", default)]
    pub irq_affinity_config: Vec<IrqAffinitySnapshotEntry>,
    #[serde(rename = "StorageInputConfig", default)]
    pub storage_input_config: Option<StorageInputSnapshot>,
    #[serde(
        rename = "AmdAdlxConfig",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub amd_adlx_config: Option<AmdAdlxSnapshot>,
    #[serde(
        rename = "GpuPreferencesConfig",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub gpu_preferences_config: Vec<GpuPreferenceSnapshotEntry>,
}

impl ActiveStateSnapshot {
    /// Возвращает снимок ядра/питания/GPU как из вложенного `KernelPowerGpu` (`v5.0.0–5.0.2`),
    /// так и из плоских корневых ключей (`v4.3.x`), либо `None`, если снимок пуст.
    pub fn effective_kernel_power_gpu(&self) -> Option<&KernelPowerGpuBundle> {
        if let Some(ref bundle) = self.kernel_power_gpu {
            Some(bundle)
        } else if self.kernel_power_gpu_flat != KernelPowerGpuBundle::default() {
            Some(&self.kernel_power_gpu_flat)
        } else {
            None
        }
    }
}

/// Проверяет, содержит ли существующий `active_state.json` ещё не откаченный снимок,
/// который нельзя перезаписывать повторным вызовом `Enable` (защита от отравления базового снимка).
pub fn should_preserve_existing_baseline(existing: &ActiveStateSnapshot) -> bool {
    let is_active_or_pending = matches!(
        existing.state.as_str(),
        "Armed"
            | "GameMode_Active"
            | "Gaming"
            | "Restoring_UserDone"
            | "Restoring_SystemDone"
    );
    let has_captured_data = !existing.services.is_empty()
        || !existing.startup_items.is_empty()
        || !existing.startup_shortcuts.is_empty()
        || !existing.app_model_startup_tasks.is_empty()
        || !existing.network_latency_config.is_empty()
        || !existing.network_adapter_properties.is_empty()
        || !existing.net_adapter_msi_config.is_empty()
        || !existing.extended_registry_config.is_empty()
        || existing.tcp_stack_config.is_some()
        || existing.effective_kernel_power_gpu().is_some()
        || !existing.irq_affinity_config.is_empty()
        || existing.storage_input_config.is_some()
        || existing
            .amd_adlx_config
            .as_ref()
            .map(|a| !a.is_empty())
            .unwrap_or(false)
        || !existing.gpu_preferences_config.is_empty();
    is_active_or_pending && has_captured_data
}

fn parse_boot_token_parts(token: &str) -> (Option<u32>, Option<u64>) {
    let mut boot_id = None;
    let mut epoch = None;
    let parts: Vec<&str> = token.trim().split(':').collect();
    let mut i = 0usize;
    while i + 1 < parts.len() {
        match parts[i] {
            "boot" => boot_id = parts[i + 1].parse::<u32>().ok(),
            "epoch" => epoch = parts[i + 1].parse::<u64>().ok(),
            _ => {}
        }
        i += 2;
    }
    (boot_id, epoch)
}

/// Определяет, относится ли `saved_token` к той же самой сессии загрузки ядра Windows, что и `current_token`.
pub fn is_same_boot_session(saved_token: Option<&str>, current_token: &str) -> bool {
    let Some(saved) = saved_token.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if saved == current_token.trim() {
        return true;
    }
    let (s_id, s_ep) = parse_boot_token_parts(saved);
    let (c_id, c_ep) = parse_boot_token_parts(current_token);
    if let (Some(a), Some(b)) = (s_id, c_id) {
        if a != b {
            return false;
        }
        return match (s_ep, c_ep) {
            (Some(ea), Some(eb)) => ea.abs_diff(eb) <= 60,
            _ => true,
        };
    }
    if let (Some(ea), Some(eb)) = (s_ep, c_ep) {
        return ea.abs_diff(eb) <= 30;
    }
    false
}

/// Вычисляет итоговый статус `State` после выполнения частичного или полного восстановления.
pub fn compute_converged_restore_state(
    prev_system_restored: bool,
    prev_user_restored: bool,
    scope: RestoreScope,
) -> (bool, bool, &'static str) {
    let (sys_done, usr_done) = match scope {
        RestoreScope::All => (true, true),
        RestoreScope::System => (true, prev_user_restored),
        RestoreScope::User => (prev_system_restored, true),
    };
    let next_state = if sys_done && usr_done {
        "Restored"
    } else if sys_done {
        "Restoring_SystemDone"
    } else {
        "Restoring_UserDone"
    };
    (sys_done, usr_done, next_state)
}

fn active_state_path(root: &Path) -> std::path::PathBuf {
    root.join("Backups").join("active_state.json")
}

/// Результат проверки файла `Backups\active_state.json`.
#[derive(Clone, Debug)]
pub enum ActiveStateFileStatus {
    Missing,
    Valid(ActiveStateSnapshot),
    Corrupt { raw_bytes: Vec<u8>, reason: String },
}

/// Проверяет `Backups\active_state.json`, различая отсутствие файла (`Missing`),
/// валидный снимок (`Valid`) и повреждённое/нечитаемое содержимое (`Corrupt`).
pub fn inspect_active_state_file(root: &Path) -> ActiveStateFileStatus {
    let path = active_state_path(root);
    let raw_bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ActiveStateFileStatus::Missing;
        }
        Err(e) => {
            return ActiveStateFileStatus::Corrupt {
                raw_bytes: Vec::new(),
                reason: e.to_string(),
            };
        }
    };

    let raw_str = match std::str::from_utf8(&raw_bytes) {
        Ok(s) => s,
        Err(e) => {
            return ActiveStateFileStatus::Corrupt {
                raw_bytes,
                reason: format!("invalid UTF-8: {e}"),
            };
        }
    };
    let cleaned = raw_str.strip_prefix('\u{feff}').unwrap_or(raw_str);
    match serde_json::from_str::<ActiveStateSnapshot>(cleaned) {
        Ok(snap) => ActiveStateFileStatus::Valid(snap),
        Err(e) => ActiveStateFileStatus::Corrupt {
            raw_bytes,
            reason: e.to_string(),
        },
    }
}

/// Сохраняет резервную копию повреждённого `active_state.json` в `Backups\active_state.corrupt.bak`.
fn backup_corrupt_active_state(
    root: &Path,
    raw_bytes: &[u8],
) -> Result<std::path::PathBuf, String> {
    let backup_path = root.join("Backups").join("active_state.corrupt.bak");
    if let Some(parent) = backup_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&backup_path, raw_bytes).map_err(|e| e.to_string())?;
    Ok(backup_path)
}

/// Загрузка `active_state.json` (допускается UTF-8 BOM от старых PowerShell-файлов).
pub fn load_active_state(root: &Path) -> Option<ActiveStateSnapshot> {
    match inspect_active_state_file(root) {
        ActiveStateFileStatus::Valid(snap) => Some(snap),
        ActiveStateFileStatus::Missing | ActiveStateFileStatus::Corrupt { .. } => None,
    }
}

/// Сохранение `active_state.json` строго в UTF-8 без BOM.
pub fn save_active_state(root: &Path, state: &ActiveStateSnapshot) -> Result<(), String> {
    let path = active_state_path(root);
    write_json_no_bom(&path, state)
}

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
fn current_boot_token_platform() -> String {
    crate::backend::win_hw::current_boot_token()
}

#[cfg(not(target_os = "windows"))]
fn current_boot_token_platform() -> String {
    "epoch:0".to_string()
}

#[cfg(target_os = "windows")]
fn terminate_blacklisted_processes_platform(
    blacklist_procs: &[String],
    protected_procs: &[String],
) -> usize {
    crate::backend::win_hw::terminate_blacklisted_processes_win32(blacklist_procs, protected_procs)
}

#[cfg(not(target_os = "windows"))]
fn terminate_blacklisted_processes_platform(
    _blacklist_procs: &[String],
    _protected_procs: &[String],
) -> usize {
    0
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

    #[link(name = "advapi32")]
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

/// Запись резервного `HKLM\...\RunOnce\*UltraGamingModeRestore` (используется как fallback, если Планировщик задач недоступен).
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
    let rc = unsafe {
        RegSetValueExW(
            hkey,
            name.as_ptr(),
            0,
            REG_SZ,
            value.as_ptr().cast::<u8>(),
            (value.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc != 0 {
        return Err(format!("RegSetValueExW failed (0x{rc:08X})"));
    }
    Ok(())
}

/// Удаление значения `*UltraGamingModeRestore` из `HKLM\...\RunOnce`.
#[cfg(target_os = "windows")]
fn clear_runonce_restore_watchdog() {
    use runonce_ffi::*;
    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\RunOnce");
    let name = to_wide("*UltraGamingModeRestore");
    let mut hkey: usize = 0;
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

/// Регистрирует повышенную задачу Планировщика `UltraGamingMode_Watchdog` (`HighestAvailable` при входе в систему);
/// если служба Планировщика отключена/недоступна — откатывается на `HKLM\...\RunOnce`.
fn arm_boot_watchdog(fallback_flag: &str) -> Result<&'static str, String> {
    match register_watchdog_task_sync("--watchdog-boot") {
        Ok(()) => {
            #[cfg(target_os = "windows")]
            clear_runonce_restore_watchdog();
            Ok("TaskScheduler")
        }
        Err(task_err) => {
            #[cfg(target_os = "windows")]
            {
                let command = std::env::current_exe()
                    .ok()
                    .map(|p| format!("\"{}\" {}", p.display(), fallback_flag))
                    .unwrap_or_else(|| format!("\"UltraGamingMode\" {}", fallback_flag));
                write_runonce_restore_watchdog(&command)
                    .map(|()| "RunOnce")
                    .map_err(|ro_err| format!("{task_err} | RunOnce: {ro_err}"))
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = fallback_flag;
                Err(task_err)
            }
        }
    }
}

fn disarm_all_watchdogs() {
    unregister_watchdog_tasks_sync();
    #[cfg(target_os = "windows")]
    clear_runonce_restore_watchdog();
}

fn record_subaction_result(
    log_entries: &mut Vec<(String, String)>,
    success: &mut bool,
    res: ActionResult,
) {
    if !res.success {
        *success = false;
    }
    if res.log_entries.is_empty() {
        if !res.message.is_empty() {
            log_entries.push((
                if res.success { "info" } else { "warn" }.to_string(),
                res.message,
            ));
        }
    } else {
        log_entries.extend(res.log_entries);
    }
}

/// Включение игрового режима: снимок до изменений -> `active_state.json` (`Armed`) ->
/// применение твиков служб, процессов, автозагрузки, сети, ядра/GPU, реестра и Win11 Debloat ->
/// постановка повышенного `UltraGamingMode_Watchdog`.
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
    enable_gaming_mode_with_options_native(
        root,
        gpu_vendor,
        low_ram,
        blacklist_svcs,
        whitelist_svcs,
        blacklist_procs,
        protected_procs,
        input_queue_size,
        true,
        &StorageInputApplyOptions::default(),
        lang,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn enable_gaming_mode_with_options_native(
    root: &Path,
    gpu_vendor: GpuVendorKind,
    low_ram: bool,
    blacklist_svcs: &[String],
    whitelist_svcs: &[String],
    blacklist_procs: &[String],
    protected_procs: &[String],
    input_queue_size: u32,
    irq_affinity_enabled: bool,
    storage_input_opts: &StorageInputApplyOptions,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let is_system = is_running_as_system();
    let mut log_entries: Vec<(String, String)> = Vec::new();

    let ctx = probe_extended_targets_context_native(gpu_vendor, low_ram, whitelist_svcs);
    let targets = build_extended_gaming_targets(&ctx);
    let boot_token = current_boot_token_platform();
    let now_iso = current_local_iso8601();

    let any_storage_input = storage_input_opts.usb_selective_suspend_off
        || storage_input_opts.nvme_latency_off
        || storage_input_opts.memory_compression_off_32gb
        || storage_input_opts.nvidia_shader_cache_10gb
        || storage_input_opts.raw_mouse_1to1;

    // 1) Снимок состояния: если уже есть неоткаченный снимок, сохраняем исходный baseline без отравления мутированными значениями.
    let existing = load_active_state(root);
    let (mut state, had_adlx_baseline, had_gpu_prefs_baseline) =
        if let Some(mut prev) = existing.filter(should_preserve_existing_baseline) {
            let had_irq = !prev.irq_affinity_config.is_empty();
            let had_storage = prev.storage_input_config.is_some();
            let had_adlx = prev
                .amd_adlx_config
                .as_ref()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let had_gpu_prefs = !prev.gpu_preferences_config.is_empty();
            prev.state = "Armed".to_string();
            if prev.timestamp.is_none() {
                prev.timestamp = Some(now_iso);
            }
            prev.gaming_boot_id = Some(boot_token);
            prev.boot_run_count = 0;
            prev.system_restored = false;
            prev.user_restored = false;
            if !had_irq && irq_affinity_enabled {
                prev.irq_affinity_config = snapshot_irq_affinity_native();
            }
            if !had_storage && any_storage_input {
                prev.storage_input_config =
                    Some(snapshot_storage_input_native(storage_input_opts, is_system));
            }
            if !had_adlx && gpu_vendor == GpuVendorKind::Amd && !is_system {
                prev.amd_adlx_config = snapshot_amd_adlx_native(is_system);
            }
            if !had_gpu_prefs && !is_system {
                prev.gpu_preferences_config = snapshot_gpu_preferences_native(is_system);
            }
            save_active_state(root, &prev)?;
            log_entries.push((
                "info".to_string(),
                tr(
                    lang,
                    "Existing pre-gaming baseline snapshot preserved in Backups\\active_state.json.",
                    "Исходный базовый снимок состояния сохранён без перезаписи в Backups\\active_state.json.",
                )
                .to_string(),
            ));
            (prev, had_adlx, had_gpu_prefs)
        } else {
            // Только при свежем снимке: точка восстановления Windows (best-effort).
            let rp_ok =
                crate::backend::restore_point::create_restore_point_native("Ultra Gaming Mode");
            log_entries.push((
                if rp_ok { "info" } else { "warn" }.to_string(),
                if rp_ok {
                    tr(
                        lang,
                        "Windows restore point created.",
                        "Точка восстановления Windows создана.",
                    )
                } else {
                    tr(
                        lang,
                        "Restore point skipped (System Restore off, 24h limit, or no rights).",
                        "Точка восстановления пропущена (защита системы выключена, лимит 24 ч или нет прав).",
                    )
                }
                .to_string(),
            ));
            let services = snapshot_blacklist_services_native(blacklist_svcs, whitelist_svcs);
            let (startup_items, startup_shortcuts, app_model_startup_tasks) =
                snapshot_startup_state_native(root, is_system);
            let (tcp_snapshot, nic_props, nic_msi) = snapshot_network_gaming_state_native();
            let network_latency_config = tcp_snapshot.interfaces.clone();
            let kernel_snap = snapshot_kernel_power_gpu_native();
            let extended_registry_config = snapshot_registry_targets_native(&targets, is_system);
            let irq_affinity_config = if irq_affinity_enabled {
                snapshot_irq_affinity_native()
            } else {
                Vec::new()
            };
            let storage_input_config = if any_storage_input {
                Some(snapshot_storage_input_native(storage_input_opts, is_system))
            } else {
                None
            };
            let amd_adlx_config = if gpu_vendor == GpuVendorKind::Amd && !is_system {
                snapshot_amd_adlx_native(is_system)
            } else {
                None
            };
            let gpu_preferences_config = if !is_system {
                snapshot_gpu_preferences_native(is_system)
            } else {
                Vec::new()
            };

            let fresh = ActiveStateSnapshot {
                state: "Armed".to_string(),
                timestamp: Some(now_iso.clone()),
                gaming_boot_id: Some(boot_token),
                gaming_boot_time: Some(now_iso),
                services,
                startup_items,
                startup_shortcuts,
                app_model_startup_tasks,
                network_latency_config,
                network_adapter_properties: nic_props,
                net_adapter_msi_config: nic_msi,
                tcp_stack_config: Some(tcp_snapshot),
                extended_registry_config,
                kernel_power_gpu_flat: kernel_snap,
                kernel_power_gpu: None,
                irq_affinity_config,
                storage_input_config,
                amd_adlx_config,
                gpu_preferences_config,
                ..Default::default()
            };
            save_active_state(root, &fresh)?;
            log_entries.push((
                "success".to_string(),
                tr(
                    lang,
                    "State snapshot saved to Backups\\active_state.json.",
                    "Снимок состояния сохранён в Backups\\active_state.json.",
                )
                .to_string(),
            ));
            (fresh, false, false)
        };

    // Постановка повышенного Watchdog сразу после сохранения снимка и ДО любых мутаций (исключение окна потери питания).
    match arm_boot_watchdog("--boot-gaming") {
        Ok(channel) => log_entries.push((
            "info".to_string(),
            match lang {
                AppLanguage::En => format!("Boot & rollback watchdog armed ({channel})."),
                AppLanguage::Ru => {
                    format!("Сторож игровой сессии и автоотката активирован ({channel}).")
                }
            },
        )),
        Err(e) => log_entries.push((
            "warn".to_string(),
            match lang {
                AppLanguage::En => format!("Failed to arm boot watchdog: {e}"),
                AppLanguage::Ru => format!("Не удалось активировать сторож загрузки: {e}"),
            },
        )),
    }

    // 2) Применение твиков.
    let (disabled, skipped) = disable_gaming_services_batch_native(blacklist_svcs, whitelist_svcs);
    log_entries.push((
        "info".to_string(),
        match lang {
            AppLanguage::En => format!("Services: disabled {disabled}, skipped {skipped}."),
            AppLanguage::Ru => format!("Службы: отключено {disabled}, пропущено {skipped}."),
        },
    ));

    let (removed, quarantined, uwp_disabled) =
        suppress_startup_for_gaming_native(root, blacklist_procs, protected_procs, is_system);
    let killed_procs = terminate_blacklisted_processes_platform(blacklist_procs, protected_procs);
    log_entries.push((
        "info".to_string(),
        match lang {
            AppLanguage::En => format!(
                "Startup & apps: stopped {killed_procs} running, Run removed {removed}, shortcuts quarantined {quarantined}, UWP disabled {uwp_disabled}."
            ),
            AppLanguage::Ru => format!(
                "Процессы и автозагрузка: завершено {killed_procs}, Run удалено {removed}, ярлыков в карантине {quarantined}, UWP отключено {uwp_disabled}."
            ),
        },
    ));

    let _msi_applied = apply_network_gaming_optimizations_native();
    log_entries.push((
        "info".to_string(),
        tr(
            lang,
            "Network gaming optimizations applied.",
            "Сетевые игровые оптимизации применены.",
        )
        .to_string(),
    ));

    if let Some(bundle) = state.effective_kernel_power_gpu() {
        apply_kernel_power_gpu_gaming_native(gpu_vendor, low_ram, input_queue_size, bundle);
    }
    log_entries.push((
        "info".to_string(),
        tr(
            lang,
            "Kernel, power plan, and GPU optimizations applied.",
            "Оптимизации ядра, схемы питания и GPU применены.",
        )
        .to_string(),
    ));

    let reg_applied = apply_extended_gaming_optimizations_native(&targets, is_system);
    log_entries.push((
        "info".to_string(),
        match lang {
            AppLanguage::En => format!("Extended registry parameters applied: {reg_applied}."),
            AppLanguage::Ru => format!("Применено расширенных параметров реестра: {reg_applied}."),
        },
    ));

    let mut success = true;
    let mut state_dirty = false;

    if irq_affinity_enabled {
        let (irq_entries, irq_res) =
            apply_irq_affinity_with_baseline_native(&state.irq_affinity_config, lang);
        record_subaction_result(&mut log_entries, &mut success, irq_res);
        if !irq_entries.is_empty() && irq_entries != state.irq_affinity_config {
            state.irq_affinity_config = irq_entries;
            state_dirty = true;
        }
    }

    if any_storage_input {
        let (si_snap, si_res) = apply_storage_input_with_baseline_native(
            storage_input_opts,
            state.storage_input_config.as_ref(),
            is_system,
            lang,
        );
        record_subaction_result(&mut log_entries, &mut success, si_res);
        if (si_snap != StorageInputSnapshot::default() || state.storage_input_config.is_none())
            && state.storage_input_config.as_ref() != Some(&si_snap)
        {
            state.storage_input_config = Some(si_snap);
            state_dirty = true;
        }
    }

    if gpu_vendor == GpuVendorKind::Amd && !is_system {
        if had_adlx_baseline {
            if let Some(ref adlx_cfg) = state.amd_adlx_config {
                reassert_amd_adlx_gaming_native(adlx_cfg, is_system);
                log_entries.push((
                    "info".to_string(),
                    tr(
                        lang,
                        "AMD ADLX gaming profile re-applied (existing baseline preserved).",
                        "Игровой профиль AMD ADLX повторно применён (исходный снимок сохранён).",
                    )
                    .to_string(),
                ));
            }
        } else {
            let (adlx_snap_out, adlx_res) =
                apply_amd_adlx_gaming_native(state.amd_adlx_config.as_ref(), is_system, lang);
            record_subaction_result(&mut log_entries, &mut success, adlx_res);
            if let Some(updated_adlx) = adlx_snap_out.filter(|s| !s.is_empty()) {
                if state.amd_adlx_config.as_ref() != Some(&updated_adlx) {
                    state.amd_adlx_config = Some(updated_adlx);
                    state_dirty = true;
                }
            }
        }
    }

    if !is_system {
        let gp_res = if had_gpu_prefs_baseline {
            // Re-apply best-effort while strictly keeping the original baseline snapshot intact.
            let live_prefs = snapshot_gpu_preferences_native(is_system);
            let target_prefs = if live_prefs.is_empty() {
                &state.gpu_preferences_config
            } else {
                &live_prefs
            };
            apply_gpu_preferences_gaming_native(target_prefs, is_system, lang)
        } else {
            apply_gpu_preferences_gaming_native(&state.gpu_preferences_config, is_system, lang)
        };
        record_subaction_result(&mut log_entries, &mut success, gp_res);
    }

    if state_dirty {
        if let Err(e) = save_active_state(root, &state) {
            success = false;
            log_entries.push(("error".to_string(), format!("active_state.json: {e}")));
        }
    }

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

    Ok(ActionResult {
        success,
        message: if success {
            tr(
                lang,
                "Gaming mode armed. Reboot PC to enter the clean gaming session.",
                "Игровой режим подготовлен. Перезагрузите ПК для входа в чистую игровую сессию.",
            )
            .to_string()
        } else {
            tr(
                lang,
                "Gaming mode armed with warnings (see event log).",
                "Игровой режим подготовлен с предупреждениями (см. журнал событий).",
            )
            .to_string()
        },
        log_entries,
    })
}

/// Чистое/мокируемое ядро перехода `Armed -> GameMode_Active` (`--boot-gaming`)
/// с повторным применением профиля AMD ADLX и постановкой `--watchdog-restore`.
fn activate_boot_gaming_inner(
    root: &Path,
    gpu_vendor: GpuVendorKind,
    is_system: bool,
    boot_token: String,
    mut reassert_adlx: impl FnMut(&AmdAdlxSnapshot, bool),
    arm_restore_watchdog: impl FnOnce(&str) -> Result<&'static str, String>,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let mut state = load_active_state(root).ok_or_else(|| {
        tr(
            lang,
            "active_state.json not found.",
            "Файл active_state.json не найден.",
        )
        .to_string()
    })?;
    if state.state != "Armed" {
        return Ok(ActionResult {
            success: true,
            message: tr(
                lang,
                "Boot gaming transition skipped (not armed).",
                "Переход в игровой режим пропущен (режим не в ожидании).",
            )
            .to_string(),
            log_entries: Vec::new(),
        });
    }
    state.state = "GameMode_Active".to_string();
    state.gaming_boot_id = Some(boot_token);
    state.session_logon_handled = true;
    state.boot_run_count = state.boot_run_count.saturating_add(1);
    save_active_state(root, &state)?;

    let mut log_entries = Vec::new();
    if gpu_vendor == GpuVendorKind::Amd {
        if let Some(ref adlx_cfg) = state.amd_adlx_config {
            reassert_adlx(adlx_cfg, is_system);
            log_entries.push((
                "info".to_string(),
                tr(
                    lang,
                    "AMD ADLX gaming profile reasserted on boot.",
                    "Игровой профиль AMD ADLX повторно применён при загрузке.",
                )
                .to_string(),
            ));
        }
    }

    let _ = arm_restore_watchdog("--watchdog-restore");

    Ok(ActionResult {
        success: true,
        message: tr(
            lang,
            "Gaming session active. Next reboot will restore normal mode.",
            "Игровая сессия активна. Следующая перезагрузка вернёт штатный режим.",
        )
        .to_string(),
        log_entries,
    })
}

/// Переход из `Armed` в `GameMode_Active` на первой перезагрузке (`--boot-gaming`)
/// и постановка автоотката на следующую перезагрузку.
pub fn activate_boot_gaming_native(root: &Path, lang: AppLanguage) -> Result<ActionResult, String> {
    activate_boot_gaming_inner(
        root,
        crate::backend::actions::detect_gaming_gpu_vendor(),
        is_running_as_system(),
        current_boot_token_platform(),
        reassert_amd_adlx_gaming_native,
        arm_boot_watchdog,
        lang,
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_watchdog_boot_inner<FDisarm, FRestore, FKill, FMem, FAdlx, FArm>(
    root: &Path,
    gpu_vendor: GpuVendorKind,
    whitelist_svcs: &[String],
    blacklist_procs: &[String],
    protected_procs: &[String],
    allow_legacy_untracked_transition: bool,
    is_system: bool,
    elevated: bool,
    now_token: String,
    lang: AppLanguage,
    mut disarm_fn: FDisarm,
    mut restore_fn: FRestore,
    mut kill_procs_fn: FKill,
    mut clean_mem_fn: FMem,
    mut reassert_adlx_fn: FAdlx,
    arm_restore_fn: FArm,
) -> Result<ActionResult, String>
where
    FDisarm: FnMut(),
    FRestore: FnMut(
        &Path,
        RestoreScope,
        GpuVendorKind,
        &[String],
        AppLanguage,
    ) -> Result<ActionResult, String>,
    FKill: FnMut(&[String], &[String]) -> usize,
    FMem: FnMut(),
    FAdlx: FnMut(&AmdAdlxSnapshot, bool),
    FArm: FnOnce(&str) -> Result<&'static str, String>,
{
    let mut state = match inspect_active_state_file(root) {
        ActiveStateFileStatus::Missing => {
            disarm_fn();
            return Ok(ActionResult {
                success: true,
                message: tr(
                    lang,
                    "No active gaming snapshot; watchdog disarmed.",
                    "Активный снимок не найден; сторож снят.",
                )
                .to_string(),
                log_entries: Vec::new(),
            });
        }
        ActiveStateFileStatus::Corrupt { raw_bytes, reason } => {
            let backup_res = backup_corrupt_active_state(root, &raw_bytes);
            let warn_msg = match &backup_res {
                Ok(bak_path) => match lang {
                    AppLanguage::En => format!(
                        "Corrupt active_state.json detected ({reason}); backed up to '{}' and running baseline restore.",
                        bak_path.display()
                    ),
                    AppLanguage::Ru => format!(
                        "Обнаружен повреждённый active_state.json ({reason}); резервная копия сохранена в '{}', выполняется базовое восстановление.",
                        bak_path.display()
                    ),
                },
                Err(bak_err) => match lang {
                    AppLanguage::En => format!(
                        "Corrupt active_state.json detected ({reason}); backup failed ({bak_err}), running baseline restore."
                    ),
                    AppLanguage::Ru => format!(
                        "Обнаружен повреждённый active_state.json ({reason}); не удалось сохранить копию ({bak_err}), выполняется базовое восстановление."
                    ),
                },
            };
            let scope = if elevated {
                RestoreScope::All
            } else {
                RestoreScope::User
            };
            let mut res = restore_fn(root, scope, gpu_vendor, whitelist_svcs, lang)?;
            res.log_entries.insert(0, ("warn".to_string(), warn_msg));
            if scope == RestoreScope::All {
                disarm_fn();
            }
            return Ok(res);
        }
        ActiveStateFileStatus::Valid(s) => s,
    };

    if is_same_boot_session(state.gaming_boot_id.as_deref(), &now_token) {
        return Ok(ActionResult {
            success: true,
            message: tr(
                lang,
                "Same boot session; no state transition required.",
                "Текущая сессия загрузки не менялась; переход не требуется.",
            )
            .to_string(),
            log_entries: Vec::new(),
        });
    }

    if state.gaming_boot_id.is_none() && !allow_legacy_untracked_transition {
        return Ok(ActionResult {
            success: true,
            message: String::new(),
            log_entries: Vec::new(),
        });
    }

    match state.state.as_str() {
        "Armed" => {
            state.state = "GameMode_Active".to_string();
            state.gaming_boot_id = Some(now_token);
            state.session_logon_handled = true;
            state.boot_run_count = state.boot_run_count.saturating_add(1);
            save_active_state(root, &state)?;

            let _ = kill_procs_fn(blacklist_procs, protected_procs);
            clean_mem_fn();
            if gpu_vendor == GpuVendorKind::Amd {
                if let Some(ref adlx) = state.amd_adlx_config {
                    reassert_adlx_fn(adlx, is_system);
                }
            }
            let _ = arm_restore_fn("--watchdog-restore");

            Ok(ActionResult {
                success: true,
                message: tr(
                    lang,
                    "Gaming session active. Next reboot will restore normal mode.",
                    "Игровая сессия активна. Следующая перезагрузка вернёт штатный режим.",
                )
                .to_string(),
                log_entries: Vec::new(),
            })
        }
        "GameMode_Active" | "Gaming" | "Restoring_UserDone" | "Restoring_SystemDone" => {
            let scope = if elevated {
                RestoreScope::All
            } else {
                RestoreScope::User
            };
            restore_fn(root, scope, gpu_vendor, whitelist_svcs, lang)
        }
        _ => {
            disarm_fn();
            Ok(ActionResult {
                success: true,
                message: tr(
                    lang,
                    "Normal mode active; watchdog disarmed.",
                    "Штатный режим активен; сторож снят.",
                )
                .to_string(),
                log_entries: Vec::new(),
            })
        }
    }
}

/// Единый обработчик триггера входа `UltraGamingMode_Watchdog` (`--watchdog-boot`),
/// сериализованный межпроцессным мьютексом:
/// - в той же сессии загрузки ядра (`is_same_boot_session == true`) ничего не меняет;
/// - при повреждённом `active_state.json` сохраняет `Backups\active_state.corrupt.bak` и запускает базовый откат до снятия сторожа;
/// - на 1-й перезагрузке переводит `Armed -> GameMode_Active`, гасит фоновые процессы из чёрного списка и очищает Standby RAM;
/// - на 2-й перезагрузке (или после BSOD/отключения питания) выполняет полный откат `GameMode_Active -> Restored`.
pub fn handle_watchdog_boot_native(
    root: &Path,
    gpu_vendor: GpuVendorKind,
    whitelist_svcs: &[String],
    blacklist_procs: &[String],
    protected_procs: &[String],
    allow_legacy_untracked_transition: bool,
    lang: AppLanguage,
) -> Result<ActionResult, String> {
    let run_inner = || -> Result<ActionResult, String> {
        #[cfg(target_os = "windows")]
        let elevated = crate::backend::win_hw::is_current_process_elevated();
        #[cfg(not(target_os = "windows"))]
        let elevated = true;
        handle_watchdog_boot_inner(
            root,
            gpu_vendor,
            whitelist_svcs,
            blacklist_procs,
            protected_procs,
            allow_legacy_untracked_transition,
            is_running_as_system(),
            elevated,
            current_boot_token_platform(),
            lang,
            disarm_all_watchdogs,
            restore_gaming_mode_native,
            terminate_blacklisted_processes_platform,
            || {
                #[cfg(target_os = "windows")]
                {
                    let _ = crate::backend::win_hw::clean_memory_win32();
                }
            },
            reassert_amd_adlx_gaming_native,
            arm_boot_watchdog,
        )
    };

    #[cfg(target_os = "windows")]
    {
        crate::backend::win_hw::try_with_watchdog_boot_mutex(run_inner).and_then(|r| r)
    }
    #[cfg(not(target_os = "windows"))]
    {
        run_inner()
    }
}

/// Вычисляет параметры конвергентного отката деблоата и итоговое состояние
/// `(debloat_sys, debloat_usr, allow_delete_snapshot, sys_done, usr_done, next_state)`
/// до запуска отката деблоата.
pub fn compute_converged_debloat_restore_plan(
    prev_system_restored: bool,
    prev_user_restored: bool,
    scope: RestoreScope,
) -> (bool, bool, bool, bool, bool, &'static str) {
    let (sys_done, usr_done, next_state) =
        compute_converged_restore_state(prev_system_restored, prev_user_restored, scope);
    let (debloat_sys, debloat_usr) = match scope {
        RestoreScope::All => (true, true),
        RestoreScope::System => (true, false),
        RestoreScope::User => (false, true),
    };
    let allow_delete_snapshot = next_state == "Restored";
    (
        debloat_sys,
        debloat_usr,
        allow_delete_snapshot,
        sys_done,
        usr_done,
        next_state,
    )
}

#[allow(clippy::too_many_arguments)]
fn restore_gaming_mode_with_ops<FRepair, FDebloat, FDisarm>(
    root: &Path,
    scope: RestoreScope,
    gpu_vendor: GpuVendorKind,
    whitelist_svcs: &[String],
    is_system: bool,
    lang: AppLanguage,
    run_snapshot_subsystems: bool,
    mut repair_core_fn: FRepair,
    mut restore_debloat_fn: FDebloat,
    mut disarm_fn: FDisarm,
) -> Result<ActionResult, String>
where
    FRepair: FnMut(RestoreScope, AppLanguage) -> Result<ActionResult, String>,
    FDebloat: FnMut(&Path, bool, bool, bool, AppLanguage) -> Result<ActionResult, String>,
    FDisarm: FnMut(),
{
    let mut log_entries: Vec<(String, String)> = Vec::new();
    let mut success = true;

    let snapshot = load_active_state(root);
    if snapshot.is_none() {
        log_entries.push((
            "warn".to_string(),
            tr(
                lang,
                "active_state.json missing or corrupt — running baseline restore.",
                "active_state.json не найден или повреждён — выполняется базовое восстановление.",
            )
            .to_string(),
        ));
    }

    let system_scope = !matches!(scope, RestoreScope::User);

    if run_snapshot_subsystems {
        if let Some(snap) = snapshot.as_ref() {
            // 1) Службы (системный контур).
            if system_scope {
                let (restored, failed) =
                    restore_services_from_snapshot_native(&snap.services, whitelist_svcs);
                if failed > 0 {
                    success = false;
                }
                log_entries.push((
                    if failed > 0 { "warn" } else { "info" }.to_string(),
                    match lang {
                        AppLanguage::En => format!("Services restored: {restored}, failed: {failed}."),
                        AppLanguage::Ru => format!("Службы восстановлены: {restored}, ошибок: {failed}."),
                    },
                ));
            }

            // 2) Автозагрузка (с фильтрацией по `scope`).
            let (run_restored, shortcuts_restored, uwp_restored) = restore_startup_state_native(
                root,
                &snap.startup_items,
                &snap.startup_shortcuts,
                &snap.app_model_startup_tasks,
                scope,
                is_system,
            );
            log_entries.push((
                "info".to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "Startup restored: Run {run_restored}, shortcuts {shortcuts_restored}, UWP {uwp_restored}."
                    ),
                    AppLanguage::Ru => format!(
                        "Автозагрузка: Run {run_restored}, ярлыков {shortcuts_restored}, UWP {uwp_restored}."
                    ),
                },
            ));

            // 3) Сеть (системный контур).
            if system_scope {
                restore_network_gaming_state_native(
                    snap.tcp_stack_config.as_ref(),
                    &snap.network_latency_config,
                    &snap.network_adapter_properties,
                    &snap.net_adapter_msi_config,
                );
                log_entries.push((
                    "info".to_string(),
                    tr(
                        lang,
                        "Network settings restored.",
                        "Сетевые параметры восстановлены.",
                    )
                    .to_string(),
                ));
            }

            // 4) Ядро, схема питания и GPU (системный контур).
            if system_scope {
                if let Some(bundle) = snap.effective_kernel_power_gpu() {
                    restore_kernel_power_gpu_native(gpu_vendor, bundle);
                }
                log_entries.push((
                    "info".to_string(),
                    tr(
                        lang,
                        "Kernel, power plan, and GPU settings restored.",
                        "Параметры ядра, схемы питания и GPU восстановлены.",
                    )
                    .to_string(),
                ));
            }

            // 5) Расширенные параметры реестра с учётом области `hive_filter` (`HKLM` vs `HKCU`).
            let hive_filter = match scope {
                RestoreScope::All => None,
                RestoreScope::System => Some(true),
                RestoreScope::User => Some(false),
            };
            let reg_restored = restore_registry_snapshot_native(
                &snap.extended_registry_config,
                hive_filter,
                is_system,
            );
            log_entries.push((
                "info".to_string(),
                match lang {
                    AppLanguage::En => format!("Registry values restored: {reg_restored}."),
                    AppLanguage::Ru => format!("Восстановлено параметров реестра: {reg_restored}."),
                },
            ));

            // 5b) Привязка IRQ (системный контур) и хранилище/USB/ввод (учитывая RestoreScope).
            if system_scope && !snap.irq_affinity_config.is_empty() {
                let irq_res = restore_irq_affinity_native(&snap.irq_affinity_config, lang);
                if !irq_res.success {
                    success = false;
                }
                if irq_res.log_entries.is_empty() {
                    log_entries.push((
                        if irq_res.success { "info" } else { "warn" }.to_string(),
                        irq_res.message,
                    ));
                } else {
                    log_entries.extend(irq_res.log_entries);
                }
            }
            if let Some(ref si_snap) = snap.storage_input_config {
                let si_res = restore_storage_input_native(si_snap, scope, is_system, lang);
                if !si_res.success {
                    success = false;
                }
                if si_res.log_entries.is_empty() {
                    log_entries.push((
                        if si_res.success { "info" } else { "warn" }.to_string(),
                        si_res.message,
                    ));
                } else {
                    log_entries.extend(si_res.log_entries);
                }
            }

            // 5c) Пользовательский графический стек (AMD ADLX и DirectX UserGpuPreferences).
            if !matches!(scope, RestoreScope::System) && !is_system {
                if let Some(ref adlx) = snap.amd_adlx_config {
                    let res = restore_amd_adlx_native(adlx, is_system, lang);
                    record_subaction_result(&mut log_entries, &mut success, res);
                }
                if !snap.gpu_preferences_config.is_empty() {
                    let res =
                        restore_gpu_preferences_native(&snap.gpu_preferences_config, is_system, lang);
                    record_subaction_result(&mut log_entries, &mut success, res);
                }
            }
        }
    }

    let prev_sys_restored = snapshot.as_ref().map(|s| s.system_restored).unwrap_or(false);
    let prev_usr_restored = snapshot.as_ref().map(|s| s.user_restored).unwrap_or(false);
    let (
        debloat_sys,
        debloat_usr,
        allow_delete_debloat_snapshot,
        sys_done,
        usr_done,
        next_state,
    ) = compute_converged_debloat_restore_plan(prev_sys_restored, prev_usr_restored, scope);

    // 6) Ремонт базовых служб (изолирован по RestoreScope) + конвергентный откат Win11 Debloat.
    if system_scope {
        match repair_core_fn(scope, lang) {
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
        match restore_debloat_fn(
            root,
            debloat_sys,
            debloat_usr,
            allow_delete_debloat_snapshot,
            lang,
        ) {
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
    } else if matches!(scope, RestoreScope::User)
        && !is_system
        && debloat_snapshot_path(root).exists()
    {
        match restore_debloat_fn(
            root,
            debloat_sys,
            debloat_usr,
            allow_delete_debloat_snapshot,
            lang,
        ) {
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

    // 7) Конвергентное обновление `active_state.json` и снятие всех сторожей при полном откате.
    let mut updated = snapshot.unwrap_or_default();
    updated.system_restored = sys_done;
    updated.user_restored = usr_done;
    updated.state = next_state.to_string();

    match save_active_state(root, &updated) {
        Ok(()) => log_entries.push((
            "success".to_string(),
            match lang {
                AppLanguage::En => format!("State updated: {}.", updated.state),
                AppLanguage::Ru => format!("Состояние обновлено: {}.", updated.state),
            },
        )),
        Err(e) => {
            success = false;
            log_entries.push(("error".to_string(), format!("active_state.json: {e}")));
        }
    }

    if updated.state == "Restored" {
        disarm_fn();
        log_entries.push((
            "info".to_string(),
            tr(
                lang,
                "Watchdog restore disarmed.",
                "Сторож автоотката снят.",
            )
            .to_string(),
        ));
    }

    Ok(ActionResult {
        success,
        message: if success {
            tr(
                lang,
                "Gaming mode disabled; normal Windows state restored.",
                "Игровой режим отключён, штатное состояние Windows восстановлено.",
            )
            .to_string()
        } else {
            tr(
                lang,
                "Restore completed with errors (see event log).",
                "Восстановление завершено с ошибками (см. журнал событий).",
            )
            .to_string()
        },
        log_entries,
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
    restore_gaming_mode_with_ops(
        root,
        scope,
        gpu_vendor,
        whitelist_svcs,
        is_running_as_system(),
        lang,
        true,
        repair_core_services_scoped_native,
        restore_windows11_debloat_converged_native,
        disarm_all_watchdogs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_active_state_legacy_powershell_and_flattened_v4_json_compat() {
        let legacy_empty = "\u{feff}{\n  \"State\": \"Gaming\",\n  \"GamingBootId\": \"boot-123\",\n  \"GamingBootTime\": \"2026-01-01T00:00:00\",\n  \"BootRunCount\": 2,\n  \"SessionLogonHandled\": true,\n  \"UserSessionHandled\": false,\n  \"SystemSessionHandled\": false,\n  \"SystemRestored\": false,\n  \"UserRestored\": false,\n  \"LastBootError\": null,\n  \"Services\": [],\n  \"StartupItems\": [],\n  \"StartupShortcuts\": [],\n  \"AppModelStartupTasks\": [],\n  \"NetworkLatencyConfig\": [],\n  \"NetworkAdapterProperties\": [],\n  \"NetAdapterMsiConfig\": [],\n  \"TcpStackConfig\": null,\n  \"ExtendedRegistryConfig\": []\n}";
        let parsed: ActiveStateSnapshot =
            serde_json::from_str(legacy_empty.strip_prefix('\u{feff}').unwrap())
                .expect("legacy PowerShell JSON must parse");
        assert_eq!(parsed.state, "Gaming");
        assert_eq!(parsed.gaming_boot_id.as_deref(), Some("boot-123"));
        assert_eq!(parsed.boot_run_count, 2);
        assert!(parsed.session_logon_handled);
        assert!(parsed.effective_kernel_power_gpu().is_none());

        // Real v4.3.1 top-level flattened fields (`PowerScheme`, `HagsConfig`, `Timestamp`)
        let legacy_v4_flat = r#"{
            "State": "GameMode_Active",
            "Timestamp": "2026-12-07T18:30:00+04:00",
            "PowerScheme": "381b4222-f694-41f0-9685-ff5bb260df2e",
            "CoreParkingMinCores": 5,
            "HagsConfig": { "HwSchMode": 2 }
        }"#;
        let flat_parsed: ActiveStateSnapshot =
            serde_json::from_str(legacy_v4_flat).expect("v4.3.1 flattened JSON must parse");
        assert_eq!(
            flat_parsed.timestamp.as_deref(),
            Some("2026-12-07T18:30:00+04:00")
        );
        let kpg = flat_parsed
            .effective_kernel_power_gpu()
            .expect("flattened v4.3.1 kernel/power/gpu fields must be recognized");
        assert_eq!(
            kpg.power_scheme.as_deref(),
            Some("381b4222-f694-41f0-9685-ff5bb260df2e")
        );
        assert_eq!(kpg.core_parking_min, Some(5));
        assert_eq!(kpg.hags.hw_sch_mode, Some(2));
        assert!(should_preserve_existing_baseline(&flat_parsed));
    }

    #[test]
    fn test_boot_session_matching_baseline_guard_and_restore_convergence() {
        assert!(!is_same_boot_session(None, "boot:12:epoch:1700000000"));
        assert!(is_same_boot_session(
            Some("boot:12:epoch:1700000000"),
            "boot:12:epoch:1700000002"
        ));
        assert!(!is_same_boot_session(
            Some("boot:12:epoch:1700000000"),
            "boot:13:epoch:1700000120"
        ));
        assert!(is_same_boot_session(
            Some("epoch:1700000000"),
            "epoch:1700000005"
        ));
        assert!(!is_same_boot_session(
            Some("epoch:1700000000"),
            "epoch:1700000200"
        ));

        let restored = ActiveStateSnapshot {
            state: "Restored".to_string(),
            kernel_power_gpu_flat: KernelPowerGpuBundle {
                power_scheme: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!should_preserve_existing_baseline(&restored));

        assert_eq!(
            compute_converged_restore_state(false, false, RestoreScope::System),
            (true, false, "Restoring_SystemDone")
        );
        assert_eq!(
            compute_converged_restore_state(true, false, RestoreScope::User),
            (true, true, "Restored")
        );
        assert_eq!(
            compute_converged_restore_state(false, true, RestoreScope::System),
            (true, true, "Restored")
        );
        assert_eq!(
            compute_converged_restore_state(false, false, RestoreScope::All),
            (true, true, "Restored")
        );
    }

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
            timestamp: Some("2026-12-15T23:00:00+04:00".to_string()),
            gaming_boot_id: Some("boot:7:epoch:1765000000".to_string()),
            boot_run_count: 1,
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
        assert_eq!(loaded.timestamp, state.timestamp);
        assert_eq!(loaded.gaming_boot_id, state.gaming_boot_id);
        assert_eq!(loaded.boot_run_count, 1);
        assert!(loaded.session_logon_handled);
        assert!(loaded.user_restored);
        assert_eq!(loaded.last_boot_error.as_deref(), Some("none"));
        assert!(loaded.effective_kernel_power_gpu().is_none());
        assert!(loaded.services.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_compute_converged_restore_state_full_matrix() {
        // All: всегда (true, true, "Restored") при любых предыдущих флагах.
        for (ps, pu) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(
                compute_converged_restore_state(ps, pu, RestoreScope::All),
                (true, true, "Restored")
            );
        }
        // System: системный контур всегда восстановлен, флаг пользователя наследуется.
        assert_eq!(
            compute_converged_restore_state(false, false, RestoreScope::System),
            (true, false, "Restoring_SystemDone")
        );
        assert_eq!(
            compute_converged_restore_state(true, false, RestoreScope::System),
            (true, false, "Restoring_SystemDone")
        );
        assert_eq!(
            compute_converged_restore_state(false, true, RestoreScope::System),
            (true, true, "Restored")
        );
        assert_eq!(
            compute_converged_restore_state(true, true, RestoreScope::System),
            (true, true, "Restored")
        );
        // User: пользовательский контур всегда восстановлен, флаг системы наследуется.
        assert_eq!(
            compute_converged_restore_state(false, false, RestoreScope::User),
            (false, true, "Restoring_UserDone")
        );
        assert_eq!(
            compute_converged_restore_state(false, true, RestoreScope::User),
            (false, true, "Restoring_UserDone")
        );
        assert_eq!(
            compute_converged_restore_state(true, false, RestoreScope::User),
            (true, true, "Restored")
        );
        assert_eq!(
            compute_converged_restore_state(true, true, RestoreScope::User),
            (true, true, "Restored")
        );
        // Последовательность System -> User сходится к "Restored".
        let (sys1, usr1, state1) =
            compute_converged_restore_state(false, false, RestoreScope::System);
        assert_eq!((sys1, usr1, state1), (true, false, "Restoring_SystemDone"));
        let (sys2, usr2, state2) =
            compute_converged_restore_state(sys1, usr1, RestoreScope::User);
        assert_eq!((sys2, usr2, state2), (true, true, "Restored"));
    }

    #[test]
    fn test_should_preserve_existing_baseline_state_matrix() {
        let services = || {
            vec![ServiceSnapshotEntry {
                name: "WSearch".to_string(),
                display_name: String::new(),
                original_startup_type: "Automatic".to_string(),
                original_status: "Running".to_string(),
            }]
        };
        // Активные/незавершённые состояния с снятыми данными -> базовый снимок сохраняем.
        for state in [
            "Armed",
            "GameMode_Active",
            "Gaming",
            "Restoring_UserDone",
            "Restoring_SystemDone",
        ] {
            assert!(should_preserve_existing_baseline(&ActiveStateSnapshot {
                state: state.to_string(),
                services: services(),
                ..Default::default()
            }));
        }
        // Restored, пустое состояние и активное состояние без снятых данных -> не сохраняем.
        assert!(!should_preserve_existing_baseline(&ActiveStateSnapshot {
            state: "Restored".to_string(),
            services: services(),
            ..Default::default()
        }));
        assert!(!should_preserve_existing_baseline(&ActiveStateSnapshot {
            state: String::new(),
            services: services(),
            ..Default::default()
        }));
        assert!(!should_preserve_existing_baseline(&ActiveStateSnapshot {
            state: "GameMode_Active".to_string(),
            ..Default::default()
        }));
    }

    #[test]
    fn test_is_same_boot_session_boundaries() {
        // None / пустая / пробельная строка -> false.
        assert!(!is_same_boot_session(None, "boot:12:epoch:1000"));
        assert!(!is_same_boot_session(Some(""), "boot:12:epoch:1000"));
        assert!(!is_same_boot_session(Some("   "), "boot:12:epoch:1000"));
        // Идентичные токены -> true.
        assert!(is_same_boot_session(
            Some("boot:12:epoch:1000"),
            "boot:12:epoch:1000"
        ));
        // Тот же boot:N, разница эпох <= 60 -> true; 61 -> false.
        assert!(is_same_boot_session(
            Some("boot:12:epoch:1000"),
            "boot:12:epoch:1060"
        ));
        assert!(!is_same_boot_session(
            Some("boot:12:epoch:1000"),
            "boot:12:epoch:1061"
        ));
        // Разные boot:N -> false независимо от эпохи.
        assert!(!is_same_boot_session(
            Some("boot:12:epoch:1000"),
            "boot:13:epoch:1000"
        ));
        assert!(!is_same_boot_session(
            Some("boot:12:epoch:1000"),
            "boot:13:epoch:1005"
        ));
        // Только epoch: разница <= 30 -> true; 31 -> false.
        assert!(is_same_boot_session(Some("epoch:1000"), "epoch:1030"));
        assert!(!is_same_boot_session(Some("epoch:1000"), "epoch:1031"));
    }

    #[test]
    fn test_save_load_roundtrip_with_service_entry() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_roundtrip_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir must be created");

        let snap = ActiveStateSnapshot {
            state: "Armed".to_string(),
            timestamp: Some("2026-12-18T10:00:00+04:00".to_string()),
            gaming_boot_id: Some("boot:9:epoch:1766000000".to_string()),
            boot_run_count: 3,
            services: vec![ServiceSnapshotEntry {
                name: "WSearch".to_string(),
                display_name: "Windows Search".to_string(),
                original_startup_type: "Automatic".to_string(),
                original_status: "Running".to_string(),
            }],
            ..Default::default()
        };

        save_active_state(&dir, &snap).expect("save must succeed");

        // Записанный файл обязан быть UTF-8 без BOM.
        let path = dir.join("Backups").join("active_state.json");
        let bytes = std::fs::read(&path).expect("file must exist");
        assert!(
            !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "BOM must not be written"
        );

        let loaded = load_active_state(&dir).expect("load must succeed");
        assert_eq!(loaded.state, snap.state);
        assert_eq!(loaded.timestamp, snap.timestamp);
        assert_eq!(loaded.gaming_boot_id, snap.gaming_boot_id);
        assert_eq!(loaded.boot_run_count, snap.boot_run_count);
        assert_eq!(loaded.services, snap.services);
        assert!(loaded.extended_registry_config.is_empty());
        assert!(loaded.tcp_stack_config.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_active_state_tolerates_leading_bom() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_bom_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let backups = dir.join("Backups");
        std::fs::create_dir_all(&backups).expect("temp dirs must be created");

        // Файл с ведущим BOM (легаси-экспорт PowerShell) обязан читаться.
        let json = "\u{feff}{\"State\": \"Gaming\", \"BootRunCount\": 2, \"Services\": []}";
        std::fs::write(backups.join("active_state.json"), json).expect("write must succeed");

        let loaded = load_active_state(&dir).expect("BOM-prefixed file must load");
        assert_eq!(loaded.state, "Gaming");
        assert_eq!(loaded.boot_run_count, 2);
        assert!(loaded.services.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_active_state_missing_and_corrupt_returns_none() {
        // Отсутствующий корень -> None.
        let missing = std::env::temp_dir().join(format!(
            "ugm_state_engine_missing_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&missing);
        assert!(load_active_state(&missing).is_none());

        // Повреждённый (не-JSON) файл -> None.
        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_corrupt_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let backups = dir.join("Backups");
        std::fs::create_dir_all(&backups).expect("temp dirs must be created");
        std::fs::write(backups.join("active_state.json"), "not json").expect("write must succeed");
        assert!(load_active_state(&dir).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_active_state_irq_and_storage_input_roundtrip_and_baseline_guard() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_fps_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir must be created");

        let irq_only = ActiveStateSnapshot {
            state: "GameMode_Active".to_string(),
            irq_affinity_config: vec![IrqAffinitySnapshotEntry {
                device_instance_path: r"PCI\VEN_10DE&DEV_2704\4&1234&0&0008".to_string(),
                device_desc: "Demo GPU".to_string(),
                role: "gpu".to_string(),
                assigned_mask_hex: "0x0000000000000004".to_string(),
                had_affinity_policy_key: false,
                prev_device_policy: None,
                prev_assignment_set_override: None,
            }],
            ..Default::default()
        };
        assert!(should_preserve_existing_baseline(&irq_only));

        let storage_only = ActiveStateSnapshot {
            state: "Armed".to_string(),
            storage_input_config: Some(StorageInputSnapshot {
                usb_power_applied: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(should_preserve_existing_baseline(&storage_only));

        let combined = ActiveStateSnapshot {
            state: "GameMode_Active".to_string(),
            irq_affinity_config: irq_only.irq_affinity_config.clone(),
            storage_input_config: storage_only.storage_input_config.clone(),
            ..Default::default()
        };
        save_active_state(&dir, &combined).expect("save must succeed");
        let loaded = load_active_state(&dir).expect("load must succeed");
        assert_eq!(loaded.irq_affinity_config, combined.irq_affinity_config);
        assert_eq!(loaded.storage_input_config, combined.storage_input_config);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_active_state_adlx_and_gpu_prefs_roundtrip_and_baseline_guard() {
        use crate::backend::amd_adlx::AmdAdlxGpuSnapshotEntry;

        let dir = std::env::temp_dir().join(format!(
            "ugm_state_engine_gpu_adlx_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir must be created");

        // Пустой AmdAdlxSnapshot не считается захваченным базовым снимком.
        let empty_adlx = ActiveStateSnapshot {
            state: "Armed".to_string(),
            amd_adlx_config: Some(AmdAdlxSnapshot { gpus: Vec::new() }),
            ..Default::default()
        };
        assert!(!should_preserve_existing_baseline(&empty_adlx));

        let adlx_entry = AmdAdlxGpuSnapshotEntry {
            unique_id: 7,
            pnp_string: r"PCI\VEN_1002&DEV_73FF&SUBSYS_00000000&REV_C7".to_string(),
            gpu_name: "AMD Radeon RX 6600".to_string(),
            orig_anti_lag: Some(false),
            orig_chill: Some(true),
            orig_frtc: Some(false),
            orig_mlaa: Some(false),
            orig_min_freq_mhz: Some(500),
            target_min_freq_mhz: Some(2350),
        };
        let adlx_only = ActiveStateSnapshot {
            state: "Armed".to_string(),
            amd_adlx_config: Some(AmdAdlxSnapshot {
                gpus: vec![adlx_entry.clone()],
            }),
            ..Default::default()
        };
        assert!(should_preserve_existing_baseline(&adlx_only));

        let gpu_pref_entry = GpuPreferenceSnapshotEntry {
            exe_path: r"C:\Games\CS2\game\bin\win64\cs2.exe".to_string(),
            existed: true,
            prev_value: Some("AutoHDREnable=1;".to_string()),
        };
        let gpu_prefs_only = ActiveStateSnapshot {
            state: "GameMode_Active".to_string(),
            gpu_preferences_config: vec![gpu_pref_entry.clone()],
            ..Default::default()
        };
        assert!(should_preserve_existing_baseline(&gpu_prefs_only));

        // При состоянии Restored базовый снимок не блокирует новый запуск.
        let restored_adlx = ActiveStateSnapshot {
            state: "Restored".to_string(),
            amd_adlx_config: adlx_only.amd_adlx_config.clone(),
            gpu_preferences_config: gpu_prefs_only.gpu_preferences_config.clone(),
            ..Default::default()
        };
        assert!(!should_preserve_existing_baseline(&restored_adlx));

        // Roundtrip сериализации и десериализации через active_state.json + skip_serializing_if.
        let minimal = ActiveStateSnapshot {
            state: "Armed".to_string(),
            ..Default::default()
        };
        save_active_state(&dir, &minimal).expect("minimal save must succeed");
        let min_json = std::fs::read_to_string(dir.join("Backups").join("active_state.json"))
            .expect("read minimal json");
        assert!(!min_json.contains("AmdAdlxConfig"));
        assert!(!min_json.contains("GpuPreferencesConfig"));

        let combined = ActiveStateSnapshot {
            state: "GameMode_Active".to_string(),
            amd_adlx_config: adlx_only.amd_adlx_config,
            gpu_preferences_config: gpu_prefs_only.gpu_preferences_config,
            ..Default::default()
        };
        save_active_state(&dir, &combined).expect("combined save must succeed");
        let full_json = std::fs::read_to_string(dir.join("Backups").join("active_state.json"))
            .expect("read combined json");
        assert!(full_json.contains("\"AmdAdlxConfig\""));
        assert!(full_json.contains("\"GpuPreferencesConfig\""));

        let loaded = load_active_state(&dir).expect("load must succeed");
        assert_eq!(loaded.amd_adlx_config, combined.amd_adlx_config);
        assert_eq!(loaded.gpu_preferences_config, combined.gpu_preferences_config);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_converged_restore_preserves_and_cleans_debloat_snapshot_temp_dir() {
        use crate::backend::debloat::finalize_debloat_snapshot_file;

        let dir = std::env::temp_dir().join(format!(
            "ugm_state_debloat_conv_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let snap_path = debloat_snapshot_path(&dir);
        write_json_no_bom(&snap_path, &serde_json::json!({ "GameDVR_Enabled": 1 }))
            .expect("write debloat snapshot");

        save_active_state(
            &dir,
            &ActiveStateSnapshot {
                state: "GameMode_Active".to_string(),
                ..Default::default()
            },
        )
        .expect("write active_state");

        // Step 1: User-only restore -> Restoring_UserDone, snapshot MUST stay.
        let mut seen_calls: Vec<(bool, bool, bool)> = Vec::new();
        let res_user = restore_gaming_mode_with_ops(
            &dir,
            RestoreScope::User,
            GpuVendorKind::Unknown,
            &[],
            false,
            AppLanguage::En,
            false,
            |_, _| unreachable!("repair_core must not run on User scope"),
            |root, d_sys, d_usr, allow_del, lang| {
                seen_calls.push((d_sys, d_usr, allow_del));
                let mut logs = Vec::new();
                finalize_debloat_snapshot_file(
                    &debloat_snapshot_path(root),
                    true,
                    false,
                    allow_del,
                    0,
                    lang,
                    &mut logs,
                );
                Ok(ActionResult {
                    success: true,
                    message: String::new(),
                    log_entries: logs,
                })
            },
            || unreachable!("watchdog must not disarm before Restored"),
        )
        .expect("user restore");
        assert!(res_user.success);
        assert_eq!(seen_calls, vec![(false, true, false)]);
        assert!(snap_path.exists());
        assert_eq!(load_active_state(&dir).unwrap().state, "Restoring_UserDone");

        // Step 2: System restore with failed > 0 -> Restored state reached, but snapshot preserved due to failure.
        let mut disarmed = false;
        let res_sys_fail = restore_gaming_mode_with_ops(
            &dir,
            RestoreScope::System,
            GpuVendorKind::Unknown,
            &[],
            false,
            AppLanguage::En,
            false,
            |scope, _| {
                assert_eq!(scope, RestoreScope::System);
                Ok(ActionResult {
                    success: true,
                    message: String::new(),
                    log_entries: Vec::new(),
                })
            },
            |root, d_sys, d_usr, allow_del, lang| {
                seen_calls.push((d_sys, d_usr, allow_del));
                let mut logs = Vec::new();
                finalize_debloat_snapshot_file(
                    &debloat_snapshot_path(root),
                    true,
                    false,
                    allow_del,
                    1,
                    lang,
                    &mut logs,
                );
                Ok(ActionResult {
                    success: false,
                    message: "partial failure".to_string(),
                    log_entries: logs,
                })
            },
            || {
                disarmed = true;
            },
        )
        .expect("sys restore with failure");
        assert!(!res_sys_fail.success);
        assert!(disarmed);
        assert_eq!(seen_calls.last().copied(), Some((true, false, true)));
        assert!(snap_path.exists(), "failed > 0 must preserve debloat_snapshot.json");

        // Step 3: Reset state to Restoring_UserDone and complete with failed == 0 -> snapshot deleted.
        save_active_state(
            &dir,
            &ActiveStateSnapshot {
                state: "Restoring_UserDone".to_string(),
                user_restored: true,
                ..Default::default()
            },
        )
        .expect("reset active_state");
        let res_sys_ok = restore_gaming_mode_with_ops(
            &dir,
            RestoreScope::System,
            GpuVendorKind::Unknown,
            &[],
            false,
            AppLanguage::En,
            false,
            |_, _| {
                Ok(ActionResult {
                    success: true,
                    message: String::new(),
                    log_entries: Vec::new(),
                })
            },
            |root, d_sys, d_usr, allow_del, lang| {
                seen_calls.push((d_sys, d_usr, allow_del));
                let mut logs = Vec::new();
                finalize_debloat_snapshot_file(
                    &debloat_snapshot_path(root),
                    true,
                    false,
                    allow_del,
                    0,
                    lang,
                    &mut logs,
                );
                Ok(ActionResult {
                    success: true,
                    message: String::new(),
                    log_entries: logs,
                })
            },
            || {},
        )
        .expect("converged sys restore");
        assert!(res_sys_ok.success);
        assert!(!snap_path.exists(), "converged Restored + failed == 0 must delete debloat_snapshot.json");
        assert_eq!(load_active_state(&dir).unwrap().state, "Restored");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_activate_boot_gaming_inner_adlx_and_state_transition() {
        use crate::backend::amd_adlx::AmdAdlxGpuSnapshotEntry;

        let dir = std::env::temp_dir().join(format!(
            "ugm_boot_gaming_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let adlx = AmdAdlxSnapshot {
            gpus: vec![AmdAdlxGpuSnapshotEntry {
                unique_id: 1,
                pnp_string: r"PCI\VEN_1002&DEV_73FF".to_string(),
                gpu_name: "AMD Radeon RX 6600".to_string(),
                orig_anti_lag: Some(false),
                orig_chill: Some(false),
                orig_frtc: Some(false),
                orig_mlaa: Some(false),
                orig_min_freq_mhz: Some(500),
                target_min_freq_mhz: Some(2300),
            }],
        };

        save_active_state(
            &dir,
            &ActiveStateSnapshot {
                state: "Armed".to_string(),
                amd_adlx_config: Some(adlx.clone()),
                ..Default::default()
            },
        )
        .expect("write Armed state");

        let mut reasserted: Option<(AmdAdlxSnapshot, bool)> = None;
        let mut armed_flag: Option<String> = None;

        let res = activate_boot_gaming_inner(
            &dir,
            GpuVendorKind::Amd,
            false,
            "boot:42:epoch:1767000000".to_string(),
            |cfg, sys| {
                reasserted = Some((cfg.clone(), sys));
            },
            |flag| {
                armed_flag = Some(flag.to_string());
                Ok("MockWatchdog")
            },
            AppLanguage::En,
        )
        .expect("activate_boot_gaming_inner succeeds");

        assert!(res.success);
        assert!(res
            .log_entries
            .iter()
            .any(|(lvl, msg)| lvl == "info" && msg.contains("ADLX")));
        assert_eq!(reasserted, Some((adlx, false)));
        assert_eq!(armed_flag.as_deref(), Some("--watchdog-restore"));

        let updated = load_active_state(&dir).expect("state saved");
        assert_eq!(updated.state, "GameMode_Active");
        assert_eq!(
            updated.gaming_boot_id.as_deref(),
            Some("boot:42:epoch:1767000000")
        );
        assert!(updated.session_logon_handled);
        assert_eq!(updated.boot_run_count, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_inspect_and_corrupt_active_state_backup_and_recovery() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_corrupt_recovery_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        assert!(matches!(
            inspect_active_state_file(&dir),
            ActiveStateFileStatus::Missing
        ));

        let backups = dir.join("Backups");
        std::fs::create_dir_all(&backups).expect("create Backups");
        let corrupt_payload = b"{ \"State\": \"GameMode_Active\", broken_bytes \xff";
        std::fs::write(backups.join("active_state.json"), corrupt_payload)
            .expect("write corrupt state");

        assert!(matches!(
            inspect_active_state_file(&dir),
            ActiveStateFileStatus::Corrupt { .. }
        ));

        let events: std::cell::RefCell<Vec<&'static str>> = std::cell::RefCell::new(Vec::new());
        let res = handle_watchdog_boot_inner(
            &dir,
            GpuVendorKind::Unknown,
            &[],
            &[],
            &[],
            true,
            false,
            true,
            "boot:99:epoch:1767000500".to_string(),
            AppLanguage::En,
            || events.borrow_mut().push("disarm"),
            |root, scope, gpu, wl, lang| {
                events.borrow_mut().push("restore");
                assert_eq!(scope, RestoreScope::All);
                restore_gaming_mode_with_ops(
                    root,
                    scope,
                    gpu,
                    wl,
                    false,
                    lang,
                    false,
                    |_, _| {
                        Ok(ActionResult {
                            success: true,
                            message: String::new(),
                            log_entries: Vec::new(),
                        })
                    },
                    |_, _, _, _, _| {
                        Ok(ActionResult {
                            success: true,
                            message: String::new(),
                            log_entries: Vec::new(),
                        })
                    },
                    || {},
                )
            },
            |_, _| 0,
            || {},
            |_, _| {},
            |_| Ok("Mock"),
        )
        .expect("corrupt recovery succeeds");

        assert!(res.success);
        assert_eq!(*events.borrow(), vec!["restore", "disarm"]);
        assert!(res
            .log_entries
            .iter()
            .any(|(lvl, msg)| lvl == "warn" && msg.contains("active_state.corrupt.bak")));
        let bak_bytes = std::fs::read(backups.join("active_state.corrupt.bak"))
            .expect("corrupt backup file created");
        assert_eq!(bak_bytes, corrupt_payload);
        assert_eq!(
            load_active_state(&dir).expect("healed active_state").state,
            "Restored"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
