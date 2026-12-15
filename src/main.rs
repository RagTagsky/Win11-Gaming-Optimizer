#![windows_subsystem = "windows"]

fn main() {
    if std::env::args().any(|arg| arg == "--watchdog-boot") {
        std::process::exit(run_watchdog_boot(true));
    }
    if std::env::args().any(|arg| arg == "--boot-gaming") {
        std::process::exit(run_boot_gaming());
    }
    if std::env::args().any(|arg| arg == "--watchdog-restore") {
        std::process::exit(run_watchdog_restore());
    }
    ultra_gaming_mode_lib::run();
}

fn run_watchdog_boot(allow_legacy_untracked: bool) -> i32 {
    use ultra_gaming_mode_lib::backend::{
        detect_gaming_gpu_vendor, get_workspace_root, read_gaming_whitelist_svcs,
        read_process_lists_from_root,
    };
    use ultra_gaming_mode_lib::themes::AppLanguage;

    let root = get_workspace_root();
    let whitelist_svcs = read_gaming_whitelist_svcs(&root);
    let gpu_vendor = detect_gaming_gpu_vendor();
    let (blacklist_procs, protected_procs) = read_process_lists_from_root(&root)
        .map(|p| (p.blacklist_processes, p.protected_startup_names))
        .unwrap_or_default();

    match ultra_gaming_mode_lib::backend::state_engine::handle_watchdog_boot_native(
        &root,
        gpu_vendor,
        &whitelist_svcs,
        &blacklist_procs,
        &protected_procs,
        allow_legacy_untracked,
        AppLanguage::Ru,
    ) {
        Ok(result) if result.success => 0,
        Ok(_) | Err(_) => 1,
    }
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
