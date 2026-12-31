use super::*;
use crate::themes::AppLanguage;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use serde::Deserialize;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub fn resolve_demo_read_only_root() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1) {
            if is_dev_repo_root(ancestor) {
                return Some(ancestor.to_path_buf());
            }
        }
        if let Some(dir) = exe.parent() {
            if dir.join("Config").join("services_blacklist.json").is_file() {
                return Some(dir.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            if is_dev_repo_root(ancestor) {
                return Some(ancestor.to_path_buf());
            }
        }
    }
    None
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

pub fn parse_iso8601_unix_secs(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 19 || !s.as_bytes()[..19].is_ascii() {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b' ') || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let hh: i64 = s.get(11..13)?.parse().ok()?;
    let mm: i64 = s.get(14..16)?.parse().ok()?;
    let ss: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    let mut rest = s.get(19..)?;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
        rest = after_dot.get(digits..)?;
    }
    let tz_offset_secs: i64 = if rest.is_empty() || rest.starts_with('Z') || rest.starts_with('z') {
        0
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.len() >= 6 {
        let sign: i64 = if rest.starts_with('+') { 1 } else { -1 };
        let tzh: i64 = rest.get(1..3)?.parse().ok()?;
        let tzm: i64 = rest.get(4..6)?.parse().ok()?;
        sign * (tzh * 3600 + tzm * 60)
    } else {
        0
    };
    let days = days_from_civil(y, m, d);
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - tz_offset_secs)
}

pub fn read_active_session_elapsed_secs(root: &Path) -> Option<u64> {
    let cached = read_cached_active_state(root)?;
    if cached.mode != "Gaming" && cached.mode != "Armed" && cached.mode != "RestoringPending" {
        return None;
    }
    let ts_str = cached.active_since.as_deref()?;
    let start_unix = parse_iso8601_unix_secs(ts_str)?;
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    if now_unix >= start_unix {
        Some((now_unix - start_unix) as u64)
    } else {
        Some(0)
    }
}

pub fn is_dev_repo_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        && dir.join("src").join("main.rs").is_file()
        && (dir.join(".git").exists() || dir.join("Build-Release.ps1").is_file())
}

pub fn civil_from_days(z_days: i64) -> (i64, u32, u32) {
    let z = z_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    if m <= 2 {
        y += 1;
    }
    (y, m, d)
}

pub fn current_local_iso8601() -> String {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct SystemTimeWin32 {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTimeWin32);
            fn GetSystemTime(lp_system_time: *mut SystemTimeWin32);
        }
        let mut lt = SystemTimeWin32 {
            year: 1970,
            month: 1,
            day_of_week: 0,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        let mut ut = SystemTimeWin32 {
            year: 1970,
            month: 1,
            day_of_week: 0,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe {
            GetLocalTime(&mut lt);
            GetSystemTime(&mut ut);
        }
        let local_secs = days_from_civil(lt.year as i64, lt.month as u32, lt.day as u32) * 86_400
            + (lt.hour as i64) * 3600
            + (lt.minute as i64) * 60
            + (lt.second as i64);
        let utc_secs = days_from_civil(ut.year as i64, ut.month as u32, ut.day as u32) * 86_400
            + (ut.hour as i64) * 3600
            + (ut.minute as i64) * 60
            + (ut.second as i64);
        let diff_secs = local_secs - utc_secs;
        let offset_mins = ((if diff_secs >= 0 {
            diff_secs + 30
        } else {
            diff_secs - 30
        }) / 60)
            .clamp(-14 * 60, 14 * 60);
        let sign = if offset_mins >= 0 { '+' } else { '-' };
        let abs_mins = offset_mins.unsigned_abs();
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}:{:02}",
            lt.year,
            lt.month,
            lt.day,
            lt.hour,
            lt.minute,
            lt.second,
            sign,
            abs_mins / 60,
            abs_mins % 60
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let days = (secs / 86_400) as i64;
        let rem = secs % 86_400;
        let (y, m, d) = civil_from_days(days);
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            y,
            m,
            d,
            rem / 3600,
            (rem % 3600) / 60,
            rem % 60
        )
    }
}

pub fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(
        ".ugm_write_probe_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn sync_embedded_runtime(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root.join("Backups"))
        .map_err(|e| format!("Не удалось создать папку Backups в {}: {}", root.display(), e))?;

    for asset in EMBEDDED_RUNTIME_ASSETS {
        let mut dest = root.to_path_buf();
        for seg in asset.rel_path.split('/') {
            dest.push(seg);
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Не удалось создать каталог {}: {}",
                    parent.display(),
                    e
                )
            })?;
        }

        let should_write = if !dest.exists() {
            true
        } else if asset.preserve_if_exists {
            false
        } else {
            match std::fs::read(&dest) {
                Ok(existing) => existing.as_slice() != asset.bytes,
                Err(_) => true,
            }
        };

        if should_write {
            std::fs::write(&dest, asset.bytes).map_err(|e| format_fs_write_error(&dest, &e))?;
        }
    }

    let changes = migrate_user_configs_in_place(root)?;
    for ch in changes {
        record_startup_migration_log("info", format!("Автоисправление конфига: {}", ch));
    }

    Ok(())
}

/// Safely upgrades legacy user Config/*.json files (e.g. from v3.5.x / v3.6.0)
/// in place without erasing user-customized service/process selections:
/// - Strips accidental UTF-8 BOMs from Config/*.json
/// - Migrates legacy tuning.json switches to strictly the 3 AAA automation keys
/// - Ensures critical Zapret/WinDivert/anti-cheat services are whitelisted and never blacklisted
/// - Resolves any overlap between services_whitelist.json and services_blacklist.json
/// - Ensures Zapret/winws and core OS shell processes are protected in startup_apps.json
///
/// Returns the list of applied migration descriptions, or `Err` if a required write fails.
pub fn migrate_user_configs_in_place(root: &Path) -> Result<Vec<String>, String> {
    let config_dir = root.join("Config");
    if !config_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut changes = Vec::new();

    let dir_entries = std::fs::read_dir(&config_dir)
        .map_err(|e| format!("Не удалось прочитать каталог '{}': {}", config_dir.display(), e))?;
    let mut json_paths: Vec<PathBuf> = dir_entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("json"))
                .unwrap_or(false)
        })
        .collect();
    json_paths.sort();

    for p in json_paths {
        let bytes = std::fs::read(&p)
            .map_err(|e| format!("Не удалось прочитать '{}': {}", p.display(), e))?;
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            std::fs::write(&p, &bytes[3..]).map_err(|e| format_fs_write_error(&p, &e))?;
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Config/*.json");
            changes.push(format!("удалён UTF-8 BOM из {}", fname));
        }
    }

    let tuning_path = config_dir.join("tuning.json");
    if tuning_path.exists() {
        let raw = std::fs::read_to_string(&tuning_path)
            .map_err(|e| format!("Не удалось прочитать '{}': {}", tuning_path.display(), e))?;
        let trimmed = raw.trim_start_matches('\u{feff}');
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(serde_json::Value::Object(obj)) => {
                let needs_migration = obj.len() != 3
                    || !obj
                        .get("AutoLockTimerInGaming")
                        .map(|v| v.is_boolean())
                        .unwrap_or(false)
                    || !obj
                        .get("AutoPurgeRamInGaming")
                        .map(|v| v.is_boolean())
                        .unwrap_or(false)
                    || obj
                        .get("AutoPurgeRamThresholdMB")
                        .and_then(|v| v.as_u64())
                        .map(|n| {
                            n < MIN_AUTO_PURGE_RAM_THRESHOLD_MB as u64
                                || n > MAX_AUTO_PURGE_RAM_THRESHOLD_MB as u64
                        })
                        .unwrap_or(true);
                if needs_migration {
                    let auto_lock = obj
                        .get("AutoLockTimerInGaming")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    let auto_purge = obj
                        .get("AutoPurgeRamInGaming")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    let threshold_mb = obj
                        .get("AutoPurgeRamThresholdMB")
                        .and_then(|v| {
                            v.as_u64()
                                .map(|n| n.min(u32::MAX as u64) as u32)
                                .or_else(|| {
                                    v.as_i64().map(|n| {
                                        if n <= 0 {
                                            MIN_AUTO_PURGE_RAM_THRESHOLD_MB
                                        } else {
                                            n.min(u32::MAX as i64) as u32
                                        }
                                    })
                                })
                                .or_else(|| v.as_f64().map(|f| f.max(0.0) as u32))
                        })
                        .unwrap_or(DEFAULT_AUTO_PURGE_RAM_THRESHOLD_MB);
                    let normalized = normalize_tuning_config(TuningConfig {
                        auto_lock_timer_in_gaming: auto_lock,
                        auto_purge_ram_in_gaming: auto_purge,
                        auto_purge_ram_threshold_mb: threshold_mb,
                    });
                    write_json_no_bom(&tuning_path, &normalized)?;
                    changes.push(
                        "обновлён tuning.json до актуальной схемы AAA (3 параметра)".to_string(),
                    );
                }
            }
            _ => {
                write_json_no_bom(&tuning_path, &TuningConfig::default())?;
                changes.push(
                    "восстановлен повреждённый tuning.json до параметров AAA по умолчанию"
                        .to_string(),
                );
            }
        }
    }

    const MANDATORY_WHITELIST: &[&str] = &[
        "FACEIT",
        "FACEITService",
        "vgk",
        "vgc",
        "EasyAntiCheat",
        "BEService",
        "Audiosrv",
        "camsvc",
        "CaptureService",
        "cbdhsvc",
        "Apple Mobile Device Service",
        "ProcessGovernor",
        "NgcSvc",
        "NgcCtnrSvc",
        "WbioSrvc",
        "wlidsvc",
        "CredentialEnrollmentManagerUserSvc",
        "TextInputManagementService",
        "zapret",
        "WinDivert",
        "WinDivert14",
    ];
    let wl_path = config_dir.join("services_whitelist.json");
    let bl_path = config_dir.join("services_blacklist.json");
    let mut effective_whitelist: Vec<String> = MANDATORY_WHITELIST
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    if wl_path.exists() {
        let raw = std::fs::read_to_string(&wl_path)
            .map_err(|e| format!("Не удалось прочитать '{}': {}", wl_path.display(), e))?;
        if let Ok(mut wl_val) =
            serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
        {
            if let Some(arr) = wl_val
                .get_mut("ProtectedServices")
                .and_then(|v| v.as_array_mut())
            {
                let mut added_wl: Vec<&str> = Vec::new();
                for req in MANDATORY_WHITELIST {
                    let exists = arr.iter().any(|item| {
                        item.as_str()
                            .map(|s| service_names_match(s, req))
                            .unwrap_or(false)
                    });
                    if !exists {
                        arr.push(serde_json::Value::String((*req).to_string()));
                        added_wl.push(*req);
                    }
                }
                for item in arr.iter() {
                    if let Some(s) = item.as_str() {
                        if !effective_whitelist
                            .iter()
                            .any(|w| service_names_match(w, s))
                        {
                            effective_whitelist.push(s.to_string());
                        }
                    }
                }
                if !added_wl.is_empty() {
                    write_json_no_bom(&wl_path, &wl_val)?;
                    changes.push(format!(
                        "добавлены защищённые службы в services_whitelist.json ({}): {}",
                        added_wl.len(),
                        added_wl.join(", ")
                    ));
                }
            }
        }
    }

    if bl_path.exists() {
        let raw = std::fs::read_to_string(&bl_path)
            .map_err(|e| format!("Не удалось прочитать '{}': {}", bl_path.display(), e))?;
        if let Ok(mut bl_val) =
            serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
        {
            if let Some(arr) = bl_val
                .get_mut("TargetServices")
                .and_then(|v| v.as_array_mut())
            {
                let mut removed_bl: Vec<String> = Vec::new();
                arr.retain(|item| {
                    let name = item
                        .as_str()
                        .or_else(|| item.get("Name").and_then(|n| n.as_str()))
                        .unwrap_or("")
                        .trim();
                    if name.is_empty() {
                        removed_bl.push("<empty>".to_string());
                        return false;
                    }
                    let should_remove = effective_whitelist
                        .iter()
                        .any(|req| service_names_match(req, name));
                    if should_remove {
                        removed_bl.push(name.to_string());
                    }
                    !should_remove
                });
                if !removed_bl.is_empty() {
                    write_json_no_bom(&bl_path, &bl_val)?;
                    changes.push(format!(
                        "исключены защищённые службы из services_blacklist.json ({}): {}",
                        removed_bl.len(),
                        removed_bl.join(", ")
                    ));
                }
            }
        }
    }

    const MANDATORY_PROTECTED_PROCS: &[&str] = &["winws", "winws2", "zapret"];
    const FORBIDDEN_BLACKLIST_PROCS: &[&str] = &[
        "SearchHost",
        "TextInputHost",
        "UltraGamingMode",
        "winws",
        "winws2",
        "zapret",
    ];
    const VRAM_HOG_PRESET_PROCS: &[&str] = &[
        "wallpaper64",
        "wallpaper32",
        "Lively",
        "Overwolf",
        "OverwolfBrowser",
        "Medal",
        "MedalEncoder",
        "NVIDIA Overlay",
        "NvidiaShare",
        "GameBar",
        "GameBarFTServer",
        "brave",
        "opera",
        "vivaldi",
    ];
    let st_path = config_dir.join("startup_apps.json");
    if st_path.exists() {
        let raw = std::fs::read_to_string(&st_path)
            .map_err(|e| format!("Не удалось прочитать '{}': {}", st_path.display(), e))?;
        if let Ok(mut st_val) =
            serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
        {
            let mut removed_st_bl: Vec<String> = Vec::new();
            let mut added_st_prot: Vec<&str> = Vec::new();
            let mut added_vram_bl: Vec<&str> = Vec::new();
            let mut set_vram_preset_ver = false;
            if let Some(bl_arr) = st_val
                .get_mut("BlacklistProcesses")
                .and_then(|v| v.as_array_mut())
            {
                bl_arr.retain(|item| {
                    let clean = strip_exe_suffix(item.as_str().unwrap_or(""));
                    let forbidden = FORBIDDEN_BLACKLIST_PROCS
                        .iter()
                        .any(|forb| forb.eq_ignore_ascii_case(clean));
                    if forbidden {
                        removed_st_bl.push(clean.to_string());
                    }
                    !forbidden
                });
            }
            if let Some(prot_arr) = st_val
                .get_mut("ProtectedStartupNames")
                .and_then(|v| v.as_array_mut())
            {
                for req in MANDATORY_PROTECTED_PROCS {
                    let exists = prot_arr.iter().any(|item| {
                        item.as_str()
                            .map(|s| strip_exe_suffix(s).eq_ignore_ascii_case(req))
                            .unwrap_or(false)
                    });
                    if !exists {
                        prot_arr.push(serde_json::Value::String((*req).to_string()));
                        added_st_prot.push(*req);
                    }
                }
            }
            if st_val.is_object()
                && st_val
                    .get("VramPresetVersion")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    < 1
            {
                let prot_names: Vec<String> = st_val
                    .get("ProtectedStartupNames")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| item.as_str())
                            .map(|s| strip_exe_suffix(s).trim().to_ascii_lowercase())
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(obj) = st_val.as_object_mut() {
                    if !obj.contains_key("BlacklistProcesses") {
                        obj.insert(
                            "BlacklistProcesses".to_string(),
                            serde_json::Value::Array(Vec::new()),
                        );
                    }
                }
                if let Some(bl_arr) = st_val
                    .get_mut("BlacklistProcesses")
                    .and_then(|v| v.as_array_mut())
                {
                    for &proc_name in VRAM_HOG_PRESET_PROCS {
                        let clean = strip_exe_suffix(proc_name).trim();
                        let in_forbidden = FORBIDDEN_BLACKLIST_PROCS
                            .iter()
                            .any(|forb| strip_exe_suffix(forb).eq_ignore_ascii_case(clean));
                        let in_protected = prot_names
                            .iter()
                            .any(|prot| prot.eq_ignore_ascii_case(clean));
                        let already_in_bl = bl_arr.iter().any(|item| {
                            item.as_str()
                                .map(|s| strip_exe_suffix(s).trim().eq_ignore_ascii_case(clean))
                                .unwrap_or(false)
                        });
                        if !in_forbidden
                            && !in_protected
                            && !is_protected_process_name(clean)
                            && !already_in_bl
                        {
                            bl_arr.push(serde_json::Value::String(proc_name.to_string()));
                            added_vram_bl.push(proc_name);
                        }
                    }
                }
                st_val["VramPresetVersion"] = serde_json::json!(1);
                set_vram_preset_ver = true;
            }
            if !removed_st_bl.is_empty() || !added_st_prot.is_empty() || set_vram_preset_ver {
                write_json_no_bom(&st_path, &st_val)?;
                if !removed_st_bl.is_empty() {
                    changes.push(format!(
                        "исключены защищённые процессы из BlacklistProcesses в startup_apps.json: {}",
                        removed_st_bl.join(", ")
                    ));
                }
                if !added_st_prot.is_empty() {
                    changes.push(format!(
                        "добавлены защищённые процессы в ProtectedStartupNames в startup_apps.json: {}",
                        added_st_prot.join(", ")
                    ));
                }
                if !added_vram_bl.is_empty() {
                    changes.push(format!(
                        "добавлен пресет VRAM/GPU-процессов в BlacklistProcesses в startup_apps.json: {}",
                        added_vram_bl.join(", ")
                    ));
                }
            }
        }
    }

    Ok(changes)
}

pub fn ensure_backups_writable(root: &Path) {
    let backups_dir = root.join("Backups");
    let user_quarantine_dir = backups_dir.join("QuarantinedShortcuts").join("User");
    let _ = std::fs::create_dir_all(&user_quarantine_dir);

    #[cfg(target_os = "windows")]
    {
        BACKUPS_ACL_INIT.get_or_init(|| {
            if let Some(icacls) = resolve_system32_binary("icacls.exe") {
                if let Some(path_str) = user_quarantine_dir.to_str() {
                    let mut cmd = Command::new(icacls);
                    cmd.args([path_str, "/grant", "*S-1-5-11:(OI)(CI)M", "/Q"]);
                    cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = cmd.output();
                }
            }
        });
    }
}

pub fn standalone_runtime_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(pf) =
            std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))
        {
            out.push(PathBuf::from(pf).join("UltraGamingMode"));
        } else {
            out.push(PathBuf::from(r"C:\Program Files\UltraGamingMode"));
        }
        if let Some(pd) =
            std::env::var_os("ProgramData").or_else(|| std::env::var_os("ALLUSERSPROFILE"))
        {
            out.push(PathBuf::from(pd).join("UltraGamingMode"));
        } else {
            out.push(PathBuf::from(r"C:\ProgramData\UltraGamingMode"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            out.push(PathBuf::from(&local).join("UltraGamingMode").join("Runtime"));
            out.push(PathBuf::from(local).join("UltraGamingMode"));
        }
    }
    #[cfg(any(debug_assertions, test, not(target_os = "windows")))]
    out.push(std::env::temp_dir().join("UltraGamingMode"));
    out
}

pub fn resolve_runtime_root_fresh() -> PathBuf {
    #[cfg(any(debug_assertions, test))]
    {
        if let Ok(exe) = std::env::current_exe() {
            for ancestor in exe.ancestors().skip(1) {
                if is_dev_repo_root(ancestor) {
                    return ancestor.to_path_buf();
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            for ancestor in cwd.ancestors() {
                if is_dev_repo_root(ancestor) {
                    return ancestor.to_path_buf();
                }
            }
        }
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if is_dev_repo_root(&manifest_dir) {
            return manifest_dir;
        }
    }

    // Clean up any leftover .exe.old or stale ugm_update_* temp staging folders from a prior self-update
    cleanup_stale_update_artifacts();

    // Portable or installed bundle with Config/ beside UltraGamingMode.exe
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("Config").join("services_blacklist.json").exists()
                && is_dir_writable(exe_dir)
            {
                if let Err(e) = sync_embedded_runtime(exe_dir) {
                    record_startup_migration_log(
                        "error",
                        format!("Не удалось обновить ресурсы/конфиги в '{}': {}", exe_dir.display(), e),
                    );
                }
                ensure_backups_writable(exe_dir);
                return exe_dir.to_path_buf();
            }
        }
    }

    // Single-file portable UltraGamingMode.exe or read-only directory:
    // materialize all scripts and configs into a writable candidate.
    for candidate in standalone_runtime_candidates() {
        if std::fs::create_dir_all(&candidate).is_ok()
            && is_dir_writable(&candidate)
            && sync_embedded_runtime(&candidate).is_ok()
        {
            ensure_backups_writable(&candidate);
            return candidate;
        }
    }

    // Last-resort portable directory next to executable if writable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if is_dir_writable(exe_dir) && sync_embedded_runtime(exe_dir).is_ok() {
                ensure_backups_writable(exe_dir);
                return exe_dir.to_path_buf();
            }
        }
    }

    std::env::current_dir().unwrap_or_default()
}

pub fn get_workspace_root() -> PathBuf {
    let root = RUNTIME_ROOT_CACHE
        .get_or_init(resolve_runtime_root_fresh)
        .clone();
    if !is_dev_repo_root(&root) && !root.join("Config").join("services_blacklist.json").exists() {
        let _ = sync_embedded_runtime(&root);
    }
    root
}

pub fn resolve_system32_binary(binary_name: &str) -> Option<PathBuf> {
    std::env::var_os("SystemRoot").map(|sys_root| {
        PathBuf::from(sys_root)
            .join("System32")
            .join(binary_name)
    })
}

pub fn resolve_powershell_exe() -> PathBuf {
    if let Some(sys_root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(sys_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
}

#[cfg(target_os = "windows")]
pub(crate) fn decode_oem_line(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetOEMCP() -> u32;
        fn MultiByteToWideChar(
            code_page: u32,
            dw_flags: u32,
            lp_multi_byte_str: *const u8,
            cb_multi_byte: i32,
            lp_wide_char_str: *mut u16,
            cch_wide_char: i32,
        ) -> i32;
    }
    let len = i32::try_from(bytes.len()).ok()?;
    unsafe {
        let mut cp = GetOEMCP();
        if cp == 0 {
            cp = 866; // fallback OEM CP866
        }
        let needed = MultiByteToWideChar(cp, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0);
        if needed <= 0 {
            return None;
        }
        let mut wide = vec![0u16; needed as usize];
        let written = MultiByteToWideChar(cp, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), needed);
        if written <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&wide[..(written as usize)]))
    }
}

pub fn decode_powershell_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && (bytes.len() - 2) % 2 == 0 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }

    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut lines_out = Vec::new();
    for raw_line in trimmed.split(|&b| b == b'\n') {
        let clean_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if let Ok(utf8) = std::str::from_utf8(clean_line) {
            lines_out.push(utf8.to_string());
        } else {
            #[cfg(target_os = "windows")]
            {
                if let Some(decoded) = decode_oem_line(clean_line) {
                    lines_out.push(decoded);
                    continue;
                }
            }
            lines_out.push(String::from_utf8_lossy(clean_line).into_owned());
        }
    }
    lines_out.join("\n")
}

pub fn normalize_tuning_config(mut cfg: TuningConfig) -> TuningConfig {
    cfg.auto_purge_ram_threshold_mb = cfg
        .auto_purge_ram_threshold_mb
        .clamp(MIN_AUTO_PURGE_RAM_THRESHOLD_MB, MAX_AUTO_PURGE_RAM_THRESHOLD_MB);
    cfg
}

pub fn load_tuning_from_disk(root: &Path) -> TuningConfig {
    let tuning_path = root.join("Config").join("tuning.json");
    if let Ok(raw) = std::fs::read_to_string(&tuning_path) {
        let clean = raw.trim_start_matches('\u{feff}');
        if let Ok(cfg) = serde_json::from_str::<TuningConfig>(clean) {
            return normalize_tuning_config(cfg);
        }
    }
    TuningConfig::default()
}

pub fn write_tuning_to_disk(root: &Path, cfg: &TuningConfig) -> Result<(), String> {
    let config_dir = root.join("Config");
    std::fs::create_dir_all(&config_dir)
        .map_err(|e| format!("Не удалось создать папку Config: {}", e))?;
    let tuning_path = config_dir.join("tuning.json");
    let safe_cfg = normalize_tuning_config(cfg.clone());
    write_json_no_bom(&tuning_path, &safe_cfg)
}

pub fn should_auto_purge_ram(
    mode: &str,
    cfg: &TuningConfig,
    available_ram_mb: u64,
    elapsed_since_last_purge_secs: Option<u64>,
) -> bool {
    if mode != "Gaming" || !cfg.auto_purge_ram_in_gaming {
        return false;
    }
    let threshold = cfg
        .auto_purge_ram_threshold_mb
        .clamp(MIN_AUTO_PURGE_RAM_THRESHOLD_MB, MAX_AUTO_PURGE_RAM_THRESHOLD_MB)
        as u64;
    if available_ram_mb >= threshold {
        return false;
    }
    match elapsed_since_last_purge_secs {
        Some(secs) => secs >= AUTO_PURGE_RAM_COOLDOWN_SECS,
        None => true,
    }
}

pub(crate) fn infer_service_category(name: &str, reason: &str) -> String {
    let n = strip_per_user_service_suffix(name.trim()).to_lowercase();
    let r = reason.to_lowercase();
    if n.starts_with("xbl")
        || n.starts_with("xbox")
        || n == "gamingservices"
        || n == "gamingservicesnet"
        || n == "bcastdvruserservice"
        || n == "clipsvc"
        || n == "licensemanager"
        || n == "appxsvc"
        || r.contains("xbox")
        || r.contains("gamedvr")
        || r.contains("game pass")
        || r.contains("microsoft store")
    {
        "Xbox".to_string()
    } else if n == "wuauserv"
        || n == "bits"
        || n == "dosvc"
        || n == "usosvc"
        || n == "waasmedicsvc"
        || n == "edgeupdate"
        || n == "edgeupdatem"
        || n == "gupdate"
        || n == "gupdatem"
        || n == "googleupdaterservice"
        || n == "installservice"
        || n == "pushtoinstall"
        || n == "trustedinstaller"
        || n == "clicktorunsvc"
        || r.contains("update")
        || r.contains("delivery optimization")
        || r.contains("обновлен")
    {
        "Updates".to_string()
    } else if n == "spooler"
        || n == "printnotify"
        || n == "printworkflowusersvc"
        || n == "printdeviceconfigurationservice"
        || n == "printscanbrokerservice"
        || n == "fax"
        || n == "stisvc"
        || n == "wia"
        || n == "wiarpc"
        || r.contains("print")
        || r.contains("fax")
        || r.contains("scanner")
        || r.contains("печат")
    {
        "Print".to_string()
    } else if n.contains("diag")
        || n.contains("telemetry")
        || n == "dmwappushservice"
        || n == "wersvc"
        || n == "wercplsupport"
        || n == "pcaaloha"
        || n == "pcasvc"
        || n == "dps"
        || n.starts_with("wdi")
        || n == "trkwks"
        || n == "ceip"
        || n == "uhssvc"
        || n == "pla"
        || n == "wmiapsrv"
        || n == "troubleshootingsvc"
        || n == "wuqisvc"
        || n == "wsaifabricsvc"
        || r.contains("telemetry")
        || r.contains("diagnostic")
        || r.contains("error reporting")
        || r.contains("customer experience")
        || r.contains("crash")
    {
        "Telemetry".to_string()
    } else if n == "bthserv"
        || n == "btagservice"
        || n == "bthavctpsvc"
        || n == "bluetoothuserservice"
        || n == "frameserver"
        || n == "frameservermonitor"
        || n == "penservice"
        || n == "sensrsvc"
        || n.starts_with("sensor")
        || n.starts_with("devicepicker")
        || n.starts_with("devicesflow")
        || n.starts_with("deviceassociation")
        || n == "camsvc"
        || r.contains("bluetooth")
        || r.contains("camera")
        || r.contains("webcam")
        || r.contains("sensor")
        || r.contains("hid")
        || r.contains("imaging")
    {
        "Devices".to_string()
    } else if n == "termservice"
        || n == "umrdpservice"
        || n == "sessionenv"
        || n == "hvhost"
        || n.starts_with("vmic")
        || n == "winrm"
        || n == "remoteaccess"
        || n == "remoteregistry"
        || n == "msiscsi"
        || n == "snmptrap"
        || n == "rpclocator"
        || r.contains("remote desktop")
        || r.contains("hyper-v")
        || r.contains("rdp")
        || r.contains("remote")
    {
        "Remote".to_string()
    } else if n == "wlansvc"
        || n == "wwansvc"
        || n == "icssvc"
        || n == "rasman"
        || n == "rasauto"
        || n == "ikeext"
        || n == "policyagent"
        || n == "wfdsconmgrsvc"
        || n == "wcncsvc"
        || n.starts_with("lanman")
        || n == "sharedaccess"
        || n == "alg"
        || n == "lmhosts"
        || n == "netlogon"
        || n == "ssdpsrv"
        || n == "upnphost"
        || n == "fdrespub"
        || n == "fdphost"
        || n == "iphlpsvc"
        || n == "lltdsvc"
        || n == "workfolderssvc"
        || n == "cscservice"
        || n == "peerdistsvc"
        || r.contains("network")
        || r.contains("wifi")
        || r.contains("wi-fi")
        || r.contains("wlan")
        || r.contains("routing")
        || r.contains("discovery")
        || r.contains("sharing")
        || r.contains("smb")
        || r.contains("netbios")
        || r.contains("upnp")
        || r.contains("ipv6")
        || r.contains("vpn")
        || r.contains("hotspot")
    {
        "Network".to_string()
    } else {
        "System".to_string()
    }
}

pub fn invalidate_active_state_cache() {
    if let Ok(mut guard) = ACTIVE_STATE_CACHE.lock() {
        *guard = None;
    }
}

pub(crate) fn read_cached_active_state(root: &Path) -> Option<CachedActiveState> {
    let active_state_path = root.join("Backups").join("active_state.json");
    let meta = std::fs::metadata(&active_state_path).ok()?;
    let modified = meta.modified().ok();
    let len = meta.len();

    if let Ok(guard) = ACTIVE_STATE_CACHE.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == active_state_path && cached.modified == modified && cached.len == len {
                return Some(cached.clone());
            }
        }
    }

    let content = std::fs::read_to_string(&active_state_path).ok()?;
    let clean = content.trim_start_matches('\u{feff}');
    let json = serde_json::from_str::<serde_json::Value>(clean).ok()?;

    let mode = match json.get("State").and_then(|v| v.as_str()) {
        Some("GameMode_Active") | Some("Gaming") => "Gaming".to_string(),
        Some("Armed") => "Armed".to_string(),
        Some("Restoring_SystemDone") | Some("Restoring_UserDone") => "RestoringPending".to_string(),
        _ => "Normal".to_string(),
    };
    let active_since = if mode == "Gaming" || mode == "Armed" || mode == "RestoringPending" {
        json.get("Timestamp")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    } else {
        None
    };

    let hw = json.get("HardwareProfile");
    let state_cpu = hw
        .and_then(|h| h.get("CpuName"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let state_gpu = hw
        .and_then(|h| h.get("GpuName"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let state_ram_gb = hw
        .and_then(|h| h.get("TotalRamGB"))
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0);

    let mut localized_service_names = std::collections::HashMap::new();
    if let Some(svcs) = json.get("Services").and_then(|v| v.as_array()) {
        for s in svcs {
            let s_name = s.get("Name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let s_disp = s
                .get("DisplayName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !s_name.is_empty() && !s_disp.is_empty() {
                localized_service_names.insert(s_name.to_lowercase(), s_disp.to_string());
            }
        }
    }

    let parsed = CachedActiveState {
        path: active_state_path,
        modified,
        len,
        mode,
        active_since,
        state_cpu,
        state_gpu,
        state_ram_gb,
        localized_service_names,
    };

    if let Ok(mut guard) = ACTIVE_STATE_CACHE.lock() {
        *guard = Some(parsed.clone());
    }
    Some(parsed)
}

pub fn read_current_mode_fast(root: &Path) -> String {
    read_cached_active_state(root)
        .map(|s| s.mode)
        .unwrap_or_else(|| "Normal".to_string())
}

#[derive(Deserialize)]
struct DescriptionsDoc<T> {
    #[serde(rename = "Descriptions", default)]
    descriptions: std::collections::HashMap<String, T>,
}

struct CachedDescriptions<T> {
    path: Option<PathBuf>,
    modified: Option<std::time::SystemTime>,
    len: u64,
    use_embedded: bool,
    map: std::collections::HashMap<String, T>,
}

pub(crate) const DEFAULT_SERVICES_BLACKLIST_BYTES: &[u8] =
    include_bytes!("../../Config/services_blacklist.json");

fn deserialize_blacklist_items<'de, D>(
    deserializer: D,
) -> Result<Vec<BlacklistServiceItem>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw_items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let mut items = Vec::with_capacity(raw_items.len());
    let mut skipped = 0usize;
    for (idx, val) in raw_items.into_iter().enumerate() {
        match serde_json::from_value::<BlacklistServiceItem>(val) {
            Ok(mut item) => {
                let trimmed_name = item.name.trim();
                if trimmed_name.is_empty() {
                    skipped += 1;
                    record_startup_migration_log(
                        "warn",
                        format!(
                            "services_blacklist.json: пропущен элемент TargetServices[{}] с пустым Name",
                            idx
                        ),
                    );
                    continue;
                }
                if trimmed_name.len() != item.name.len() {
                    item.name = trimmed_name.to_string();
                }
                items.push(item);
            }
            Err(err) => {
                skipped += 1;
                record_startup_migration_log(
                    "warn",
                    format!(
                        "services_blacklist.json: пропущен некорректный элемент TargetServices[{}]: {}",
                        idx, err
                    ),
                );
            }
        }
    }
    if skipped > 0 {
        record_startup_migration_log(
            "warn",
            format!(
                "services_blacklist.json: пропущено некорректных элементов TargetServices: {} (загружено: {})",
                skipped,
                items.len()
            ),
        );
    }
    Ok(items)
}

fn deserialize_whitelist_items<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw_items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let mut items = Vec::with_capacity(raw_items.len());
    let mut skipped = 0usize;
    for (idx, val) in raw_items.into_iter().enumerate() {
        match serde_json::from_value::<String>(val) {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    skipped += 1;
                    record_startup_migration_log(
                        "warn",
                        format!(
                            "services_whitelist.json: пропущен пустой элемент ProtectedServices[{}]",
                            idx
                        ),
                    );
                    continue;
                }
                items.push(trimmed.to_string());
            }
            Err(err) => {
                skipped += 1;
                record_startup_migration_log(
                    "warn",
                    format!(
                        "services_whitelist.json: пропущен некорректный элемент ProtectedServices[{}]: {}",
                        idx, err
                    ),
                );
            }
        }
    }
    if skipped > 0 {
        record_startup_migration_log(
            "warn",
            format!(
                "services_whitelist.json: пропущено некорректных элементов ProtectedServices: {} (загружено: {})",
                skipped,
                items.len()
            ),
        );
    }
    Ok(items)
}

#[derive(Deserialize)]
pub(crate) struct BlacklistDoc {
    #[serde(rename = "TargetServices", deserialize_with = "deserialize_blacklist_items")]
    pub(crate) target_services: Vec<BlacklistServiceItem>,
}

#[derive(Deserialize)]
pub(crate) struct WhitelistDoc {
    #[serde(rename = "ProtectedServices", deserialize_with = "deserialize_whitelist_items")]
    pub(crate) protected_services: Vec<String>,
}

static SERVICE_DESC_CACHE: Mutex<Option<CachedDescriptions<ServiceDescriptionEntry>>> =
    Mutex::new(None);
static PROCESS_DESC_CACHE: Mutex<Option<CachedDescriptions<ProcessDescriptionEntry>>> =
    Mutex::new(None);

fn load_descriptions_cached<T, F>(
    cache: &Mutex<Option<CachedDescriptions<T>>>,
    root: Option<&Path>,
    filename: &str,
    embedded: &[u8],
    normalize_key: F,
) -> std::collections::HashMap<String, T>
where
    T: Clone + Default + serde::de::DeserializeOwned,
    F: Fn(&str) -> String,
{
    let disk_path = root.map(|r| r.join("Config").join(filename));
    let (modified, len, use_embedded) = match disk_path.as_ref().and_then(|p| std::fs::metadata(p).ok()) {
        Some(meta) => (meta.modified().ok(), meta.len(), false),
        None => (None, 0, true),
    };

    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == disk_path
                && cached.modified == modified
                && cached.len == len
                && cached.use_embedded == use_embedded
            {
                return cached.map.clone();
            }
        }
    }

    let (parsed_map, actual_embedded) = if !use_embedded {
        if let Some(ref p) = disk_path {
            if let Ok(raw) = std::fs::read_to_string(p) {
                let doc = serde_json::from_str::<DescriptionsDoc<T>>(raw.trim_start_matches('\u{feff}'))
                    .map(|d| d.descriptions)
                    .unwrap_or_default();
                (doc, false)
            } else {
                let raw = String::from_utf8_lossy(embedded);
                let doc = serde_json::from_str::<DescriptionsDoc<T>>(raw.trim_start_matches('\u{feff}'))
                    .map(|d| d.descriptions)
                    .unwrap_or_default();
                (doc, true)
            }
        } else {
            (std::collections::HashMap::new(), true)
        }
    } else {
        let raw = String::from_utf8_lossy(embedded);
        let doc = serde_json::from_str::<DescriptionsDoc<T>>(raw.trim_start_matches('\u{feff}'))
            .map(|d| d.descriptions)
            .unwrap_or_default();
        (doc, true)
    };

    let mut out = std::collections::HashMap::with_capacity(parsed_map.len());
    for (k, v) in parsed_map {
        out.insert(normalize_key(&k), v);
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedDescriptions {
            path: disk_path,
            modified: if actual_embedded { None } else { modified },
            len: if actual_embedded { 0 } else { len },
            use_embedded: actual_embedded,
            map: out.clone(),
        });
    }
    out
}

pub(crate) fn load_service_descriptions_map_opt(
    root: Option<&Path>,
) -> std::collections::HashMap<String, ServiceDescriptionEntry> {
    load_descriptions_cached(
        &SERVICE_DESC_CACHE,
        root,
        "service_descriptions.json",
        include_bytes!("../../Config/service_descriptions.json"),
        |k| k.to_lowercase(),
    )
}

pub fn load_service_descriptions_map(
    root: &Path,
) -> std::collections::HashMap<String, ServiceDescriptionEntry> {
    load_service_descriptions_map_opt(Some(root))
}

pub fn lookup_service_description<'a>(
    map: &'a std::collections::HashMap<String, ServiceDescriptionEntry>,
    service_name: &str,
) -> Option<&'a ServiceDescriptionEntry> {
    let trimmed = service_name.trim();
    let lower = trimmed.to_lowercase();
    if let Some(entry) = map.get(&lower) {
        return Some(entry);
    }
    let canon = canonical_service_name(trimmed).to_lowercase();
    map.get(&canon)
}

pub(crate) fn load_process_descriptions_map_opt(
    root: Option<&Path>,
) -> std::collections::HashMap<String, ProcessDescriptionEntry> {
    load_descriptions_cached(
        &PROCESS_DESC_CACHE,
        root,
        "process_descriptions.json",
        include_bytes!("../../Config/process_descriptions.json"),
        |k| strip_exe_suffix(k).to_lowercase(),
    )
}

pub fn load_process_descriptions_map(
    root: &Path,
) -> std::collections::HashMap<String, ProcessDescriptionEntry> {
    load_process_descriptions_map_opt(Some(root))
}

pub fn lookup_process_description<'a>(
    map: &'a std::collections::HashMap<String, ProcessDescriptionEntry>,
    process_name: &str,
) -> Option<&'a ProcessDescriptionEntry> {
    let clean = strip_exe_suffix(process_name).trim().to_lowercase();
    if clean.is_empty() {
        return None;
    }
    map.get(&clean)
}

pub(crate) fn get_cached_hw_static_lang(lang: AppLanguage) -> (&'static str, &'static str) {
    let hw = HW_STATIC_CACHE.get_or_init(|| {
        #[cfg(target_os = "windows")]
        let cpu = win_hw::detect_cpu_name().unwrap_or_default();
        #[cfg(not(target_os = "windows"))]
        let cpu = "Processor".to_string();

        #[cfg(target_os = "windows")]
        let gpu = win_hw::detect_gpu_name().unwrap_or_default();
        #[cfg(not(target_os = "windows"))]
        let gpu = "Graphics Adapter".to_string();

        CachedHardwareStatic { cpu, gpu }
    });
    let cpu = if hw.cpu.trim().is_empty() {
        tr(lang, "Unknown Processor", "Неизвестный процессор")
    } else {
        hw.cpu.as_str()
    };
    let gpu = if hw.gpu.trim().is_empty() {
        tr(lang, "Graphics Adapter", "Видеоадаптер")
    } else {
        hw.gpu.as_str()
    };
    (cpu, gpu)
}

pub fn read_system_status_sync_lang(lang: AppLanguage) -> Result<SystemStatus, String> {
    let root = get_workspace_root();
    let (hw_cpu, hw_gpu) = get_cached_hw_static_lang(lang);

    let mut mode = "Normal".to_string();
    let mut active_since: Option<String> = None;
    let mut cpu = hw_cpu.to_string();
    let mut gpu = hw_gpu.to_string();

    #[cfg(target_os = "windows")]
    let mut ram = win_hw::detect_ram_gb_lang(lang)
        .unwrap_or_else(|| tr(lang, "RAM", "ОЗУ").to_string());
    #[cfg(not(target_os = "windows"))]
    let mut ram = tr(lang, "RAM", "ОЗУ").to_string();

    if let Some(cached) = read_cached_active_state(&root) {
        mode = cached.mode;
        active_since = cached.active_since;
        if let Some(c) = cached.state_cpu {
            cpu = c;
        }
        if let Some(g) = cached.state_gpu {
            gpu = g;
        }
        if ram == "ОЗУ" || ram == "RAM" {
            if let Some(r) = cached.state_ram_gb {
                ram = match lang {
                    AppLanguage::En => format!("{:.0} GB RAM", r),
                    AppLanguage::Ru => format!("{:.0} ГБ ОЗУ", r),
                };
            }
        }
    }

    let profile = "aaa".to_string();

    #[cfg(target_os = "windows")]
    let display = win_hw::detect_display_summary_lang(lang);
    #[cfg(not(target_os = "windows"))]
    let display = tr(lang, "Primary Display", "Основной дисплей").to_string();

    #[cfg(target_os = "windows")]
    let dpc_latency = win_hw::detect_dpc_status_lang(lang);
    #[cfg(not(target_os = "windows"))]
    let dpc_latency = tr(lang, "Threaded DPC", "Потоковый DPC").to_string();

    #[cfg(target_os = "windows")]
    let mpo_status = win_hw::detect_mpo_status_lang(lang);
    #[cfg(not(target_os = "windows"))]
    let mpo_status = tr(lang, "Default", "Штатный").to_string();

    let is_locked = TIMER_LOCKED.load(Ordering::SeqCst);
    let timer_resolution = timer::query_timer_resolution()
        .map(|ms| {
            if is_locked {
                match lang {
                    AppLanguage::En => format!("{:.3} ms (Locked)", ms),
                    AppLanguage::Ru => format!("{:.3} мс (зафиксировано)", ms),
                }
            } else {
                match lang {
                    AppLanguage::En => format!("{:.3} ms", ms),
                    AppLanguage::Ru => format!("{:.3} мс", ms),
                }
            }
        })
        .or_else(|| {
            Some(if is_locked {
                tr(lang, "0.500 ms (Locked)", "0.500 мс (зафиксировано)").into()
            } else {
                tr(lang, "1.000 ms (Default)", "1.000 мс (штатный)").into()
            })
        });

    Ok(SystemStatus {
        mode,
        profile,
        hardware: HardwareInfo {
            cpu,
            gpu,
            ram,
            display,
            dpc_latency,
            mpo_status,
            timer_resolution,
        },
        active_since,
    })
}

pub fn read_system_status_sync() -> Result<SystemStatus, String> {
    read_system_status_sync_lang(AppLanguage::Ru)
}

pub fn read_tuning_config_sync() -> Result<TuningConfig, String> {
    let root = get_workspace_root();
    Ok(load_tuning_from_disk(&root))
}

pub fn should_trigger_live_tuning(raw_state: &str) -> bool {
    let clean_state = raw_state.trim_start_matches('\u{feff}');
    if let Ok(state_val) = serde_json::from_str::<serde_json::Value>(clean_state) {
        if let Some(state_str) = state_val.get("State").and_then(|v| v.as_str()) {
            return state_str == "Armed" || state_str == "GameMode_Active";
        }
    }
    false
}

pub fn write_tuning_config_sync(config: TuningConfig) -> Result<TuningConfig, String> {
    let root = get_workspace_root();
    let normalized = normalize_tuning_config(config);
    write_tuning_to_disk(&root, &normalized)?;
    Ok(normalized)
}

pub fn read_services_lists_from_root(
    root: &Path,
    include_live_status: bool,
) -> Result<ServicesLists, String> {
    let bl_path = root.join("Config").join("services_blacklist.json");
    let wl_path = root.join("Config").join("services_whitelist.json");

    let localized_names = read_cached_active_state(root)
        .map(|s| s.localized_service_names)
        .unwrap_or_default();
    let desc_map = load_service_descriptions_map(root);

    #[cfg(target_os = "windows")]
    let live_map = if include_live_status {
        win_hw::enumerate_live_services()
    } else {
        std::collections::HashMap::new()
    };
    #[cfg(not(target_os = "windows"))]
    let live_map: std::collections::HashMap<String, (String, String, String)> =
        std::collections::HashMap::new();

    let raw_bl = std::fs::read_to_string(&bl_path).map_err(|e| {
        format!(
            "Не удалось прочитать список служб ({}): {}",
            bl_path.display(),
            e
        )
    })?;
    let doc_bl: BlacklistDoc =
        serde_json::from_str(raw_bl.trim_start_matches('\u{feff}')).map_err(|e| {
            format!(
                "Ошибка разбора списка служб ({}): {}",
                bl_path.display(),
                e
            )
        })?;

    let live_by_canon: std::collections::HashMap<String, &(String, String, String)> = live_map
        .values()
        .map(|v| (canonical_service_name(&v.0).to_lowercase(), v))
        .collect();
    #[cfg(target_os = "windows")]
    let live_start_types: std::collections::HashMap<String, String> = if include_live_status {
        live_map
            .iter()
            .map(|(k, (orig_name, _, _))| (k.clone(), win_hw::read_service_start_type(orig_name)))
            .collect()
    } else {
        std::collections::HashMap::new()
    };

    let find_live_entry = |svc_name: &str| -> Option<&(String, String, String)> {
        let trimmed = svc_name.trim();
        let lower = trimmed.to_lowercase();
        if let Some(exact) = live_map.get(&lower) {
            return Some(exact);
        }
        let target_canon = canonical_service_name(trimmed).to_lowercase();
        live_by_canon.get(&target_canon).copied()
    };

    let mut blacklist: Vec<BlacklistServiceItem> = Vec::with_capacity(doc_bl.target_services.len());
    let mut bl_category_map: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(doc_bl.target_services.len());
    for mut parsed in doc_bl.target_services {
        let name_lower = parsed.name.trim().to_lowercase();
        let canon_lower = canonical_service_name(&parsed.name).to_lowercase();
        #[cfg(target_os = "windows")]
        if include_live_status {
            let mut matched_live_key: Option<String> = None;
            if let Some((orig_name, status, scm_disp)) = find_live_entry(&parsed.name) {
                matched_live_key = Some(orig_name.to_lowercase());
                if parsed.status.trim().is_empty() {
                    parsed.status = status.clone();
                }
                if parsed.display_name.trim().is_empty() && !scm_disp.trim().is_empty() {
                    parsed.display_name = scm_disp.trim().to_string();
                }
            } else if parsed.status.trim().is_empty() {
                parsed.status = "NotInstalled".to_string();
            }
            if parsed.start_type.trim().is_empty() {
                if let Some(ref live_key) = matched_live_key {
                    parsed.start_type = live_start_types
                        .get(live_key)
                        .cloned()
                        .unwrap_or_default();
                } else {
                    parsed.start_type = win_hw::read_service_start_type(&parsed.name);
                }
            }
        }

        if parsed.display_name.trim().is_empty() {
            if let Some(loc) = localized_names.get(&name_lower) {
                parsed.display_name = loc.clone();
            } else {
                parsed.display_name = parsed.reason.clone();
            }
        }
        if parsed.category.trim().is_empty() {
            parsed.category = infer_service_category(&parsed.name, &parsed.reason);
        }
        let is_core = is_immutable_core_service(&parsed.name);
        if let Some(desc) = desc_map
            .get(&name_lower)
            .or_else(|| desc_map.get(&canon_lower))
        {
            if parsed.summary_ru.trim().is_empty() {
                parsed.summary_ru = desc.summary_ru.clone();
            }
            if parsed.summary_en.trim().is_empty() {
                parsed.summary_en = if !desc.summary_en.trim().is_empty() {
                    desc.summary_en.clone()
                } else {
                    parsed.reason.clone()
                };
            }
            if parsed.can_disable_hint.trim().is_empty() {
                parsed.can_disable_hint = desc.can_disable_ru.clone();
            }
            if parsed.can_disable_hint_en.trim().is_empty() {
                parsed.can_disable_hint_en = desc.can_disable_en.clone();
            }
            parsed.safety_level = normalize_safety_level(&desc.safety_level, is_core);
        } else {
            if parsed.summary_en.trim().is_empty() {
                parsed.summary_en = parsed.reason.clone();
            }
            parsed.safety_level = normalize_safety_level(&parsed.safety_level, is_core);
        }
        bl_category_map.insert(canon_lower, parsed.category.clone());
        blacklist.push(parsed);
    }

    let raw_wl = std::fs::read_to_string(&wl_path).map_err(|e| {
        format!(
            "Не удалось прочитать белый список служб ({}): {}",
            wl_path.display(),
            e
        )
    })?;
    let doc_wl: WhitelistDoc =
        serde_json::from_str(raw_wl.trim_start_matches('\u{feff}')).map_err(|e| {
            format!(
                "Ошибка разбора белого списка ({}): {}",
                wl_path.display(),
                e
            )
        })?;

    let mut whitelist: Vec<String> = Vec::with_capacity(doc_wl.protected_services.len());
    let mut whitelist_descriptions = std::collections::HashMap::new();
    let mut whitelist_items: Vec<WhitelistServiceItem> =
        Vec::with_capacity(doc_wl.protected_services.len());

    for s in doc_wl.protected_services {
        let s_lower = s.trim().to_lowercase();
        let s_canon = canonical_service_name(&s).to_lowercase();
        let desc = desc_map.get(&s_lower).or_else(|| desc_map.get(&s_canon));
        if let Some(d) = desc {
            whitelist_descriptions.insert(s.clone(), d.clone());
        }
        let (status, scm_disp) = if include_live_status {
            if let Some((_orig, st, disp)) = find_live_entry(&s) {
                (st.clone(), disp.trim().to_string())
            } else {
                ("NotInstalled".to_string(), String::new())
            }
        } else {
            (String::new(), String::new())
        };
        let display_name = if !scm_disp.is_empty() {
            scm_disp
        } else if let Some(loc) = localized_names.get(&s_lower) {
            loc.clone()
        } else {
            s.clone()
        };
        let is_core = is_immutable_core_service(&s);
        let summary_ru = desc.map(|d| d.summary_ru.clone()).unwrap_or_default();
        let summary_en = desc.map(|d| d.summary_en.clone()).unwrap_or_default();
        let can_disable_hint = desc.map(|d| d.can_disable_ru.clone()).unwrap_or_default();
        let can_disable_hint_en = desc.map(|d| d.can_disable_en.clone()).unwrap_or_default();
        let safety_level = normalize_safety_level(
            desc.map(|d| d.safety_level.as_str()).unwrap_or("protected"),
            is_core,
        );
        whitelist_items.push(WhitelistServiceItem {
            name: s.clone(),
            display_name,
            status,
            is_core_locked: is_core,
            summary_ru,
            summary_en,
            can_disable_hint,
            can_disable_hint_en,
            safety_level,
        });
        whitelist.push(s);
    }

    let wl_exact: std::collections::HashSet<String> = whitelist
        .iter()
        .map(|w| w.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let wl_canon: std::collections::HashSet<String> = whitelist
        .iter()
        .map(|w| canonical_service_name(w).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let bl_exact: std::collections::HashSet<String> = blacklist
        .iter()
        .map(|b| b.name.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let bl_canon: std::collections::HashSet<String> = blacklist
        .iter()
        .map(|b| canonical_service_name(&b.name).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let in_whitelist_keys = |exact: &str, canon: &str| -> bool {
        !exact.is_empty() && (wl_exact.contains(exact) || wl_canon.contains(canon))
    };
    let in_blacklist_keys = |exact: &str, canon: &str| -> bool {
        !exact.is_empty() && (bl_exact.contains(exact) || bl_canon.contains(canon))
    };

    let mut all_installed_services: Vec<InstalledServiceItem> = Vec::new();
    if include_live_status {
        let mut live_keys: Vec<(String, String, String)> = Vec::with_capacity(live_map.len());
        #[cfg(target_os = "windows")]
        let mut missing_names: Vec<String> = Vec::new();

        for (map_key, (orig_name, _, _)) in &live_map {
            let orig_lower = orig_name.trim().to_lowercase();
            let canon_lower = canonical_service_name(orig_name).to_lowercase();
            #[cfg(target_os = "windows")]
            if !desc_map.contains_key(&orig_lower) && !desc_map.contains_key(&canon_lower) {
                missing_names.push(orig_name.clone());
            }
            live_keys.push((map_key.clone(), orig_lower, canon_lower));
        }

        #[cfg(target_os = "windows")]
        let scm_desc_fallback = win_hw::read_service_scm_descriptions(&missing_names);
        #[cfg(not(target_os = "windows"))]
        let scm_desc_fallback: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();

        all_installed_services.reserve(live_keys.len());
        for (map_key, orig_lower, canon_lower) in live_keys {
            let Some((orig_name, status, scm_disp)) = live_map.get(&map_key) else {
                continue;
            };
            let is_core = is_immutable_core_service(orig_name);
            let wl_hit = in_whitelist_keys(&orig_lower, &canon_lower);
            let bl_hit = in_blacklist_keys(&orig_lower, &canon_lower);
            let membership = if is_core {
                "core"
            } else if wl_hit {
                "whitelist"
            } else if bl_hit {
                "blacklist"
            } else {
                "none"
            }
            .to_string();
            let disable_in_gaming = !is_core && !wl_hit && bl_hit;

            let disp = if scm_disp.trim().is_empty() {
                orig_name.clone()
            } else {
                scm_disp.trim().to_string()
            };
            let cat = bl_category_map
                .get(&orig_lower)
                .or_else(|| bl_category_map.get(&canon_lower))
                .cloned()
                .unwrap_or_else(|| infer_service_category(orig_name, &disp));
            let desc = desc_map
                .get(&orig_lower)
                .or_else(|| desc_map.get(&canon_lower));
            let summary_ru = if let Some(d) = desc.filter(|d| !d.summary_ru.trim().is_empty()) {
                d.summary_ru.clone()
            } else if let Some(scm_d) = scm_desc_fallback.get(&orig_lower) {
                scm_d.clone()
            } else {
                format!("Служба Windows или стороннего ПО («{}»).", disp)
            };
            let summary_en = if let Some(d) = desc.filter(|d| !d.summary_en.trim().is_empty()) {
                d.summary_en.clone()
            } else if let Some(scm_d) = scm_desc_fallback.get(&orig_lower) {
                scm_d.clone()
            } else {
                format!("Windows or third-party service (\"{}\").", disp)
            };
            let can_disable_hint = if let Some(d) =
                desc.filter(|d| !d.can_disable_ru.trim().is_empty())
            {
                d.can_disable_ru.clone()
            } else if is_core {
                "Критическая служба ядра Windows — отключать нельзя.".to_string()
            } else {
                "Редкая или сторонняя служба. Отключайте в Gaming Mode, только если уверены, что она не нужна во время игры.".to_string()
            };
            let can_disable_hint_en = if let Some(d) =
                desc.filter(|d| !d.can_disable_en.trim().is_empty())
            {
                d.can_disable_en.clone()
            } else if is_core {
                "Critical Windows core service — cannot be disabled.".to_string()
            } else {
                "Rare or third-party service. Disable in Gaming Mode only if unused while gaming.".to_string()
            };
            let safety_level = normalize_safety_level(
                desc.map(|d| d.safety_level.as_str()).unwrap_or("optional"),
                is_core,
            );
            #[cfg(target_os = "windows")]
            let start_type = live_start_types.get(&map_key).cloned().unwrap_or_default();
            #[cfg(not(target_os = "windows"))]
            let start_type = String::new();

            all_installed_services.push(InstalledServiceItem {
                name: orig_name.clone(),
                display_name: disp,
                status: status.clone(),
                start_type,
                category: cat,
                membership,
                is_core_locked: is_core,
                disable_in_gaming,
                summary_ru,
                summary_en,
                can_disable_hint,
                can_disable_hint_en,
                safety_level,
            });
        }
        all_installed_services.sort_by_cached_key(|a| {
            (
                if a.status == "Running" { 0u8 } else { 1u8 },
                a.display_name.to_lowercase(),
                a.name.to_lowercase(),
            )
        });
    }

    #[cfg(target_os = "windows")]
    let wifi_active = if include_live_status
        && live_map
            .get("wlansvc")
            .map(|v| v.1 == "Running")
            .unwrap_or(false)
    {
        win_hw::is_wifi_connected()
    } else {
        false
    };
    #[cfg(not(target_os = "windows"))]
    let wifi_active = false;

    let feature_packs: Vec<ServiceFeaturePack> = SERVICE_FEATURE_PACKS
        .iter()
        .map(|p| {
            let keep_enabled = p.services.iter().all(|s| {
                let exact = s.trim().to_lowercase();
                let canon = canonical_service_name(s).to_lowercase();
                in_whitelist_keys(&exact, &canon) && !in_blacklist_keys(&exact, &canon)
            });
            ServiceFeaturePack {
                id: p.id.to_string(),
                title: p.title_ru.to_string(),
                title_en: p.title_en.to_string(),
                description: p.description_ru.to_string(),
                description_en: p.description_en.to_string(),
                keep_enabled_in_game: keep_enabled,
                services: p.services.iter().map(|s| (*s).to_string()).collect(),
            }
        })
        .collect();

    Ok(ServicesLists {
        blacklist,
        whitelist,
        whitelist_descriptions,
        whitelist_items,
        all_installed_services,
        wifi_active,
        feature_packs,
    })
}

pub fn apply_service_feature_pack_in_root(
    root: &Path,
    pack_id: &str,
    keep_enabled_in_game: bool,
    include_live_status: bool,
) -> Result<ServicesLists, String> {
    let pack = SERVICE_FEATURE_PACKS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(pack_id.trim()))
        .ok_or_else(|| format!("Неизвестный пакет функций служб: '{}'", pack_id))?;

    let bl_path = root.join("Config").join("services_blacklist.json");
    let wl_path = root.join("Config").join("services_whitelist.json");
    let desc_map = load_service_descriptions_map(root);

    let raw_bl = std::fs::read_to_string(&bl_path)
        .map_err(|e| format!("Не удалось прочитать {}: {}", bl_path.display(), e))?;
    let mut doc_bl: serde_json::Value =
        serde_json::from_str(raw_bl.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Ошибка разбора {}: {}", bl_path.display(), e))?;

    let raw_wl = std::fs::read_to_string(&wl_path)
        .map_err(|e| format!("Не удалось прочитать {}: {}", wl_path.display(), e))?;
    let mut doc_wl: serde_json::Value =
        serde_json::from_str(raw_wl.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Ошибка разбора {}: {}", wl_path.display(), e))?;

    let wl_arr = doc_wl
        .get_mut("ProtectedServices")
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| "Отсутствует массив ProtectedServices".to_string())?;

    if keep_enabled_in_game {
        for &svc in pack.services {
            if !wl_arr
                .iter()
                .filter_map(|v| v.as_str())
                .any(|s| service_names_match(s, svc))
            {
                wl_arr.push(serde_json::Value::String(svc.to_string()));
            }
        }
        if let Some(bl_arr) = doc_bl
            .get_mut("TargetServices")
            .and_then(|v| v.as_array_mut())
        {
            bl_arr.retain(|item| {
                let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("");
                !pack.services.iter().any(|s| service_names_match(s, name))
            });
        }
    } else {
        wl_arr.retain(|v| {
            let Some(name) = v.as_str() else { return true };
            if is_immutable_core_service(name) {
                return true;
            }
            !pack.services.iter().any(|s| service_names_match(s, name))
        });

        let bl_arr = doc_bl
            .get_mut("TargetServices")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Отсутствует массив TargetServices".to_string())?;

        for &svc in pack.services {
            if is_immutable_core_service(svc) {
                continue;
            }
            let exists = bl_arr.iter().any(|item| {
                item.get("Name")
                    .and_then(|v| v.as_str())
                    .map(|n| service_names_match(n, svc))
                    .unwrap_or(false)
            });
            if !exists {
                let reason = lookup_service_description(&desc_map, svc)
                    .map(|d| d.summary_ru.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| pack.description_ru.to_string());
                let cat = infer_service_category(svc, &reason);
                let mut map = serde_json::Map::new();
                map.insert("Name".into(), serde_json::Value::String(svc.to_string()));
                map.insert("Category".into(), serde_json::Value::String(cat));
                map.insert("Reason".into(), serde_json::Value::String(reason));
                bl_arr.push(serde_json::Value::Object(map));
            }
        }
    }

    write_json_no_bom(&wl_path, &doc_wl)?;
    write_json_no_bom(&bl_path, &doc_bl)?;
    read_services_lists_from_root(root, include_live_status)
}

pub fn read_services_lists_sync() -> Result<ServicesLists, String> {
    let root = get_workspace_root();
    read_services_lists_from_root(&root, cfg!(target_os = "windows"))
}

fn count_disabled_services_target(doc_bl: &BlacklistDoc, doc_wl: &WhitelistDoc) -> usize {
    let wl_exact: std::collections::HashSet<String> = doc_wl
        .protected_services
        .iter()
        .map(|w| w.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let wl_canon: std::collections::HashSet<String> = doc_wl
        .protected_services
        .iter()
        .map(|w| canonical_service_name(w).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    doc_bl
        .target_services
        .iter()
        .filter(|b| {
            let exact = b.name.trim().to_lowercase();
            let canon = canonical_service_name(&b.name).to_lowercase();
            !is_immutable_core_service(&b.name)
                && (exact.is_empty()
                    || (!wl_exact.contains(&exact) && !wl_canon.contains(&canon)))
        })
        .count()
}

fn default_disabled_services_count() -> usize {
    let raw = String::from_utf8_lossy(DEFAULT_SERVICES_BLACKLIST_BYTES);
    serde_json::from_str::<BlacklistDoc>(raw.trim_start_matches('\u{feff}'))
        .map(|doc| {
            doc.target_services
                .iter()
                .filter(|b| !is_immutable_core_service(&b.name))
                .count()
        })
        .unwrap_or(200)
}

pub fn compute_initial_disabled_counts(root: &Path) -> (usize, usize) {
    let bl_path = root.join("Config").join("services_blacklist.json");
    let wl_path = root.join("Config").join("services_whitelist.json");
    let disabled_services = (|| -> Option<usize> {
        let raw_bl = std::fs::read_to_string(&bl_path).ok()?;
        let doc_bl: BlacklistDoc =
            serde_json::from_str(raw_bl.trim_start_matches('\u{feff}')).ok()?;
        let raw_wl = std::fs::read_to_string(&wl_path).ok()?;
        let doc_wl: WhitelistDoc =
            serde_json::from_str(raw_wl.trim_start_matches('\u{feff}')).ok()?;
        Some(count_disabled_services_target(&doc_bl, &doc_wl))
    })()
    .unwrap_or_else(default_disabled_services_count);

    let disabled_processes = read_process_lists_from_root(root)
        .map(|cfg| {
            let prot_set: std::collections::HashSet<String> = cfg
                .protected_startup_names
                .iter()
                .map(|s| strip_exe_suffix(s).trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let mut seen = std::collections::HashSet::new();
            for raw in &cfg.blacklist_processes {
                let clean = strip_exe_suffix(raw).trim();
                let key = clean.to_lowercase();
                if !key.is_empty()
                    && !is_protected_process_name(clean)
                    && !prot_set.contains(&key)
                {
                    seen.insert(key);
                }
            }
            seen.len()
        })
        .unwrap_or(40);

    (disabled_services, disabled_processes)
}

#[cfg(test)]
mod tests {
    use super::{migrate_user_configs_in_place, parse_iso8601_unix_secs};

    #[test]
    fn parse_iso8601_unix_secs_handles_utf8_safely() {
        assert_eq!(parse_iso8601_unix_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso8601_unix_secs("1970-01-01T03:00:00+03:00"), Some(0));
        assert_eq!(parse_iso8601_unix_secs("1970-01-01T00:00:00+€0:00"), None);
        assert_eq!(parse_iso8601_unix_secs("1970-01-01T00:00:00+0—00"), None);
        assert_eq!(parse_iso8601_unix_secs("2026-é1-01T00:00:00Z"), None);
        assert_eq!(parse_iso8601_unix_secs("2026-12-23T12:00:00.123456Z"), Some(parse_iso8601_unix_secs("2026-12-23T12:00:00Z").unwrap()));
    }

    #[test]
    fn migrate_vram_preset_once_and_preserves_user_keep_choices() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_cfg_vram_mig_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let cfg = dir.join("Config");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&cfg).expect("create config dir");

        let st_path = cfg.join("startup_apps.json");
        // Legacy startup_apps.json without VramPresetVersion; Lively already listed with .exe,
        // GameBar explicitly kept by user in ProtectedStartupNames.
        std::fs::write(
            &st_path,
            r#"{"BlacklistProcesses":["Discord","Lively.exe"],"ProtectedStartupNames":["GameBar"]}"#,
        )
        .expect("write legacy startup_apps.json");

        migrate_user_configs_in_place(&dir).expect("first migration succeeds");

        let after_first: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&st_path).unwrap()).unwrap();
        assert_eq!(after_first["VramPresetVersion"].as_u64(), Some(1));
        let bl1: Vec<String> = after_first["BlacklistProcesses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        // Lively.exe was not duplicated, GameBar stayed excluded because it's in ProtectedStartupNames.
        assert_eq!(
            bl1.iter()
                .filter(|s| s.eq_ignore_ascii_case("Lively") || s.eq_ignore_ascii_case("Lively.exe"))
                .count(),
            1
        );
        assert!(!bl1.iter().any(|s| s.eq_ignore_ascii_case("GameBar")));
        for expected in [
            "wallpaper64",
            "wallpaper32",
            "Overwolf",
            "OverwolfBrowser",
            "Medal",
            "MedalEncoder",
            "NVIDIA Overlay",
            "NvidiaShare",
            "GameBarFTServer",
            "brave",
            "opera",
            "vivaldi",
        ] {
            assert!(
                bl1.iter().any(|s| s.eq_ignore_ascii_case(expected)),
                "missing VRAM preset entry after migration: {expected}"
            );
        }

        // User clicks "Keep Running" ("Оставить") on wallpaper64 while VramPresetVersion == 1.
        let mut updated = after_first.clone();
        updated["BlacklistProcesses"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v.as_str() != Some("wallpaper64"));
        std::fs::write(&st_path, serde_json::to_string_pretty(&updated).unwrap()).unwrap();

        migrate_user_configs_in_place(&dir).expect("subsequent migration succeeds");
        let after_second: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&st_path).unwrap()).unwrap();
        assert_eq!(after_second["VramPresetVersion"].as_u64(), Some(1));
        let bl2: Vec<String> = after_second["BlacklistProcesses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        assert!(
            !bl2.iter().any(|s| s.eq_ignore_ascii_case("wallpaper64")),
            "removed wallpaper64 must never be re-added once VramPresetVersion >= 1"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn element_skipping_service_lists_skip_malformed_items_and_preserve_siblings() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_cfg_partial_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let cfg = dir.join("Config");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&cfg).expect("create config dir");

        std::fs::write(
            cfg.join("services_blacklist.json"),
            r#"{
                "TargetServices": [
                    {"Name": "Spooler", "Reason": "Print queue"},
                    123,
                    null,
                    {"Reason": "missing name"},
                    {"Name": "   "},
                    {"Name": "BadReasonType", "Reason": 42},
                    {"Name": "MapsBroker"}
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(
            cfg.join("services_whitelist.json"),
            r#"{
                "ProtectedServices": [
                    "Audiosrv",
                    99,
                    null,
                    {"Name": "not a string"},
                    "   ",
                    "MapsBroker"
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(
            cfg.join("startup_apps.json"),
            r#"{
                "BlacklistProcesses": ["Discord", 123, null],
                "ProtectedStartupNames": ["Steam", {"bad": true}]
            }"#,
        )
        .unwrap();

        let lists = super::read_services_lists_from_root(&dir, false)
            .expect("valid sibling entries must load despite malformed elements");
        let bl_names: Vec<&str> = lists.blacklist.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(bl_names, vec!["Spooler", "MapsBroker"]);
        assert_eq!(lists.whitelist, vec!["Audiosrv", "MapsBroker"]);

        // MapsBroker is whitelisted, so only Spooler counts toward disabled services; Discord = 1 process.
        let (svc_count, proc_count) = super::compute_initial_disabled_counts(&dir);
        assert_eq!(svc_count, 1);
        assert_eq!(proc_count, 1);

        let guard = crate::backend::types::STARTUP_MIGRATION_LOGS.lock().unwrap();
        assert!(guard.iter().any(|(lvl, msg)| lvl == "warn" && msg.contains("TargetServices")));
        assert!(guard.iter().any(|(lvl, msg)| lvl == "warn" && msg.contains("ProtectedServices")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_initial_disabled_counts_corrupt_files_fall_back_to_embedded_200() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_cfg_corrupt_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let cfg = dir.join("Config");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&cfg).expect("create config dir");

        std::fs::write(cfg.join("services_blacklist.json"), "{corrupt").unwrap();
        std::fs::write(cfg.join("services_whitelist.json"), "{corrupt").unwrap();

        let (svc_count, _) = super::compute_initial_disabled_counts(&dir);
        assert_eq!(svc_count, 200);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
