pub mod actions;
pub mod amd_adlx;
pub mod autostart;
pub mod config;
pub mod debloat;
pub mod gpu_preferences;
pub mod irq_affinity;
pub mod kernel_power_gpu;
pub mod net_stack;
pub mod preview;
pub mod processes;
pub mod registry_tweaks;
pub mod repairs;
pub mod restore_point;
pub mod scm_manager;
pub mod state_engine;
pub mod startup_quarantine;
pub mod storage_input;
pub mod timer;
pub mod types;
pub mod updater;
#[cfg(target_os = "windows")]
pub mod win_hw;

pub use actions::*;
pub use amd_adlx::*;
pub use autostart::*;
pub use config::*;
pub use debloat::*;
pub use gpu_preferences::*;
pub use irq_affinity::*;
pub use kernel_power_gpu::*;
pub use net_stack::*;
pub use preview::*;
pub use processes::*;
pub use registry_tweaks::*;
pub use repairs::*;
pub use scm_manager::*;
pub use state_engine::*;
pub use startup_quarantine::*;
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
    use crate::themes::AppLanguage;

    #[test]
    fn test_core_protection_guards() {
        let lists = read_services_lists_sync().expect("load service lists");
        for svc in ["FACEIT", "zapret", "WinDivert", "WinDivert14"] {
            assert!(lists.whitelist.iter().any(|s| s == svc));
            assert!(!lists.blacklist.iter().any(|s| s.name.eq_ignore_ascii_case(svc)));
        }
        for svc in [
            "NgcSvc",
            "NgcCtnrSvc",
            "WbioSrvc",
            "wlidsvc",
            "CredentialEnrollmentManagerUserSvc",
            "TextInputManagementService",
        ] {
            assert!(lists.whitelist.iter().any(|s| s == svc), "missing whitelist: {svc}");
            assert!(
                !lists.blacklist.iter().any(|s| s.name.eq_ignore_ascii_case(svc)),
                "forbidden blacklist: {svc}"
            );
            assert!(is_immutable_core_service(svc), "missing core guard: {svc}");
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

    #[test]
    fn test_dry_run_preview_bilingual_protections_and_rollback() {
        for lang in [AppLanguage::Ru, AppLanguage::En] {
            let preview = build_dry_run_preview(None, &TuningConfig::default(), lang, true);
            assert!(!preview.hardware_summary.trim().is_empty());
            assert!(!preview.services_summary.trim().is_empty());
            assert!(!preview.processes_summary.trim().is_empty());
            assert!(preview.tweak_items.len() >= 4);
            assert!(preview.protection_items.len() >= 3);
            assert!(preview.rollback_items.len() >= 3);

            let tweak_blob = preview
                .tweak_items
                .iter()
                .map(|t| format!("{} {} {}", t.title, t.detail, t.badge))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(tweak_blob.contains(&DEBLOAT_TARGETS.len().to_string()));
            assert!(tweak_blob.contains(&ETW_TELEMETRY_AUTOLOGGERS.len().to_string()));
            assert!(tweak_blob.contains("30"));
            assert!(!tweak_blob.contains("29 reversible"));
            assert!(!tweak_blob.contains("29 обратимых"));
            assert!(!tweak_blob.contains("Defender RT"));
            assert!(!tweak_blob.contains("tscsyncpolicy Enhanced"));
            assert!(tweak_blob.contains("disabledynamictick"));
            assert!(tweak_blob.contains("tscsyncpolicy"));
            assert!(tweak_blob.contains("Invariant TSC"));

            let prot_blob = preview
                .protection_items
                .iter()
                .map(|p| format!("{} {} {}", p.title, p.detail, p.badge))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(prot_blob.contains("Zapret") || prot_blob.contains("zapret"));
            assert!(prot_blob.contains("WinDivert"));
            assert!(prot_blob.contains("FACEIT") || prot_blob.contains("Vanguard"));

            let roll_blob = preview
                .rollback_items
                .iter()
                .map(|r| format!("{} {} {}", r.title, r.detail, r.badge))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(roll_blob.contains("active_state.json"));
            assert!(roll_blob.contains("RunOnce"));
            assert!(roll_blob.contains("SYSTEM"));
        }
    }

    #[test]
    fn test_benchmark_report_markdown_scrubs_pii_and_keeps_signature() {
        let scrubbed_secret = sanitize_report_field_with_secrets(
            r"Ryzen 7 on GAMING-RIG-42 C:\Users\SecretPlayer\Desktop\cs2.exe /home/alice/games",
            &["GAMING-RIG-42", "SecretPlayer"],
        );
        assert!(!scrubbed_secret.contains("SecretPlayer"));
        assert!(!scrubbed_secret.contains("GAMING-RIG-42"));
        assert!(!scrubbed_secret.contains(r"C:\Users\SecretPlayer"));
        assert!(!scrubbed_secret.contains("/home/alice"));
        assert!(scrubbed_secret.contains("[redacted-path]"));
        assert!(scrubbed_secret.contains("[redacted]"));

        let user_path = r"C:\Users\SensitiveName\Games\CS2";
        let report = SessionReport {
            os_version: "Windows 11 24H2 (Build 26100.2605)".to_string(),
            cpu: format!("AMD Ryzen 7 7800X3D ({})", user_path),
            gpu: "NVIDIA GeForce RTX 4080 SUPER".to_string(),
            standby_cleared_mb: 4300.8,
            timer_status: "0.500 ms (Locked)".to_string(),
            duration: "01:48:24".to_string(),
            watchdog_status: "Armed (HKLM\\RunOnce + SYSTEM Watchdog)".to_string(),
            profile_label: "CS2 (Counter-Strike 2)".to_string(),
        };

        for lang in [AppLanguage::Ru, AppLanguage::En] {
            let md = format_benchmark_report_markdown(&report, lang);
            assert!(md.contains("```markdown"));
            assert!(md.contains(REPORT_SIGNATURE));
            assert!(!md.contains("SensitiveName"));
            assert!(md.contains("[redacted-path]"));
            if let Ok(uname) = std::env::var("USERNAME") {
                if uname.trim().len() >= 2 {
                    assert!(!md.contains(uname.trim()));
                }
            }
            if let Ok(cname) = std::env::var("COMPUTERNAME") {
                if cname.trim().len() >= 2 {
                    assert!(!md.contains(cname.trim()));
                }
            }
        }
    }

    #[test]
    fn test_parse_launch_args_demo_mode_and_overrides() {
        let defaults = parse_launch_args::<Vec<&str>, &str>(Vec::new());
        assert_eq!(defaults, LaunchOptions::default());

        let parsed = parse_launch_args([
            "--demo-mode",
            "--lang=en",
            "--theme",
            "emerald-ops",
            "--hud",
            "--mini-hud",
            "--tab=4",
        ]);
        assert!(parsed.demo_mode);
        assert!(!parsed.start_in_tray);
        assert_eq!(parsed.lang_override, Some(AppLanguage::En));
        assert_eq!(parsed.theme_override.as_deref(), Some("emerald-ops"));
        assert_eq!(parsed.hud_override, Some(true));
        assert!(parsed.mini_hud);
        assert_eq!(parsed.tab_override, Some(4));

        let alt = parse_launch_args(["--demo", "--tray", "--no-hud", "--lang", "ru", "--tab=99"]);
        assert!(alt.demo_mode);
        assert!(alt.start_in_tray);
        assert_eq!(alt.lang_override, Some(AppLanguage::Ru));
        assert_eq!(alt.hud_override, Some(false));
        assert_eq!(alt.tab_override, Some(4));

        assert_eq!(parse_launch_args(["--tab=5"]).tab_override, Some(4));
        assert_eq!(parse_launch_args(["--tab=-2"]).tab_override, Some(0));
    }

    #[test]
    fn test_demo_builders_realistic_and_bilingual() {
        let st_ru = build_demo_system_status(AppLanguage::Ru);
        let st_en = build_demo_system_status(AppLanguage::En);
        assert_eq!(st_ru.mode, "Gaming");
        assert_eq!(st_en.mode, "Gaming");
        assert!(st_ru.profile.contains("CS2"));
        assert_ne!(st_ru.hardware.ram, st_en.hardware.ram);

        let bd = build_demo_ram_breakdown();
        assert_eq!(bd.total_mb, 32768);
        assert!(bd.in_use_ratio + bd.standby_ratio <= 1.0);

        let procs = build_demo_processes_snapshot(None);
        assert!(procs.processes.iter().any(|p| p.name.eq_ignore_ascii_case("cs2")));
        assert!(procs
            .processes
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case("winws2") && p.is_protected));
        assert!(procs
            .processes
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case("FACEITClient") && p.is_protected));

        let svcs = build_demo_services_lists(None);
        assert!(!svcs.blacklist.is_empty());
        assert!(!svcs.all_installed_services.is_empty());
        assert!(!svcs.feature_packs.is_empty());
    }

    #[test]
    fn test_updater_curl_tls_profiles_and_no_insecure_downgrade() {
        use crate::backend::updater::{build_curl_github_args, CurlTlsProfile};

        let url = "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/v4.3.1/UltraGamingMode-Setup.exe";
        for profile in [
            CurlTlsProfile::ModernBestEffort,
            CurlTlsProfile::ModernLegacyNoFlag,
            CurlTlsProfile::Tls12Http11BestEffort,
            CurlTlsProfile::Tls12Http11LegacyNoFlag,
        ] {
            let args = build_curl_github_args("-fsSL", profile, "6", "180", &["-o", "pkg.part"], url);
            assert_eq!(args[0], "-q");
            assert_eq!(args[1], "-fsSL");
            assert!(args.windows(2).any(|w| w == ["--proto", "=https"]));
            assert!(args.windows(2).any(|w| w == ["--proto-redir", "=https"]));
            assert!(args.windows(2).any(|w| w == ["--connect-timeout", "10"]));
            assert!(args.windows(2).any(|w| w == ["--", url]));
            for forbidden in ["-k", "--insecure", "--ssl-no-revoke"] {
                assert!(
                    !args.iter().any(|a| a == forbidden),
                    "forbidden TLS-weakening flag '{}' found in {:?}",
                    forbidden,
                    profile
                );
            }
        }

        let modern = build_curl_github_args(
            "-fsSL",
            CurlTlsProfile::ModernBestEffort,
            "6",
            "180",
            &[],
            url,
        );
        assert!(modern.iter().any(|a| a == "--ssl-revoke-best-effort"));
        assert!(!modern.iter().any(|a| a == "--http1.1"));

        let tls12 = build_curl_github_args(
            "-fsSL",
            CurlTlsProfile::Tls12Http11BestEffort,
            "6",
            "180",
            &[],
            url,
        );
        assert!(tls12.iter().any(|a| a == "--ssl-revoke-best-effort"));
        assert!(tls12.iter().any(|a| a == "--tlsv1.2"));
        assert!(tls12.windows(2).any(|w| w == ["--tls-max", "1.2"]));
        assert!(tls12.iter().any(|a| a == "--http1.1"));

        let legacy = build_curl_github_args(
            "-fsSL",
            CurlTlsProfile::Tls12Http11LegacyNoFlag,
            "6",
            "180",
            &[],
            url,
        );
        assert!(!legacy.iter().any(|a| a == "--ssl-revoke-best-effort"));
        assert!(!legacy.iter().any(|a| a == "--tls-max"));
        assert!(legacy.iter().any(|a| a == "--tlsv1.2"));
        assert!(legacy.iter().any(|a| a == "--http1.1"));
    }

    #[test]
    fn test_bilingual_release_notes_preview_and_updater_errors() {
        let bilingual_notes = concat!(
            "- Повышена устойчивость автообновления через GitHub CDN (Schannel TLS / DPI)\n",
            "- Полировка тактического режима HUD и двуязычных уведомлений RU / EN\n",
            "- Hardened GitHub CDN self-updater TLS resilience and Tactical HUD micro-polish\n",
            "\n",
            "### Проверка по SHA-256 на VirusTotal / VirusTotal Hash Lookup\n",
            "- `UltraGamingMode.exe`: https://www.virustotal.com/gui/file/deadbeef\n"
        );
        assert_eq!(
            format_release_notes_preview_lang(bilingual_notes, AppLanguage::Ru),
            "- Повышена устойчивость автообновления через GitHub CDN (Schannel TLS / DPI)\n- Полировка тактического режима HUD и двуязычных уведомлений RU / EN"
        );
        assert_eq!(
            format_release_notes_preview_lang(bilingual_notes, AppLanguage::En),
            "- Hardened GitHub CDN self-updater TLS resilience and Tactical HUD micro-polish"
        );

        // Monolingual fallbacks never return empty when notes only exist in one language
        let ru_only = "- Исправлена задержка системного таймера";
        assert_eq!(
            format_release_notes_preview_lang(ru_only, AppLanguage::En),
            ru_only
        );
        let en_only = "- Improved standby memory purge responsiveness";
        assert_eq!(
            format_release_notes_preview_lang(en_only, AppLanguage::Ru),
            en_only
        );

        let schannel_err =
            "curl: (35) schannel: failed to receive handshake, SSL/TLS connection failed";
        let msg_ru = format_curl_failure_lang(schannel_err, Some(35), 3, AppLanguage::Ru);
        let msg_en = format_curl_failure_lang(schannel_err, Some(35), 3, AppLanguage::En);
        assert!(msg_ru.contains("TLS") && msg_ru.contains("GitHub Releases") && msg_ru.contains("curl: (35)"));
        assert!(msg_en.contains("TLS") && msg_en.contains("GitHub Releases") && msg_en.contains("curl: (35)"));

        let timeout_en = format_curl_failure_lang("", Some(28), 3, AppLanguage::En);
        assert!(timeout_en.contains("timed out") && timeout_en.contains("curl exit Some(28)"));

        let bad_url_en = validate_release_update_urls_lang(
            "https://evil.example.com/UltraGamingMode.exe",
            "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/v9.9.0/SHA256SUMS.txt",
            "UltraGamingMode.exe",
            "4.3.0",
            AppLanguage::En,
        )
        .unwrap_err();
        assert!(bad_url_en.contains("GitHub"));

        let bad_hash_en = verify_sha256_manifest_lang(
            "0000000000000000000000000000000000000000000000000000000000000000  UltraGamingMode.exe\n",
            "UltraGamingMode.exe",
            b"MZ_payload",
            AppLanguage::En,
        )
        .unwrap_err();
        assert!(bad_hash_en.contains("SHA-256 checksum mismatch"));
    }

    #[test]
    fn test_native_verify_engine_suite_and_watchdog_xml() {
        let tmp = std::env::temp_dir().join(format!(
            "ugm_native_verify_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        sync_embedded_runtime(&tmp).expect("materialize embedded runtime configs");

        for lang in [AppLanguage::Ru, AppLanguage::En] {
            let res = run_verify_engine_sync_lang(&tmp, lang).expect("native verify suite");
            assert!(res.success, "verify failed ({:?}): {}", lang, res.message);
            assert!(res.message.contains("TEST RESULTS: 6 Tests Run | 0 Failures"));
        }

        let xml = build_watchdog_task_xml(
            "S-1-5-21-1000-2000-3000-1001",
            r"C:\Program Files\UltraGamingMode\UltraGamingMode.exe",
            "--watchdog-boot",
        );
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<Arguments>--watchdog-boot</Arguments>"));
        assert!(xml.contains("<Hidden>true</Hidden>"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
