use super::*;
use crate::themes::AppLanguage;
use std::collections::HashSet;
use std::path::Path;

fn read_config_json_readonly(root: Option<&Path>, filename: &str, embedded: &[u8]) -> serde_json::Value {
    let raw = root
        .and_then(|r| std::fs::read_to_string(r.join("Config").join(filename)).ok())
        .unwrap_or_else(|| String::from_utf8_lossy(embedded).into_owned());
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).unwrap_or(serde_json::Value::Null)
}

fn infer_gpu_vendor(gpu_name: &str) -> &'static str {
    let low = gpu_name.to_ascii_lowercase();
    if low.contains("nvidia") || low.contains("geforce") || low.contains("rtx") || low.contains("gtx") {
        "NVIDIA"
    } else if low.contains("amd") || low.contains("radeon") {
        "AMD"
    } else if low.contains("intel") || low.contains("arc") {
        "Intel"
    } else {
        "Unknown"
    }
}

pub fn build_dry_run_preview(
    root: Option<&Path>,
    tuning: &TuningConfig,
    lang: AppLanguage,
    demo_mode: bool,
) -> DryRunPreview {
    let bl_doc = read_config_json_readonly(
        root,
        "services_blacklist.json",
        include_bytes!("../../Config/services_blacklist.json"),
    );
    let wl_doc = read_config_json_readonly(
        root,
        "services_whitelist.json",
        include_bytes!("../../Config/services_whitelist.json"),
    );
    let apps_doc = read_config_json_readonly(
        root,
        "startup_apps.json",
        include_bytes!("../../Config/startup_apps.json"),
    );

    let wl_list: Vec<String> = wl_doc
        .get("ProtectedServices")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let wl_exact: HashSet<String> = wl_list
        .iter()
        .map(|w| w.to_lowercase())
        .collect();
    let wl_canon: HashSet<String> = wl_list
        .iter()
        .map(|w| canonical_service_name(w).to_lowercase())
        .collect();

    let mut svc_targets: Vec<String> = Vec::new();
    let mut svc_target_exact: HashSet<String> = HashSet::new();
    let mut svc_target_canon: HashSet<String> = HashSet::new();
    let mut svc_cats: HashSet<String> = HashSet::new();
    if let Some(arr) = bl_doc.get("TargetServices").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(name) = item.get("Name").and_then(|v| v.as_str()).map(str::trim) else {
                continue;
            };
            if name.is_empty() || is_immutable_core_service(name) {
                continue;
            }
            let exact = name.to_lowercase();
            let canon = canonical_service_name(name).to_lowercase();
            if wl_exact.contains(&exact) || wl_canon.contains(&canon) {
                continue;
            }
            if let Some(cat) = item.get("Category").and_then(|v| v.as_str()) {
                if !cat.trim().is_empty() {
                    svc_cats.insert(cat.trim().to_string());
                }
            }
            if !svc_target_exact.contains(&exact) && !svc_target_canon.contains(&canon) {
                svc_target_exact.insert(exact);
                svc_target_canon.insert(canon);
                svc_targets.push(name.to_string());
            }
        }
    }

    let prot_apps: HashSet<String> = apps_doc
        .get("ProtectedStartupNames")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| strip_exe_suffix(s).trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut proc_targets: Vec<String> = Vec::new();
    let mut proc_seen: HashSet<String> = HashSet::new();
    if let Some(arr) = apps_doc.get("BlacklistProcesses").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(raw) = item.as_str() else { continue };
            let clean = strip_exe_suffix(raw).trim();
            let key = clean.to_lowercase();
            if key.is_empty()
                || is_protected_process_name(clean)
                || prot_apps.contains(&key)
                || !proc_seen.insert(key)
            {
                continue;
            }
            proc_targets.push(clean.to_string());
        }
    }

    let kept_packs: Vec<&'static str> = SERVICE_FEATURE_PACKS
        .iter()
        .filter(|p| {
            p.services.iter().all(|s| {
                let exact = s.trim().to_lowercase();
                let canon = canonical_service_name(s).to_lowercase();
                (wl_exact.contains(&exact) || wl_canon.contains(&canon))
                    && !svc_target_exact.contains(&exact)
                    && !svc_target_canon.contains(&canon)
            })
        })
        .map(|p| p.title(lang))
        .collect();

    let (cpu_threads, ram_bytes, gpu_vendor, zapret_detected, zapret_items, vbs_ac_guard, ac_items) =
        if demo_mode {
            (
                16usize,
                32u64 * 1024 * 1024 * 1024,
                "NVIDIA",
                true,
                vec!["WinDivert14".to_string(), "winws2.exe".to_string()],
                true,
                vec!["FACEIT".to_string(), "FACEITService".to_string()],
            )
        } else {
            let threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8);
            #[cfg(target_os = "windows")]
            let ram_bytes = win_hw::total_ram_bytes().unwrap_or(16 * 1024 * 1024 * 1024);
            #[cfg(not(target_os = "windows"))]
            let ram_bytes = 16 * 1024 * 1024 * 1024u64;
            let (_, gpu_name) = get_cached_hw_static_lang(lang);
            let vendor = infer_gpu_vendor(gpu_name);
            #[cfg(target_os = "windows")]
            let (zap_found, zap_list) = win_hw::detect_zapret_windivert_probe();
            #[cfg(not(target_os = "windows"))]
            let (zap_found, zap_list) = (false, Vec::new());
            #[cfg(target_os = "windows")]
            let (ac_vbs, ac_list) = win_hw::detect_anticheat_probe();
            #[cfg(not(target_os = "windows"))]
            let (ac_vbs, ac_list) = (false, Vec::new());
            (threads, ram_bytes, vendor, zap_found, zap_list, ac_vbs, ac_list)
        };

    let total_ram_gb = (ram_bytes / (1024 * 1024 * 1024)).max(1);
    let low_core = cpu_threads <= 4;
    let low_ram = ram_bytes <= 9_126_805_504;

    let hardware_summary = match lang {
        AppLanguage::En => format!(
            "Adaptive Engine Profile: {} CPU threads ({}) · {} GB RAM ({}) · GPU: {}",
            cpu_threads,
            if low_core { "LowCoreProfile" } else { "Full Multi-Core" },
            total_ram_gb,
            if low_ram { "LowRamProfile ≤8.5 GiB" } else { "Full Memory Profile" },
            gpu_vendor
        ),
        AppLanguage::Ru => format!(
            "Адаптивный профиль: {} потоков ЦП ({}) · {} ГБ ОЗУ ({}) · GPU: {}",
            cpu_threads,
            if low_core { "LowCoreProfile" } else { "полная многоядерность" },
            total_ram_gb,
            if low_ram { "LowRamProfile ≤8.5 ГБ" } else { "полный профиль ОЗУ" },
            gpu_vendor
        ),
    };

    let packs_note = if kept_packs.is_empty() {
        tr(lang, "none", "нет").to_string()
    } else {
        kept_packs.join(", ")
    };

    let services_summary = match lang {
        AppLanguage::En => format!(
            "{} services staged to pause temporarily (whitelist-protected: {} · active presets kept: {})",
            svc_targets.len(),
            wl_list.len(),
            packs_note
        ),
        AppLanguage::Ru => format!(
            "Временно приостановится служб: {} (защищено белым списком: {} · активные пресеты: {})",
            svc_targets.len(),
            wl_list.len(),
            packs_note
        ),
    };

    let svc_preview_list: Vec<String> = svc_targets.iter().take(12).cloned().collect();
    let svc_more = svc_targets.len().saturating_sub(svc_preview_list.len());
    let services_sample = if svc_preview_list.is_empty() {
        tr(
            lang,
            "No target services selected for pausing.",
            "Нет служб, отмеченных для приостановки.",
        )
        .to_string()
    } else if svc_more > 0 {
        match lang {
            AppLanguage::En => format!("{} (+{} more)", svc_preview_list.join(", "), svc_more),
            AppLanguage::Ru => format!("{} (и ещё {})", svc_preview_list.join(", "), svc_more),
        }
    } else {
        svc_preview_list.join(", ")
    };

    let processes_summary = match lang {
        AppLanguage::En => format!(
            "{} background apps + HKCU/HKLM Run keys, Startup shortcuts, and UWP startup tasks quarantined for the session",
            proc_targets.len()
        ),
        AppLanguage::Ru => format!(
            "Фоновых приложений: {} + временный карантин записей HKCU/HKLM Run, ярлыков Startup и задач UWP на время сессии",
            proc_targets.len()
        ),
    };

    let proc_preview_list: Vec<String> = proc_targets
        .iter()
        .take(12)
        .map(|s| format!("{}.exe", s))
        .collect();
    let proc_more = proc_targets.len().saturating_sub(proc_preview_list.len());
    let processes_sample = if proc_preview_list.is_empty() {
        tr(
            lang,
            "No background processes marked for suspension.",
            "Нет процессов, отмеченных для остановки.",
        )
        .to_string()
    } else if proc_more > 0 {
        match lang {
            AppLanguage::En => format!("{} (+{} more)", proc_preview_list.join(", "), proc_more),
            AppLanguage::Ru => format!("{} (и ещё {})", proc_preview_list.join(", "), proc_more),
        }
    } else {
        proc_preview_list.join(", ")
    };

    let timer_detail = match (tuning.auto_lock_timer_in_gaming, lang) {
        (true, AppLanguage::En) => "NtSetTimerResolution locked at 0.500 ms during Gaming Mode; bcdedit deletes both disabledynamictick and tscsyncpolicy overrides to preserve Ryzen hardware Invariant TSC (restored safely on exit).",
        (true, AppLanguage::Ru) => "Фиксация NtSetTimerResolution на 0.500 мс в Gaming Mode; bcdedit удаляет оба параметра disabledynamictick и tscsyncpolicy для сохранения аппаратного Invariant TSC на Ryzen (безопасный возврат при выходе).",
        (false, AppLanguage::En) => "Auto-Lock 0.500 ms timer is disabled in Settings; bcdedit still deletes disabledynamictick and tscsyncpolicy overrides to preserve Ryzen hardware Invariant TSC.",
        (false, AppLanguage::Ru) => "Автофиксация таймера 0.500 мс отключена в настройках; bcdedit всё равно удаляет параметры disabledynamictick и tscsyncpolicy для сохранения аппаратного Invariant TSC на Ryzen.",
    };

    let kernel_detail = match (low_ram, lang) {
        (true, AppLanguage::En) => "Win32PrioritySeparation=0x26, PowerThrottlingOff=1, Mouse/KeyboardDataQueueSize=100, MMCSS Games/Audio priority. MemoryCompression & DisablePagingExecutive kept safe for ≤8.5 GiB RAM.",
        (true, AppLanguage::Ru) => "Win32PrioritySeparation=0x26, PowerThrottlingOff=1, буферы мыши/клавиатуры=100, MMCSS Games/Audio. MemoryCompression и DisablePagingExecutive сохранены для ≤8.5 ГБ ОЗУ.",
        (false, AppLanguage::En) => "Win32PrioritySeparation=0x26, PowerThrottlingOff=1, Mouse/KeyboardDataQueueSize=100, MMCSS Games/Audio, DisablePagingExecutive=1, Ring-0 IFEO PerfOptions for 15 games.",
        (false, AppLanguage::Ru) => "Win32PrioritySeparation=0x26, PowerThrottlingOff=1, буферы мыши/клавиатуры=100, MMCSS Games/Audio, DisablePagingExecutive=1, Ring-0 IFEO PerfOptions для 15 игр.",
    };

    let gpu_detail = match (gpu_vendor, lang) {
        ("NVIDIA", AppLanguage::En) => "NVIDIA: PowerMizer Max Performance, HwSchMode=2 (HAGS), MSI interrupt mode on GPU/NIC, telemetry tasks paused, MPO stays native for flicker-free VRR/HDR.",
        ("NVIDIA", AppLanguage::Ru) => "NVIDIA: PowerMizer Max Performance, HwSchMode=2 (HAGS), режим прерываний MSI на GPU/NIC, пауза телеметрии, MPO остаётся штатным (без мерцания VRR/HDR).",
        ("AMD", AppLanguage::En) => "AMD: EnableUlps=0, PP_ThermalAutoThrottling/DeepSleep off, ADLX Anti-Lag ON + Min Clock floor (Chill/FRTC/MLAA off), HAGS tuned for DX11 stability, MSI interrupt mode enabled.",
        ("AMD", AppLanguage::Ru) => "AMD: EnableUlps=0, отключение DeepSleep/термотроттлинга, ADLX Anti-Lag ВКЛ + мин. частота GPU (Chill/FRTC/MLAA выкл.), настройка HAGS для DX11, включение MSI-прерываний.",
        (_, AppLanguage::En) => "MSI interrupt mode enabled on GPU & NIC PCIe devices; native DWM Flip + MPO pipeline preserved for OBS & HDR.",
        (_, AppLanguage::Ru) => "Включение MSI-прерываний на PCIe-устройствах GPU и NIC; сохранение штатного DWM Flip + MPO для OBS и HDR.",
    };

    let ram_badge = if tuning.auto_purge_ram_in_gaming {
        match lang {
            AppLanguage::En => format!("Standby ≤ {} MB", tuning.auto_purge_ram_threshold_mb),
            AppLanguage::Ru => format!("Standby ≤ {} МБ", tuning.auto_purge_ram_threshold_mb),
        }
    } else {
        tr(lang, "Manual Purge", "Ручная очистка").to_string()
    };

    let tweak_items = vec![
        DryRunEntry {
            title: tr(lang, "System Timer & BCDedit", "Системный таймер и BCDedit").to_string(),
            detail: timer_detail.to_string(),
            badge: if tuning.auto_lock_timer_in_gaming {
                "0.500 ms".to_string()
            } else {
                "BCDedit".to_string()
            },
            tone: "accent".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "Power Plan, CPU & Standby RAM", "Электропитание, ЦП и Standby ОЗУ").to_string(),
            detail: match lang {
                AppLanguage::En => "Switches to Ultimate/High Performance plan (CPMINCORES=100, EPP=0, USB/PCIe/NVMe sleep off) and monitors Standby RAM in Gaming Mode.".to_string(),
                AppLanguage::Ru => "Включает схему Ultimate/High Performance (CPMINCORES=100, EPP=0, отключение сна USB/PCIe/NVMe) и контролирует Standby ОЗУ в Gaming Mode.".to_string(),
            },
            badge: ram_badge,
            tone: "accent".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "Kernel Scheduler, MMCSS & HID Input", "Планировщик ядра, MMCSS и ввод HID").to_string(),
            detail: kernel_detail.to_string(),
            badge: "0x26 · HID 100".to_string(),
            tone: "accent".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "GPU Pipeline & Network Stack", "Графический стек GPU и сеть").to_string(),
            detail: format!(
                "{} {}",
                gpu_detail,
                tr(
                    lang,
                    "DWM transparency off, GameDVR/GameBar GPU hook suppression, DirectX UserGpuPreferences (GpuPreference=2) for installed games. NIC: TCPNoDelay=1, TcpAckFrequency=1, AFD FastSend, 11 offload/EEE power properties, MaxNumRssCpus=4.",
                    "Прозрачность DWM выкл., подавление GPU-хуков GameDVR/GameBar, DirectX UserGpuPreferences (GpuPreference=2) для игр. Сеть: TCPNoDelay=1, TcpAckFrequency=1, AFD FastSend, 11 флагов энергосбережения/офлоада, MaxNumRssCpus=4."
                )
            ),
            badge: format!("{} · MSI", gpu_vendor),
            tone: "accent".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "ETW AutoLoggers & Win11 Debloat", "ETW AutoLoggers и твики Win11").to_string(),
            detail: match lang {
                AppLanguage::En => format!(
                    "Pauses {} diagnostic ETW loggers and GameDVR; {} reversible Win11 telemetry/widget tweaks available separately.",
                    crate::backend::registry_tweaks::ETW_TELEMETRY_AUTOLOGGERS.len(),
                    crate::backend::debloat::DEBLOAT_TARGETS.len()
                ),
                AppLanguage::Ru => format!(
                    "Ставит на паузу {} диагностических ETW-логгеров и GameDVR; {} обратимых твиков телеметрии/виджетов Win11 доступны отдельно.",
                    crate::backend::registry_tweaks::ETW_TELEMETRY_AUTOLOGGERS.len(),
                    crate::backend::debloat::DEBLOAT_TARGETS.len()
                ),
            },
            badge: tr(lang, "Reversible", "Обратимо").to_string(),
            tone: "neutral".to_string(),
        },
    ];

    let zapret_badge = if zapret_detected {
        tr(lang, "Detected · Protected", "Обнаружен · Защищён").to_string()
    } else {
        tr(lang, "Always Protected", "Всегда под защитой").to_string()
    };
    let zapret_detail = if zapret_items.is_empty() {
        match lang {
            AppLanguage::En => "zapret, WinDivert, WinDivert14, winws.exe, winws2.exe, and RFC 1323 TCP timestamps are unconditionally excluded from termination or blocking.".to_string(),
            AppLanguage::Ru => "Службы zapret, WinDivert, WinDivert14, процессы winws.exe, winws2.exe и RFC 1323 TCP timestamps безусловно защищены от остановки и блокировки.".to_string(),
        }
    } else {
        match lang {
            AppLanguage::En => format!(
                "Active on this PC ({}): excluded from termination/disabling; RFC 1323 TCP timestamps preserved automatically.",
                zapret_items.join(", ")
            ),
            AppLanguage::Ru => format!(
                "Активно на этом ПК ({}): исключено из остановки/отключения; RFC 1323 TCP timestamps сохраняются автоматически.",
                zapret_items.join(", ")
            ),
        }
    };

    let ac_badge = if vbs_ac_guard {
        tr(lang, "VBS Guard Active", "Защита VBS активна").to_string()
    } else if !ac_items.is_empty() {
        tr(lang, "Detected · Safe", "Обнаружен · Безопасно").to_string()
    } else {
        tr(lang, "Zero Kernel Hooks", "Без хуков ядра").to_string()
    };
    let ac_detail = if ac_items.is_empty() {
        match lang {
            AppLanguage::En => "Riot Vanguard (vgk/vgc), FACEIT, EasyAntiCheat, BattlEye, and Steam stay untouched. Zero DLL injection or memory patching.".to_string(),
            AppLanguage::Ru => "Riot Vanguard (vgk/vgc), FACEIT, EasyAntiCheat, BattlEye и Steam не затрагиваются. Никаких инъекций DLL или патчей памяти.".to_string(),
        }
    } else {
        match lang {
            AppLanguage::En => format!(
                "Detected ({}): protected from termination; {} and zero DLL/driver hooks.",
                ac_items.join(", "),
                if vbs_ac_guard { "VBS/HVCI preserved for Vanguard/FACEIT" } else { "standard Windows APIs only" }
            ),
            AppLanguage::Ru => format!(
                "Обнаружено ({}): защищено от остановки; {} и никаких хуков DLL/драйверов.",
                ac_items.join(", "),
                if vbs_ac_guard { "VBS/HVCI сохраняется для Vanguard/FACEIT" } else { "только штатные API Windows" }
            ),
        }
    };

    let protection_items = vec![
        DryRunEntry {
            title: "Zapret / WinDivert / TCP Timestamps".to_string(),
            detail: zapret_detail,
            badge: zapret_badge,
            tone: "active".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "Anti-Cheat & VBS/HVCI Safety", "Безопасность античитов и VBS/HVCI").to_string(),
            detail: ac_detail,
            badge: ac_badge,
            tone: "active".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "Immutable OS Core & Network", "Неизменяемое ядро ОС и сеть").to_string(),
            detail: match lang {
                AppLanguage::En => format!(
                    "{} core OS services (RpcSs, Audiosrv, Dhcp, Dnscache, BFE, mpssvc…) and {} critical processes (lsass, dwm, explorer…) can never be stopped.",
                    IMMUTABLE_CORE_SERVICES.len(),
                    CRITICAL_PROTECTED_PROCESSES.len()
                ),
                AppLanguage::Ru => format!(
                    "{} базовых служб ОС (RpcSs, Audiosrv, Dhcp, Dnscache, BFE, mpssvc…) и {} критических процессов (lsass, dwm, explorer…) защищены на уровне ядра.",
                    IMMUTABLE_CORE_SERVICES.len(),
                    CRITICAL_PROTECTED_PROCESSES.len()
                ),
            },
            badge: format!("{} + {}", IMMUTABLE_CORE_SERVICES.len(), CRITICAL_PROTECTED_PROCESSES.len()),
            tone: "active".to_string(),
        },
    ];

    let rollback_items = vec![
        DryRunEntry {
            title: tr(lang, "1. Atomic JSON Snapshot Before Any Change", "1. Атомарный JSON-снимок до любых изменений").to_string(),
            detail: match lang {
                AppLanguage::En => "Original service StartTypes, power plan GUID, registry values, bcdedit settings, and startup shortcuts are written to Backups/active_state.json first.".to_string(),
                AppLanguage::Ru => "Исходные StartType служб, GUID схемы питания, ключи реестра, bcdedit и ярлыки автозагрузки сначала сохраняются в Backups/active_state.json.".to_string(),
            },
            badge: "active_state.json".to_string(),
            tone: "accent".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "2. Elevated Logon & Fallback Watchdog", "2. Сторож отката при входе и резервный RunOnce").to_string(),
            detail: match lang {
                AppLanguage::En => "Registers Task Scheduler UltraGamingMode_Watchdog (LogonTrigger, InteractiveToken, HighestAvailable — user session, not SYSTEM). Falls back to HKLM\\...\\RunOnce\\*UltraGamingModeRestore only if Task Scheduler is unavailable.".to_string(),
                AppLanguage::Ru => "Регистрирует задачу Планировщика UltraGamingMode_Watchdog (LogonTrigger, InteractiveToken, HighestAvailable — сеанс пользователя, без SYSTEM). Резервный HKLM\\...\\RunOnce\\*UltraGamingModeRestore используется только при недоступности Планировщика.".to_string(),
            },
            badge: "Task + RunOnce".to_string(),
            tone: "active".to_string(),
        },
        DryRunEntry {
            title: tr(lang, "3. Clean One-Click Restore", "3. Чистый откат в один клик").to_string(),
            detail: match lang {
                AppLanguage::En => "Clicking 'Restore Normal Mode' (or rebooting after Restore) reverts every registry key, restarts paused services, unlocks the 0.500 ms timer, and restores startup apps.".to_string(),
                AppLanguage::Ru => "Нажатие «Вернуть штатный режим» возвращает все ключи реестра, восстанавливает типы запуска служб, снимает фиксацию 0.500 мс и возвращает автозагрузку.".to_string(),
            },
            badge: "100% Reversible".to_string(),
            tone: "active".to_string(),
        },
    ];

    DryRunPreview {
        hardware_summary,
        services_summary,
        services_sample,
        processes_summary,
        processes_sample,
        tweak_items,
        protection_items,
        rollback_items,
    }
}

pub fn build_demo_system_status(lang: AppLanguage) -> SystemStatus {
    SystemStatus {
        mode: "Gaming".to_string(),
        profile: "CS2 (Counter-Strike 2)".to_string(),
        hardware: HardwareInfo {
            cpu: "AMD Ryzen 7 7800X3D 8-Core Processor".to_string(),
            gpu: "NVIDIA GeForce RTX 4080 SUPER".to_string(),
            ram: match lang {
                AppLanguage::En => "32 GB DDR5-6000 (24.6 GB available)".to_string(),
                AppLanguage::Ru => "32 ГБ DDR5-6000 (доступно 24.6 ГБ)".to_string(),
            },
            display: match lang {
                AppLanguage::En => "2560×1440 @ 240Hz (MPO native)".to_string(),
                AppLanguage::Ru => "2560×1440 @ 240Hz (MPO штатный)".to_string(),
            },
            dpc_latency: match lang {
                AppLanguage::En => "Threaded DPC (optimal) · Priority 0x26".to_string(),
                AppLanguage::Ru => "Потоковый DPC (оптимально) · Приоритет 0x26".to_string(),
            },
            mpo_status: match lang {
                AppLanguage::En => "Native DWM pipeline (flicker-free)".to_string(),
                AppLanguage::Ru => "Штатный конвейер DWM (без мерцания)".to_string(),
            },
            timer_resolution: Some(match lang {
                AppLanguage::En => "0.500 ms (Locked)".to_string(),
                AppLanguage::Ru => "0.500 мс (зафиксировано)".to_string(),
            }),
        },
        active_since: Some("19:42:10".to_string()),
    }
}

pub fn build_demo_ram_breakdown() -> RamBreakdown {
    RamBreakdown::from_mb(32768, 1229, 23962)
}

pub fn build_demo_session_report(lang: AppLanguage) -> SessionReport {
    SessionReport {
        os_version: "Windows 11 24H2 (Build 26100.2605)".to_string(),
        cpu: "AMD Ryzen 7 7800X3D 8-Core Processor".to_string(),
        gpu: "NVIDIA GeForce RTX 4080 SUPER".to_string(),
        standby_cleared_mb: 4300.8,
        timer_status: match lang {
            AppLanguage::En => "0.500 ms (Locked)".to_string(),
            AppLanguage::Ru => "0.500 мс (зафиксировано)".to_string(),
        },
        duration: "01:48:24".to_string(),
        watchdog_status: match lang {
            AppLanguage::En => "Armed (Clean Rollback Ready)".to_string(),
            AppLanguage::Ru => "Взведён (готов к чистому откату)".to_string(),
        },
        profile_label: "CS2 (Counter-Strike 2)".to_string(),
    }
}

pub fn build_live_session_report(
    root: &Path,
    status: &SystemStatus,
    fallback_duration_secs: Option<u64>,
    clean_rollback_done: bool,
    lang: AppLanguage,
) -> SessionReport {
    #[cfg(target_os = "windows")]
    let os_version = win_hw::detect_os_version_string();
    #[cfg(not(target_os = "windows"))]
    let os_version = "Windows 11".to_string();

    let elapsed_secs = read_active_session_elapsed_secs(root).or(fallback_duration_secs);
    let duration = match elapsed_secs {
        Some(secs) => format_duration_hms(secs),
        None => tr(lang, "Idle (Normal Mode)", "Неактивна (штатный режим)").to_string(),
    };

    let timer_locked = TIMER_LOCKED.load(std::sync::atomic::Ordering::SeqCst);
    let timer_status = status
        .hardware
        .timer_resolution
        .clone()
        .unwrap_or_else(|| {
            if timer_locked {
                tr(lang, "0.500 ms (Locked)", "0.500 мс (зафиксировано)").to_string()
            } else {
                tr(lang, "1.000 ms (Default)", "1.000 мс (штатный)").to_string()
            }
        });

    let watchdog_status = if status.mode == "Gaming" || status.mode == "Armed" {
        tr(
            lang,
            "Armed (Task Scheduler LogonTrigger; RunOnce fallback)",
            "Взведён (Планировщик LogonTrigger; резерв RunOnce)",
        )
        .to_string()
    } else if clean_rollback_done {
        tr(
            lang,
            "Clean Rollback Completed",
            "Чистый откат выполнен",
        )
        .to_string()
    } else {
        tr(
            lang,
            "Standby (Normal Mode)",
            "Готов (штатный режим)",
        )
        .to_string()
    };

    let profile_label = if status.profile.is_empty() || status.profile.eq_ignore_ascii_case("aaa") {
        tr(lang, "Unified AAA Pipeline", "Единый конвейер AAA").to_string()
    } else {
        status.profile.clone()
    };

    SessionReport {
        os_version,
        cpu: status.hardware.cpu.clone(),
        gpu: status.hardware.gpu.clone(),
        standby_cleared_mb: get_standby_cleared_mb(),
        timer_status,
        duration,
        watchdog_status,
        profile_label,
    }
}

pub fn build_demo_processes_snapshot(root: Option<&Path>) -> LiveProcessesSnapshot {
    let apps_doc = read_config_json_readonly(
        root,
        "startup_apps.json",
        include_bytes!("../../Config/startup_apps.json"),
    );
    let blacklist_processes: Vec<String> = apps_doc
        .get("BlacklistProcesses")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_else(|| vec!["Discord".into(), "Telegram".into(), "Spotify".into(), "msedge".into()]);
    let protected_startup_names: Vec<String> = apps_doc
        .get("ProtectedStartupNames")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let desc_map = load_process_descriptions_map_opt(root);
    let bl_set: HashSet<String> = blacklist_processes
        .iter()
        .map(|b| strip_exe_suffix(b).to_lowercase())
        .collect();
    let prot_set: HashSet<String> = protected_startup_names
        .iter()
        .map(|p| strip_exe_suffix(p).to_lowercase())
        .collect();
    let samples = [
        (4100u32, "cs2", 4280.5, false, false),
        (5120u32, "winws2", 14.2, true, false),
        (5240u32, "FACEITClient", 162.8, true, false),
        (6104u32, "steam", 312.4, true, true),
        (7180u32, "Discord", 248.6, false, true),
        (7420u32, "Telegram", 186.0, false, true),
        (8012u32, "Spotify", 214.3, false, false),
        (8450u32, "msedge", 412.7, false, false),
        (1024u32, "explorer", 96.4, true, false),
    ];

    let mut processes = Vec::with_capacity(samples.len());
    for (pid, name, mem_mb, _, in_startup) in samples {
        let prot_kind = classify_process_protection(name).map(|s| s.to_string());
        let is_protected = prot_kind.is_some();
        let curated = lookup_process_description(&desc_map, name);
        let meta = build_process_tooltip_meta_bilingual(
            name,
            prot_kind.as_deref(),
            curated,
            &ExeMetadata::default(),
        );
        let name_lower = name.to_lowercase();
        let is_blacklisted = bl_set.contains(&name_lower);
        let is_startup_protected = prot_set.contains(&name_lower);
        processes.push(ProcessItem {
            pid,
            name: name.to_string(),
            display_name: if name == "cs2" {
                "Counter-Strike 2".to_string()
            } else {
                meta.display_name_ru
            },
            display_name_en: if name == "cs2" {
                "Counter-Strike 2".to_string()
            } else {
                meta.display_name_en
            },
            executable_path: String::new(),
            protection_kind: prot_kind,
            memory_mb: mem_mb,
            is_protected,
            is_blacklisted,
            is_startup_protected,
            in_startup,
            summary_ru: if name == "cs2" {
                "Активный игровой процесс Counter-Strike 2 (приоритет High / CPU Sets).".to_string()
            } else {
                meta.summary_ru
            },
            summary_en: if name == "cs2" {
                "Active Counter-Strike 2 game process (High priority / CPU Sets).".to_string()
            } else {
                meta.summary_en
            },
            can_disable_hint: meta.can_disable_ru,
            can_disable_hint_en: meta.can_disable_en,
            safety_level: meta.safety_level,
        });
    }

    let mut process_descriptions = std::collections::HashMap::new();
    for rule_name in blacklist_processes
        .iter()
        .chain(protected_startup_names.iter())
    {
        let clean = strip_exe_suffix(rule_name).trim();
        if clean.is_empty() {
            continue;
        }
        let prot_kind = classify_process_protection(clean);
        let curated = lookup_process_description(&desc_map, clean);
        let meta =
            build_process_tooltip_meta_bilingual(clean, prot_kind, curated, &ExeMetadata::default());
        process_descriptions.insert(
            clean.to_lowercase(),
            ProcessDescriptionEntry {
                display_name_ru: meta.display_name_ru,
                display_name_en: meta.display_name_en,
                summary_ru: meta.summary_ru,
                summary_en: meta.summary_en,
                can_disable_ru: meta.can_disable_ru,
                can_disable_en: meta.can_disable_en,
                safety_level: meta.safety_level,
                protection_kind: prot_kind.map(|s| s.to_string()),
            },
        );
    }

    LiveProcessesSnapshot {
        processes,
        blacklist_processes,
        protected_startup_names,
        process_descriptions,
        startup_process_names: vec!["discord".into(), "telegram".into(), "steam".into()],
    }
}

pub fn build_demo_services_lists(root: Option<&Path>) -> ServicesLists {
    let read_raw = |filename: &str, embedded: &[u8]| -> String {
        root.and_then(|r| std::fs::read_to_string(r.join("Config").join(filename)).ok())
            .unwrap_or_else(|| String::from_utf8_lossy(embedded).into_owned())
    };
    let raw_bl = read_raw(
        "services_blacklist.json",
        include_bytes!("../../Config/services_blacklist.json"),
    );
    let raw_wl = read_raw(
        "services_whitelist.json",
        include_bytes!("../../Config/services_whitelist.json"),
    );
    let desc_map = load_service_descriptions_map_opt(root);

    let whitelist: Vec<String> = serde_json::from_str::<config::WhitelistDoc>(raw_wl.trim_start_matches('\u{feff}'))
        .map(|d| d.protected_services)
        .unwrap_or_default();

    let mut blacklist: Vec<BlacklistServiceItem> = Vec::new();
    if let Ok(doc_bl) = serde_json::from_str::<config::BlacklistDoc>(raw_bl.trim_start_matches('\u{feff}')) {
        blacklist.reserve(doc_bl.target_services.len());
        for mut parsed in doc_bl.target_services {
            if parsed.display_name.trim().is_empty() {
                parsed.display_name = parsed.reason.clone();
            }
            if parsed.category.trim().is_empty() {
                parsed.category = infer_service_category(&parsed.name, &parsed.reason);
            }
            let is_core = is_immutable_core_service(&parsed.name);
            if let Some(desc) = lookup_service_description(&desc_map, &parsed.name) {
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
            blacklist.push(parsed);
        }
    }

    let mut all_installed_services = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for w in &whitelist {
        let key = w.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let is_core = is_immutable_core_service(w);
        let desc = lookup_service_description(&desc_map, w);
        all_installed_services.push(InstalledServiceItem {
            name: w.clone(),
            display_name: w.clone(),
            status: "Running".to_string(),
            start_type: "Auto".to_string(),
            category: infer_service_category(w, ""),
            membership: if is_core { "core" } else { "whitelist" }.to_string(),
            is_core_locked: is_core,
            disable_in_gaming: false,
            summary_ru: desc
                .map(|d| d.summary_ru.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Защищённая служба Windows ({}).", w)),
            summary_en: desc
                .map(|d| d.summary_en.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Protected Windows service ({}).", w)),
            can_disable_hint: desc
                .map(|d| d.can_disable_ru.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Защищена белым списком или ядром ОС.".to_string()),
            can_disable_hint_en: desc
                .map(|d| d.can_disable_en.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Protected by whitelist or OS core.".to_string()),
            safety_level: normalize_safety_level(
                desc.map(|d| d.safety_level.as_str()).unwrap_or("protected"),
                is_core,
            ),
        });
    }

    for b in &blacklist {
        let key = b.name.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let is_core = is_immutable_core_service(&b.name);
        all_installed_services.push(InstalledServiceItem {
            name: b.name.clone(),
            display_name: b.display_name.clone(),
            status: "Stopped".to_string(),
            start_type: "Disabled".to_string(),
            category: b.category.clone(),
            membership: "blacklist".to_string(),
            is_core_locked: is_core,
            disable_in_gaming: !is_core,
            summary_ru: if b.summary_ru.trim().is_empty() {
                b.reason.clone()
            } else {
                b.summary_ru.clone()
            },
            summary_en: if b.summary_en.trim().is_empty() {
                b.reason.clone()
            } else {
                b.summary_en.clone()
            },
            can_disable_hint: b.can_disable_hint.clone(),
            can_disable_hint_en: b.can_disable_hint_en.clone(),
            safety_level: b.safety_level.clone(),
        });
    }

    let wl_exact: HashSet<String> = whitelist
        .iter()
        .map(|w| w.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let wl_canon: HashSet<String> = whitelist
        .iter()
        .map(|w| canonical_service_name(w).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let bl_exact: HashSet<String> = blacklist
        .iter()
        .map(|b| b.name.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let bl_canon: HashSet<String> = blacklist
        .iter()
        .map(|b| canonical_service_name(&b.name).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let feature_packs = SERVICE_FEATURE_PACKS
        .iter()
        .map(|p| ServiceFeaturePack {
            id: p.id.to_string(),
            title: p.title_ru.to_string(),
            title_en: p.title_en.to_string(),
            description: p.description_ru.to_string(),
            description_en: p.description_en.to_string(),
            keep_enabled_in_game: p.services.iter().all(|s| {
                let exact = s.trim().to_lowercase();
                let canon = canonical_service_name(s).to_lowercase();
                !exact.is_empty()
                    && (wl_exact.contains(&exact) || wl_canon.contains(&canon))
                    && !bl_exact.contains(&exact)
                    && !bl_canon.contains(&canon)
            }),
            services: p.services.iter().map(|s| (*s).to_string()).collect(),
        })
        .collect();

    ServicesLists {
        blacklist,
        whitelist,
        whitelist_descriptions: std::collections::HashMap::new(),
        whitelist_items: Vec::new(),
        all_installed_services,
        wifi_active: false,
        feature_packs,
    }
}
