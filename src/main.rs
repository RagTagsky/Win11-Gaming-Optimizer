#![windows_subsystem = "windows"]

fn main() {
    if std::env::args().any(|arg| arg == "--boot-gaming") {
        std::process::exit(run_boot_gaming());
    }
    // Watchdog-восстановление (RunOnce при загрузке): выполняется без GUI;
    // код возврата 0 при успехе, 1 при ошибке.
    if std::env::args().any(|arg| arg == "--watchdog-restore") {
        std::process::exit(run_watchdog_restore());
    }
    ultra_gaming_mode_lib::run();
}

fn run_boot_gaming() -> i32 {
    use ultra_gaming_mode_lib::backend::get_workspace_root;
    use ultra_gaming_mode_lib::themes::AppLanguage;

    let root = get_workspace_root();
    match ultra_gaming_mode_lib::backend::state_engine::activate_boot_gaming_native(
        &root,
        AppLanguage::Ru,
    ) {
        Ok(result) if result.success => 0,
        Ok(_) | Err(_) => 1,
    }
}

/// Восстановление игрового режима для флага `--watchdog-restore`:
/// elevated-процесс восстанавливает всё (`RestoreScope::All`),
/// иначе — только пользовательскую область (`RestoreScope::User`).
fn run_watchdog_restore() -> i32 {
    use ultra_gaming_mode_lib::backend::{
        detect_gaming_gpu_vendor, get_workspace_root, read_gaming_whitelist_svcs, RestoreScope,
    };
    use ultra_gaming_mode_lib::themes::AppLanguage;

    let root = get_workspace_root();
    #[cfg(target_os = "windows")]
    let elevated = ultra_gaming_mode_lib::backend::win_hw::is_current_process_elevated();
    #[cfg(not(target_os = "windows"))]
    let elevated = true;
    let scope = if elevated {
        RestoreScope::All
    } else {
        RestoreScope::User
    };

    let whitelist_svcs = read_gaming_whitelist_svcs(&root);
    let gpu_vendor = detect_gaming_gpu_vendor();
    match ultra_gaming_mode_lib::backend::state_engine::restore_gaming_mode_native(
        &root,
        scope,
        gpu_vendor,
        &whitelist_svcs,
        AppLanguage::Ru,
    ) {
        Ok(result) if result.success => 0,
        Ok(_) | Err(_) => 1,
    }
}
