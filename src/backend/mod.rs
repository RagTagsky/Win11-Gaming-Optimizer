pub mod actions;
pub mod autostart;
pub mod config;
pub mod processes;
pub mod timer;
pub mod types;
pub mod updater;
#[cfg(target_os = "windows")]
pub mod win_hw;

pub use actions::*;
pub use autostart::*;
pub use config::*;
pub use processes::*;
pub use types::*;
pub use updater::*;

#[allow(unused_imports)]
pub(crate) use config::{decode_oem_line, infer_service_category, read_cached_active_state};
#[allow(unused_imports)]
pub(crate) use types::{
    record_startup_migration_log, write_json_no_bom, CachedActiveState, CachedHardwareStatic,
    ServiceFeaturePackDef, ACTIVE_STATE_CACHE, BACKUPS_ACL_INIT,
    CRITICAL_PROTECTED_PROCESSES, EXACT_FIXED_VERSION_SERVICES, EXE_METADATA_CACHE,
    HW_STATIC_CACHE, IMMUTABLE_CORE_SERVICES, RUNTIME_ROOT_CACHE, SERVICE_FEATURE_PACKS,
    SERVICE_SCM_DESC_CACHE, STARTUP_MIGRATION_LOGS,
};
#[cfg(target_os = "windows")]
#[allow(unused_imports)]
pub(crate) use types::CREATE_NO_WINDOW;
#[allow(unused_imports)]
pub(crate) use types::normalize_safety_level;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_core_protection_guards() {
        let lists = read_services_lists_sync().expect("load service lists");
        for svc in ["FACEIT", "zapret", "WinDivert", "WinDivert14"] {
            assert!(lists.whitelist.iter().any(|s| s == svc));
            assert!(!lists.blacklist.iter().any(|s| s.name.eq_ignore_ascii_case(svc)));
        }
        assert!(is_immutable_core_service("RpcSs"));
        assert!(is_immutable_core_service("Audiosrv"));
        for proc_name in ["lsass", "dwm", "explorer", "UltraGamingMode", "vgk", "winws", "zapret"] {
            assert!(is_protected_process_name(proc_name));
        }
        assert_eq!(classify_process_protection("UltraGamingMode"), Some("self_app"));
        assert_eq!(classify_process_protection("msedgewebview2"), Some("os_core"));
    }

    #[test]
    fn test_config_migration_heals_corrupt_and_legacy_files() {
        let tmp = std::env::temp_dir().join(format!("ugm_min_mig_{}", std::process::id()));
        let cfg = tmp.join("Config");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&cfg).unwrap();

        std::fs::write(cfg.join("tuning.json"), "{corrupt").unwrap();
        std::fs::write(cfg.join("services_whitelist.json"), r#"{"ProtectedServices":["Audiosrv"]}"#).unwrap();
        std::fs::write(cfg.join("services_blacklist.json"), r#"{"TargetServices":[{"Name":"Spooler"},{"Name":"zapret"}]}"#).unwrap();
        std::fs::write(cfg.join("startup_apps.json"), r#"{"BlacklistProcesses":["Discord","winws"],"ProtectedStartupNames":[]}"#).unwrap();

        migrate_user_configs_in_place(&tmp).expect("migrate configs");
        let healed: TuningConfig = serde_json::from_str(&std::fs::read_to_string(cfg.join("tuning.json")).unwrap()).unwrap();
        assert_eq!(healed, TuningConfig::default());

        let bl: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cfg.join("services_blacklist.json")).unwrap()).unwrap();
        assert!(!bl.to_string().contains("zapret"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_verify_verdict_and_updater_sha256_guards() {
        assert!(matches!(
            evaluate_verify_output(true, Some(0), "  [PASS] partial\n", ""),
            VerifyVerdict::Unknown { .. }
        ));
        assert!(matches!(
            evaluate_verify_output(true, Some(0), "TEST RESULTS: 6 Tests Run | 0 Failures\n", ""),
            VerifyVerdict::Passed { .. }
        ));

        let ok_dl = "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/v9.9.0/UltraGamingMode.exe";
        let ok_sum = "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/v9.9.0/SHA256SUMS.txt";
        assert!(validate_release_update_urls(ok_dl, ok_sum, "UltraGamingMode.exe", "4.1.3").is_ok());
        assert!(validate_release_update_urls("https://evil.example.com/UltraGamingMode.exe", ok_sum, "UltraGamingMode.exe", "4.1.3").is_err());

        let payload = b"MZ_payload";
        let manifest = format!("{}  UltraGamingMode.exe\n", sha256_hex(payload));
        assert!(verify_sha256_manifest(&manifest, "UltraGamingMode.exe", payload).is_ok());
        assert!(verify_sha256_manifest(&manifest, "UltraGamingMode.exe", b"MZ_tampered").is_err());
    }

    #[test]
    fn test_release_notes_preview_strips_checksums_and_caps_lines() {
        assert_eq!(format_release_notes_preview(""), "");
        assert_eq!(format_release_notes_preview("  \n---\n\t"), "");

        let raw_hdr = "\n---\n- Ускорен отклик интерфейса\n- Улучшена очистка кэша\n\n### Файлы и SHA-256\n- deadbeef  UltraGamingMode.exe\n";
        assert_eq!(
            format_release_notes_preview(raw_hdr),
            "- Ускорен отклик интерфейса\n- Улучшена очистка кэша"
        );

        let raw_sums = "- Исправлен трей\nСуммы в SHA256SUMS.txt\n- Скрытый пункт";
        assert_eq!(format_release_notes_preview(raw_sums), "- Исправлен трей");

        let capped = "- Пункт 1\n- Пункт 2\n- Пункт 3\n- Пункт 4";
        assert_eq!(
            format_release_notes_preview(capped),
            "- Пункт 1\n- Пункт 2\n- Пункт 3"
        );
    }

    #[test]
    fn test_backups_dir_and_semver_invariant() {
        let core = APP_VERSION.split(['-', '+']).next().unwrap_or("");
        let raw_parts: Vec<&str> = core.split('.').collect();
        assert_eq!(raw_parts.len(), 3);
        for p in raw_parts {
            p.parse::<u32>().expect("numeric semver u32 component");
        }
        assert!(get_workspace_root().join("Backups").ends_with("Backups"));
        assert_eq!(format_release_notes_preview("## Заголовок релиза\n- Пункт"), "");
        assert_eq!(
            format_release_notes_preview("- Изменение 1\n# Секция\n- Изменение 2"),
            "- Изменение 1"
        );
    }

    #[test]
    fn test_ram_breakdown_clamping_ratios_and_ru_format() {
        let zero = RamBreakdown::from_mb(0, 512, 256);
        assert_eq!(zero.total_mb, 0);
        assert_eq!(zero.in_use_mb, 0);
        assert_eq!(zero.standby_mb, 0);
        assert_eq!(zero.free_mb, 0);
        assert_eq!(zero.in_use_ratio, 0.0);
        assert_eq!(zero.standby_ratio, 0.0);

        let normal = RamBreakdown::from_mb(16384, 4096, 2048);
        assert_eq!(normal.total_mb, 16384);
        assert_eq!(normal.in_use_mb, 10240);
        assert_eq!(normal.standby_mb, 4096);
        assert_eq!(normal.free_mb, 2048);
        assert!((normal.in_use_ratio - 0.625).abs() < 1e-6);
        assert!((normal.standby_ratio - 0.25).abs() < 1e-6);
        assert!(normal.in_use_ratio + normal.standby_ratio <= 1.0);

        let clamped_free = RamBreakdown::from_mb(8192, 4096, 12000);
        assert_eq!(clamped_free.free_mb, 8192);
        assert_eq!(clamped_free.standby_mb, 0);
        assert_eq!(clamped_free.in_use_mb, 0);
        assert_eq!(clamped_free.in_use_ratio, 0.0);
        assert_eq!(clamped_free.standby_ratio, 0.0);

        let clamped_sum = RamBreakdown::from_mb(8192, 6000, 4000);
        assert_eq!(clamped_sum.free_mb, 4000);
        assert_eq!(clamped_sum.standby_mb, 4192);
        assert_eq!(clamped_sum.in_use_mb, 0);
        assert!(clamped_sum.in_use_ratio + clamped_sum.standby_ratio <= 1.0);

        let max_overflow = RamBreakdown::from_mb(16384, u64::MAX, u64::MAX);
        assert_eq!(max_overflow.free_mb, 16384);
        assert_eq!(max_overflow.standby_mb, 0);
        assert_eq!(max_overflow.in_use_mb, 0);

        for total in [1u64, 3, 7, 13, 997, 32767, 65535] {
            for standby in [0u64, 1, total / 3, total / 2, total] {
                let b = RamBreakdown::from_mb(total, standby, 0);
                assert!((0.0..=1.0).contains(&b.in_use_ratio));
                assert!((0.0..=1.0).contains(&b.standby_ratio));
                assert!(b.in_use_ratio + b.standby_ratio <= 1.0);
                assert_eq!(b.in_use_mb + b.standby_mb + b.free_mb, total);
            }
        }

        assert_eq!(format_gb_short_ru(0), "0 МБ");
        assert_eq!(format_gb_short_ru(512), "512 МБ");
        assert_eq!(format_gb_short_ru(1023), "1023 МБ");
        assert_eq!(format_gb_short_ru(1024), "1.0 ГБ");
        assert_eq!(format_gb_short_ru(11674), "11.4 ГБ");
        assert_eq!(format_gb_short_ru(32768), "32.0 ГБ");

        #[cfg(target_os = "windows")]
        {
            let live = query_ram_breakdown_sync().expect("query live Windows RAM breakdown");
            assert!(live.total_mb > 0);
            assert_eq!(live.in_use_mb + live.standby_mb + live.free_mb, live.total_mb);
            assert!((0.0..=1.0).contains(&live.in_use_ratio));
            assert!((0.0..=1.0).contains(&live.standby_ratio));
            assert!(live.in_use_ratio + live.standby_ratio <= 1.0);
            assert!(!win_hw::is_window_visible_non_iconic(0));
        }
    }
}
