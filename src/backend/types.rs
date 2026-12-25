use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::themes::AppLanguage;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "RagTagsky/Win11-Gaming-Optimizer";
pub const GITHUB_REPO_URL: &str = "https://github.com/RagTagsky/Win11-Gaming-Optimizer";
pub const GITHUB_LICENSE_URL: &str =
    "https://github.com/RagTagsky/Win11-Gaming-Optimizer/blob/main/LICENSE";
pub const GITHUB_RELEASES_URL: &str =
    "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases";
pub const REPORT_SIGNATURE: &str =
    "Optimized with Win11-Gaming-Optimizer (Rust + Slint, Open Source) — https://github.com/RagTagsky/Win11-Gaming-Optimizer";

#[cfg(target_os = "windows")]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x08000000;

pub struct EmbeddedAsset {
    pub rel_path: &'static str,
    pub bytes: &'static [u8],
    pub preserve_if_exists: bool,
}

pub const EMBEDDED_RUNTIME_ASSETS: &[EmbeddedAsset] = &[
    EmbeddedAsset {
        rel_path: "Config/services_blacklist.json",
        bytes: include_bytes!("../../Config/services_blacklist.json"),
        preserve_if_exists: true,
    },
    EmbeddedAsset {
        rel_path: "Config/services_whitelist.json",
        bytes: include_bytes!("../../Config/services_whitelist.json"),
        preserve_if_exists: true,
    },
    EmbeddedAsset {
        rel_path: "Config/service_descriptions.json",
        bytes: include_bytes!("../../Config/service_descriptions.json"),
        preserve_if_exists: false,
    },
    EmbeddedAsset {
        rel_path: "Config/process_descriptions.json",
        bytes: include_bytes!("../../Config/process_descriptions.json"),
        preserve_if_exists: false,
    },
    EmbeddedAsset {
        rel_path: "Config/startup_apps.json",
        bytes: include_bytes!("../../Config/startup_apps.json"),
        preserve_if_exists: true,
    },
    EmbeddedAsset {
        rel_path: "Config/tuning.json",
        bytes: include_bytes!("../../Config/tuning.json"),
        preserve_if_exists: true,
    },
];

pub(crate) static RUNTIME_ROOT_CACHE: OnceLock<PathBuf> = OnceLock::new();
pub(crate) static BACKUPS_ACL_INIT: OnceLock<()> = OnceLock::new();
pub static ALLOW_APP_EXIT: AtomicBool = AtomicBool::new(false);
pub static MODE_ACTION_BUSY: AtomicBool = AtomicBool::new(false);
pub static TIMER_LOCKED: AtomicBool = AtomicBool::new(false);
pub static START_IN_TRAY: AtomicBool = AtomicBool::new(false);
pub static PENDING_RESTORE_TRIGGERED: AtomicBool = AtomicBool::new(false);
pub static DEMO_MODE: AtomicBool = AtomicBool::new(false);
pub static SESSION_STANDBY_CLEARED_TENTHS_MB: AtomicU64 = AtomicU64::new(0);

pub fn is_demo_mode() -> bool {
    DEMO_MODE.load(Ordering::SeqCst)
}

pub fn add_standby_cleared_mb(mb: f64) {
    if mb.is_finite() && mb > 0.0 {
        let tenths = (mb * 10.0).round().max(0.0) as u64;
        SESSION_STANDBY_CLEARED_TENTHS_MB.fetch_add(tenths, Ordering::SeqCst);
    }
}

pub fn reset_standby_cleared_mb() {
    SESSION_STANDBY_CLEARED_TENTHS_MB.store(0, Ordering::SeqCst);
}

pub fn get_standby_cleared_mb() -> f64 {
    (SESSION_STANDBY_CLEARED_TENTHS_MB.load(Ordering::SeqCst) as f64) / 10.0
}

#[inline]
pub const fn tr(lang: AppLanguage, en: &'static str, ru: &'static str) -> &'static str {
    match lang {
        AppLanguage::En => en,
        AppLanguage::Ru => ru,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub start_in_tray: bool,
    pub demo_mode: bool,
    pub theme_override: Option<String>,
    pub lang_override: Option<AppLanguage>,
    pub hud_override: Option<bool>,
    pub mini_hud: bool,
    pub tab_override: Option<i32>,
}

pub fn parse_launch_args<I, S>(args: I) -> LaunchOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = LaunchOptions::default();
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        let s = arg.as_ref().trim();
        if s.eq_ignore_ascii_case("--tray") || s.eq_ignore_ascii_case("--minimized") {
            opts.start_in_tray = true;
        } else if s.eq_ignore_ascii_case("--demo-mode") || s.eq_ignore_ascii_case("--demo") {
            opts.demo_mode = true;
        } else if s.eq_ignore_ascii_case("--hud") {
            opts.hud_override = Some(true);
        } else if s.eq_ignore_ascii_case("--no-hud") {
            opts.hud_override = Some(false);
        } else if s.eq_ignore_ascii_case("--mini-hud") {
            opts.mini_hud = true;
        } else if let Some(val) = s
            .strip_prefix("--theme=")
            .or_else(|| s.strip_prefix("--THEME="))
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                opts.theme_override = Some(trimmed.to_string());
            }
        } else if s.eq_ignore_ascii_case("--theme") {
            if let Some(next) = iter.next() {
                let trimmed = next.as_ref().trim();
                if !trimmed.is_empty() {
                    opts.theme_override = Some(trimmed.to_string());
                }
            }
        } else if let Some(val) = s
            .strip_prefix("--lang=")
            .or_else(|| s.strip_prefix("--LANG="))
        {
            if let Some(lang) = AppLanguage::parse(val) {
                opts.lang_override = Some(lang);
            }
        } else if s.eq_ignore_ascii_case("--lang") {
            if let Some(next) = iter.next() {
                if let Some(lang) = AppLanguage::parse(next.as_ref()) {
                    opts.lang_override = Some(lang);
                }
            }
        } else if let Some(val) = s.strip_prefix("--tab=") {
            if let Ok(idx) = val.trim().parse::<i32>() {
                opts.tab_override = Some(idx.clamp(0, 5));
            }
        }
    }
    opts
}

pub const MIN_AUTO_PURGE_RAM_THRESHOLD_MB: u32 = 512;
pub const MAX_AUTO_PURGE_RAM_THRESHOLD_MB: u32 = 16384;
pub const DEFAULT_AUTO_PURGE_RAM_THRESHOLD_MB: u32 = 2048;
pub const AUTO_PURGE_RAM_POLL_SECS: u64 = 60;
pub const AUTO_PURGE_RAM_COOLDOWN_SECS: u64 = 180;

pub struct ModeActionGuard;

impl Drop for ModeActionGuard {
    fn drop(&mut self) {
        MODE_ACTION_BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn try_acquire_mode_action_guard() -> Option<ModeActionGuard> {
    if MODE_ACTION_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        Some(ModeActionGuard)
    } else {
        None
    }
}

pub(crate) struct CachedHardwareStatic {
    pub(crate) cpu: String,
    pub(crate) gpu: String,
}

pub(crate) static HW_STATIC_CACHE: OnceLock<CachedHardwareStatic> = OnceLock::new();

#[derive(Clone)]
pub(crate) struct CachedActiveState {
    pub(crate) path: PathBuf,
    pub(crate) modified: Option<std::time::SystemTime>,
    pub(crate) len: u64,
    pub(crate) mode: String,
    pub(crate) active_since: Option<String>,
    pub(crate) state_cpu: Option<String>,
    pub(crate) state_gpu: Option<String>,
    pub(crate) state_ram_gb: Option<f64>,
    pub(crate) localized_service_names: std::collections::HashMap<String, String>,
}

#[derive(Clone, Default)]
pub struct ExeMetadata {
    pub display_name: Option<String>,
    pub file_description: Option<String>,
    pub product_name: Option<String>,
    pub company_name: Option<String>,
}

pub(crate) static ACTIVE_STATE_CACHE: Mutex<Option<CachedActiveState>> = Mutex::new(None);
pub(crate) static EXE_METADATA_CACHE: Mutex<Option<std::collections::HashMap<String, ExeMetadata>>> =
    Mutex::new(None);
pub(crate) static SERVICE_SCM_DESC_CACHE: Mutex<Option<std::collections::HashMap<String, Option<String>>>> =
    Mutex::new(None);
pub(crate) static STARTUP_MIGRATION_LOGS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub(crate) fn record_startup_migration_log(level: &str, message: impl Into<String>) {
    if let Ok(mut guard) = STARTUP_MIGRATION_LOGS.lock() {
        guard.push((level.to_string(), message.into()));
    }
}

pub fn take_startup_migration_logs() -> Vec<(String, String)> {
    if let Ok(mut guard) = STARTUP_MIGRATION_LOGS.lock() {
        std::mem::take(&mut *guard)
    } else {
        Vec::new()
    }
}

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn default_auto_purge_ram_threshold_mb() -> u32 {
    DEFAULT_AUTO_PURGE_RAM_THRESHOLD_MB
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HardwareInfo {
    pub cpu: String,
    pub gpu: String,
    pub ram: String,
    pub display: String,
    #[serde(rename = "dpcLatency")]
    pub dpc_latency: String,
    #[serde(rename = "mpoStatus")]
    pub mpo_status: String,
    #[serde(rename = "timerResolution", default)]
    pub timer_resolution: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct RamBreakdown {
    pub total_mb: u64,
    pub in_use_mb: u64,
    pub standby_mb: u64,
    pub free_mb: u64,
    pub in_use_ratio: f32,
    pub standby_ratio: f32,
}

impl RamBreakdown {
    pub fn from_mb(total_mb: u64, standby_mb: u64, free_mb: u64) -> Self {
        let clamped_free = free_mb.min(total_mb);
        let max_standby = total_mb.saturating_sub(clamped_free);
        let clamped_standby = standby_mb.min(max_standby);
        let in_use_mb = total_mb.saturating_sub(clamped_free.saturating_add(clamped_standby));

        let (in_use_ratio, standby_ratio) = if total_mb == 0 {
            (0.0, 0.0)
        } else {
            let total_f = total_mb as f64;
            let use_r = ((in_use_mb as f64 / total_f) as f32).clamp(0.0, 1.0);
            let max_st_r = (1.0_f32 - use_r).max(0.0);
            let mut st_r = ((clamped_standby as f64 / total_f) as f32).clamp(0.0, max_st_r);
            while st_r > 0.0 && use_r + st_r > 1.0 {
                st_r = f32::from_bits(st_r.to_bits() - 1);
            }
            (use_r, st_r)
        };

        Self {
            total_mb,
            in_use_mb,
            standby_mb: clamped_standby,
            free_mb: clamped_free,
            in_use_ratio,
            standby_ratio,
        }
    }
}

pub fn format_gb_short(mb: u64, lang: AppLanguage) -> String {
    match lang {
        AppLanguage::En => {
            if mb >= 1024 {
                format!("{:.1} GB", (mb as f64) / 1024.0)
            } else {
                format!("{} MB", mb)
            }
        }
        AppLanguage::Ru => format_gb_short_ru(mb),
    }
}

pub fn format_gb_short_ru(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} ГБ", (mb as f64) / 1024.0)
    } else {
        format!("{} МБ", mb)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionReport {
    pub os_version: String,
    pub cpu: String,
    pub gpu: String,
    pub standby_cleared_mb: f64,
    pub timer_status: String,
    pub duration: String,
    pub watchdog_status: String,
    pub profile_label: String,
}

pub fn format_duration_hms(total_secs: u64) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    format!("{:02}:{:02}:{:02}", hours, mins, secs)
}

fn scrub_case_insensitive(input: &str, needle_raw: &str, replacement: &str) -> String {
    let needle = needle_raw.trim();
    if needle.len() < 2 {
        return input.to_string();
    }
    // to_ascii_lowercase preserves exact UTF-8 byte offsets and char boundaries
    let lower = input.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    if !lower.contains(&needle_lower) {
        return input.to_string();
    }
    let mut rebuilt = String::with_capacity(input.len());
    let mut idx = 0usize;
    while let Some(pos) = lower[idx..].find(&needle_lower) {
        let start = idx + pos;
        let end = start + needle_lower.len();
        if input.is_char_boundary(start) && input.is_char_boundary(end) {
            rebuilt.push_str(&input[idx..start]);
            rebuilt.push_str(replacement);
            idx = end;
        } else {
            // Advance safely by one char
            if let Some(ch) = input[idx..].chars().next() {
                rebuilt.push(ch);
                idx += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    rebuilt.push_str(&input[idx..]);
    rebuilt
}

fn scrub_user_paths(input: &str) -> String {
    let mut out = input.to_string();
    for marker in [":\\users\\", ":/users/", "/users/", "/home/"] {
        loop {
            let lower = out.to_ascii_lowercase();
            let Some(pos) = lower.find(marker) else {
                break;
            };
            // Include drive letter if marker starts with ":\" or ":/"
            let start = if marker.starts_with(':') && pos >= 1 && out.as_bytes()[pos - 1].is_ascii_alphabetic() {
                pos - 1
            } else {
                pos
            };
            let rest_start = pos + marker.len();
            let rest_len = out[rest_start..]
                .chars()
                .take_while(|c| !c.is_whitespace() && !matches!(c, ')' | ']' | '"' | '\'' | ',' | ';'))
                .map(|c| c.len_utf8())
                .sum::<usize>();
            let end = rest_start + rest_len;
            if out.is_char_boundary(start) && out.is_char_boundary(end) && end > start {
                let mut next = String::with_capacity(out.len());
                next.push_str(&out[..start]);
                next.push_str("[redacted-path]");
                next.push_str(&out[end..]);
                out = next;
            } else {
                break;
            }
        }
    }
    out
}

pub fn sanitize_report_field_with_secrets(raw: &str, secrets: &[&str]) -> String {
    let mut s = raw.replace(['\r', '\n'], " ").trim().to_string();
    s = scrub_user_paths(&s);
    for secret in secrets {
        s = scrub_case_insensitive(&s, secret, "[redacted]");
    }
    let s = s.trim();
    if s.is_empty() {
        "—".to_string()
    } else {
        s.to_string()
    }
}

pub fn sanitize_report_field(raw: &str) -> String {
    let mut env_vals: Vec<String> = Vec::new();
    for env_key in ["USERPROFILE", "COMPUTERNAME", "USERNAME", "USERDOMAIN"] {
        if let Ok(val) = std::env::var(env_key) {
            let t = val.trim().to_string();
            if t.len() >= 2 {
                env_vals.push(t);
            }
        }
    }
    let refs: Vec<&str> = env_vals.iter().map(|s| s.as_str()).collect();
    sanitize_report_field_with_secrets(raw, &refs)
}

pub fn format_benchmark_report_markdown(report: &SessionReport, lang: AppLanguage) -> String {
    let os_v = sanitize_report_field(&report.os_version);
    let cpu = sanitize_report_field(&report.cpu);
    let gpu = sanitize_report_field(&report.gpu);
    let timer = sanitize_report_field(&report.timer_status);
    let duration = sanitize_report_field(&report.duration);
    let watchdog = sanitize_report_field(&report.watchdog_status);
    let profile = sanitize_report_field(&report.profile_label);

    let cleared_str = if report.standby_cleared_mb >= 1024.0 {
        match lang {
            AppLanguage::En => format!("{:.1} GB", report.standby_cleared_mb / 1024.0),
            AppLanguage::Ru => format!("{:.1} ГБ", report.standby_cleared_mb / 1024.0),
        }
    } else if report.standby_cleared_mb > 0.0 {
        match lang {
            AppLanguage::En => format!("{:.0} MB", report.standby_cleared_mb.round()),
            AppLanguage::Ru => format!("{:.0} МБ", report.standby_cleared_mb.round()),
        }
    } else {
        match lang {
            AppLanguage::En => "0 MB".to_string(),
            AppLanguage::Ru => "0 МБ".to_string(),
        }
    };

    match lang {
        AppLanguage::En => format!(
            "```markdown\n\
### Ultra Gaming Mode v{ver} — Session Benchmark Report\n\
- **Profile:** {profile}\n\
- **OS:** {os_v}\n\
- **CPU:** {cpu}\n\
- **GPU:** {gpu}\n\
- **Standby RAM Cleared:** {cleared_str}\n\
- **Timer Resolution:** {timer}\n\
- **Session Duration:** {duration}\n\
- **Watchdog Rollback:** {watchdog}\n\
```\n\
{sig}",
            ver = APP_VERSION,
            sig = REPORT_SIGNATURE
        ),
        AppLanguage::Ru => format!(
            "```markdown\n\
### Ultra Gaming Mode v{ver} — Отчёт игровой сессии\n\
- **Профиль:** {profile}\n\
- **ОС:** {os_v}\n\
- **Процессор:** {cpu}\n\
- **Видеокарта:** {gpu}\n\
- **Очищено Standby RAM:** {cleared_str}\n\
- **Системный таймер:** {timer}\n\
- **Длительность сессии:** {duration}\n\
- **Откат Watchdog:** {watchdog}\n\
```\n\
{sig}",
            ver = APP_VERSION,
            sig = REPORT_SIGNATURE
        ),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TuningConfig {
    #[serde(rename = "AutoLockTimerInGaming", default = "default_true")]
    pub auto_lock_timer_in_gaming: bool,
    #[serde(rename = "AutoPurgeRamInGaming", default = "default_true")]
    pub auto_purge_ram_in_gaming: bool,
    #[serde(
        rename = "AutoPurgeRamThresholdMB",
        default = "default_auto_purge_ram_threshold_mb"
    )]
    pub auto_purge_ram_threshold_mb: u32,
    #[serde(rename = "QuickBoostAutoWatch", default)]
    pub quick_boost_auto_watch: bool,
    #[serde(rename = "EcoQosThrottleEnabled", default = "default_true")]
    pub eco_qos_throttle_enabled: bool,
    #[serde(rename = "CustomGames", default)]
    pub custom_games: Vec<String>,
    #[serde(rename = "IrqAffinityEnabled", default = "default_true")]
    pub irq_affinity_enabled: bool,
    #[serde(rename = "UsbSelectiveSuspendOff", default = "default_true")]
    pub usb_selective_suspend_off: bool,
    #[serde(rename = "NvmeLatencyOff", default = "default_true")]
    pub nvme_latency_off: bool,
    #[serde(rename = "MemoryCompressionOff32GB", default = "default_true")]
    pub memory_compression_off_32gb: bool,
    #[serde(rename = "NvidiaShaderCache10GB", default = "default_true")]
    pub nvidia_shader_cache_10gb: bool,
    #[serde(rename = "RawMouse1To1", default)]
    pub raw_mouse_1to1: bool,
}

impl Default for TuningConfig {
    fn default() -> Self {
        Self {
            auto_lock_timer_in_gaming: true,
            auto_purge_ram_in_gaming: true,
            auto_purge_ram_threshold_mb: DEFAULT_AUTO_PURGE_RAM_THRESHOLD_MB,
            quick_boost_auto_watch: false,
            eco_qos_throttle_enabled: true,
            custom_games: Vec::new(),
            irq_affinity_enabled: true,
            usb_selective_suspend_off: true,
            nvme_latency_off: true,
            memory_compression_off_32gb: true,
            nvidia_shader_cache_10gb: true,
            raw_mouse_1to1: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AutostartStatus {
    pub enabled: bool,
    #[serde(rename = "startInTray")]
    pub start_in_tray: bool,
    #[serde(rename = "taskExists")]
    pub task_exists: bool,
    #[serde(rename = "pathMatches")]
    pub path_matches: bool,
    #[serde(rename = "isElevatedTask")]
    pub is_elevated_task: bool,
    #[serde(rename = "currentExePath")]
    pub current_exe_path: String,
    #[serde(rename = "registeredCommand", default)]
    pub registered_command: Option<String>,
    #[serde(rename = "isAdminSession")]
    pub is_admin_session: bool,
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ServiceDescriptionEntry {
    #[serde(rename = "summaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "summaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "canDisableRu", default)]
    pub can_disable_ru: String,
    #[serde(rename = "canDisableEn", default)]
    pub can_disable_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
}

impl ServiceDescriptionEntry {
    pub fn localized_summary(&self, lang: AppLanguage) -> &str {
        match lang {
            AppLanguage::En => {
                if !self.summary_en.trim().is_empty() {
                    &self.summary_en
                } else {
                    ""
                }
            }
            AppLanguage::Ru => &self.summary_ru,
        }
    }

    pub fn localized_can_disable(&self, lang: AppLanguage) -> &str {
        match lang {
            AppLanguage::En => {
                if !self.can_disable_en.trim().is_empty() {
                    &self.can_disable_en
                } else {
                    ""
                }
            }
            AppLanguage::Ru => &self.can_disable_ru,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ProcessDescriptionEntry {
    #[serde(rename = "displayNameRu", default)]
    pub display_name_ru: String,
    #[serde(rename = "displayNameEn", default)]
    pub display_name_en: String,
    #[serde(rename = "summaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "summaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "canDisableRu", default)]
    pub can_disable_ru: String,
    #[serde(rename = "canDisableEn", default)]
    pub can_disable_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
    #[serde(rename = "protectionKind", default, skip_serializing_if = "Option::is_none")]
    pub protection_kind: Option<String>,
}

impl ProcessDescriptionEntry {
    pub fn localized_display_name(&self, lang: AppLanguage) -> &str {
        match lang {
            AppLanguage::En => {
                if !self.display_name_en.trim().is_empty() {
                    &self.display_name_en
                } else {
                    ""
                }
            }
            AppLanguage::Ru => &self.display_name_ru,
        }
    }

    pub fn localized_summary(&self, lang: AppLanguage) -> &str {
        match lang {
            AppLanguage::En => {
                if !self.summary_en.trim().is_empty() {
                    &self.summary_en
                } else {
                    ""
                }
            }
            AppLanguage::Ru => &self.summary_ru,
        }
    }

    pub fn localized_can_disable(&self, lang: AppLanguage) -> &str {
        match lang {
            AppLanguage::En => {
                if !self.can_disable_en.trim().is_empty() {
                    &self.can_disable_en
                } else {
                    ""
                }
            }
            AppLanguage::Ru => &self.can_disable_ru,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BlacklistServiceItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "DisplayName", default)]
    pub display_name: String,
    #[serde(rename = "Category", default)]
    pub category: String,
    #[serde(rename = "Reason")]
    pub reason: String,
    #[serde(rename = "Status", default)]
    pub status: String,
    #[serde(rename = "StartType", default)]
    pub start_type: String,
    #[serde(rename = "SummaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "SummaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "CanDisableHint", default)]
    pub can_disable_hint: String,
    #[serde(rename = "CanDisableHintEn", default)]
    pub can_disable_hint_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WhitelistServiceItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Status")]
    pub status: String,
    #[serde(rename = "isCoreLocked")]
    pub is_core_locked: bool,
    #[serde(rename = "SummaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "SummaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "CanDisableHint", default)]
    pub can_disable_hint: String,
    #[serde(rename = "CanDisableHintEn", default)]
    pub can_disable_hint_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstalledServiceItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Status")]
    pub status: String,
    #[serde(rename = "StartType")]
    pub start_type: String,
    #[serde(rename = "Category")]
    pub category: String,
    pub membership: String,
    #[serde(rename = "isCoreLocked")]
    pub is_core_locked: bool,
    #[serde(rename = "disableInGaming", default)]
    pub disable_in_gaming: bool,
    #[serde(rename = "SummaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "SummaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "CanDisableHint", default)]
    pub can_disable_hint: String,
    #[serde(rename = "CanDisableHintEn", default)]
    pub can_disable_hint_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServiceFeaturePack {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_en: String,
    pub description: String,
    #[serde(default)]
    pub description_en: String,
    #[serde(rename = "keepEnabledInGame")]
    pub keep_enabled_in_game: bool,
    pub services: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServicesLists {
    pub blacklist: Vec<BlacklistServiceItem>,
    pub whitelist: Vec<String>,
    #[serde(rename = "whitelistDescriptions", default)]
    pub whitelist_descriptions: std::collections::HashMap<String, ServiceDescriptionEntry>,
    #[serde(rename = "whitelistItems", default)]
    pub whitelist_items: Vec<WhitelistServiceItem>,
    #[serde(rename = "allInstalledServices", default)]
    pub all_installed_services: Vec<InstalledServiceItem>,
    #[serde(rename = "wifiActive", default)]
    pub wifi_active: bool,
    #[serde(rename = "featurePacks", default)]
    pub feature_packs: Vec<ServiceFeaturePack>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    NsisSetup,
    WixMsi,
    Portable,
}

#[derive(Clone, Debug)]
pub struct PreparedUpdate {
    pub latest_version: String,
    pub kind: InstallKind,
    pub stage_dir: PathBuf,
    pub package_path: PathBuf,
    pub target_exe: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UpdateInfo {
    #[serde(rename = "currentVersion")]
    pub current_version: String,
    #[serde(rename = "latestVersion")]
    pub latest_version: String,
    #[serde(rename = "hasUpdate")]
    pub has_update: bool,
    #[serde(rename = "releaseUrl")]
    pub release_url: String,
    #[serde(rename = "publishedAt", default)]
    pub published_at: Option<String>,
    #[serde(rename = "releaseNotes")]
    pub release_notes: String,
    #[serde(rename = "installerUrl", default)]
    pub installer_url: Option<String>,
    #[serde(rename = "installerName", default)]
    pub installer_name: Option<String>,
    #[serde(rename = "checksumUrl", default)]
    pub checksum_url: Option<String>,
    #[serde(rename = "sizeBytes", default)]
    pub size_bytes: Option<u64>,
    #[serde(rename = "setupUrl", default)]
    pub setup_url: Option<String>,
    #[serde(rename = "setupSizeBytes", default)]
    pub setup_size_bytes: Option<u64>,
    #[serde(rename = "msiUrl", default)]
    pub msi_url: Option<String>,
    #[serde(rename = "msiSizeBytes", default)]
    pub msi_size_bytes: Option<u64>,
    #[serde(rename = "portableUrl", default)]
    pub portable_url: Option<String>,
    #[serde(rename = "portableSizeBytes", default)]
    pub portable_size_bytes: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProcessItem {
    pub pid: u32,
    pub name: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(rename = "displayNameEn", default)]
    pub display_name_en: String,
    #[serde(rename = "executablePath", default)]
    pub executable_path: String,
    #[serde(rename = "protectionKind", default)]
    pub protection_kind: Option<String>,
    #[serde(rename = "memoryMb")]
    pub memory_mb: f64,
    #[serde(rename = "isProtected")]
    pub is_protected: bool,
    #[serde(rename = "isBlacklisted")]
    pub is_blacklisted: bool,
    #[serde(rename = "isStartupProtected")]
    pub is_startup_protected: bool,
    #[serde(rename = "inStartup", default)]
    pub in_startup: bool,
    #[serde(rename = "summaryRu", default)]
    pub summary_ru: String,
    #[serde(rename = "summaryEn", default)]
    pub summary_en: String,
    #[serde(rename = "canDisableHint", default)]
    pub can_disable_hint: String,
    #[serde(rename = "canDisableHintEn", default)]
    pub can_disable_hint_en: String,
    #[serde(rename = "safetyLevel", default)]
    pub safety_level: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProcessConfigLists {
    #[serde(rename = "blacklistProcesses")]
    pub blacklist_processes: Vec<String>,
    #[serde(rename = "protectedStartupNames")]
    pub protected_startup_names: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LiveProcessesSnapshot {
    pub processes: Vec<ProcessItem>,
    #[serde(rename = "blacklistProcesses")]
    pub blacklist_processes: Vec<String>,
    #[serde(rename = "protectedStartupNames")]
    pub protected_startup_names: Vec<String>,
    #[serde(rename = "processDescriptions", default)]
    pub process_descriptions: std::collections::HashMap<String, ProcessDescriptionEntry>,
    #[serde(rename = "startupProcessNames", default)]
    pub startup_process_names: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SystemStatus {
    pub mode: String,
    pub profile: String,
    pub hardware: HardwareInfo,
    #[serde(rename = "activeSince")]
    pub active_since: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ActionResult {
    pub success: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log_entries: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DryRunEntry {
    pub title: String,
    pub detail: String,
    pub badge: String,
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DryRunPreview {
    pub hardware_summary: String,
    pub services_summary: String,
    pub services_sample: String,
    pub processes_summary: String,
    pub processes_sample: String,
    pub tweak_items: Vec<DryRunEntry>,
    pub protection_items: Vec<DryRunEntry>,
    pub rollback_items: Vec<DryRunEntry>,
}

pub(crate) const CRITICAL_PROTECTED_PROCESSES: &[&str] = &[
    "System",
    "Idle",
    "Registry",
    "Secure System",
    "Memory Compression",
    "smss",
    "csrss",
    "wininit",
    "services",
    "lsass",
    "lsm",
    "svchost",
    "fontdrvhost",
    "dwm",
    "winlogon",
    "LogonUI",
    "sihost",
    "taskhostw",
    "explorer",
    "ShellExperienceHost",
    "StartMenuExperienceHost",
    "SearchHost",
    "TextInputHost",
    "LockApp",
    "RuntimeBroker",
    "ApplicationFrameHost",
    "dllhost",
    "conhost",
    "OpenConsole",
    "WindowsTerminal",
    "ctfmon",
    "audiodg",
    "spoolsv",
    "MsMpEng",
    "NisSrv",
    "SecurityHealthService",
    "SecurityHealthSystray",
    "SgrmBroker",
    "WmiPrvSE",
    "unsecapp",
    "TrustedInstaller",
    "TiWorker",
    "msiexec",
    "powershell",
    "pwsh",
    "cmd",
    "UltraGamingMode",
    "com.ultragamingmode.optimizer",
    "msedgewebview2",
    "vgk",
    "vgc",
    "EasyAntiCheat",
    "EasyAntiCheat_EOS",
    "BEService",
    "FACEIT",
    "steam",
    "steamservice",
    "steamwebhelper",
];

pub(crate) const IMMUTABLE_CORE_SERVICES: &[&str] = &[
    "RpcSs",
    "DcomLaunch",
    "RpcEptMapper",
    "PlugPlay",
    "Power",
    "LSM",
    "SamSs",
    "EventLog",
    "BFE",
    "mpssvc",
    "ProfSvc",
    "UserManager",
    "CryptSvc",
    "KeyIso",
    "VaultSvc",
    "NgcSvc",
    "NgcCtnrSvc",
    "WbioSrvc",
    "wlidsvc",
    "CredentialEnrollmentManagerUserSvc",
    "TextInputManagementService",
    "CoreMessagingRegistrar",
    "SystemEventsBroker",
    "BrokerInfrastructure",
    "nsi",
    "Dhcp",
    "Dnscache",
    "Winmgmt",
    "Schedule",
    "TrustedInstaller",
    "Audiosrv",
    "AudioEndpointBuilder",
    "MMCSS",
];

pub(crate) struct ServiceFeaturePackDef {
    pub(crate) id: &'static str,
    pub(crate) title_ru: &'static str,
    pub(crate) title_en: &'static str,
    pub(crate) description_ru: &'static str,
    pub(crate) description_en: &'static str,
    pub(crate) services: &'static [&'static str],
}

impl ServiceFeaturePackDef {
    pub(crate) const fn title(&self, lang: AppLanguage) -> &'static str {
        match lang {
            AppLanguage::En => self.title_en,
            AppLanguage::Ru => self.title_ru,
        }
    }
}

pub(crate) const SERVICE_FEATURE_PACKS: &[ServiceFeaturePackDef] = &[
    ServiceFeaturePackDef {
        id: "wifi",
        title_ru: "Wi-Fi и мобильный интернет",
        title_en: "Wi-Fi & Cellular",
        description_ru: "Беспроводная сеть Wi-Fi, 4G/5G модем и точка доступа",
        description_en: "Wireless Wi-Fi adapter, 4G/5G cellular modem, and Mobile Hotspot",
        services: &["WlanSvc", "WwanSvc", "icssvc"],
    },
    ServiceFeaturePackDef {
        id: "bluetooth",
        title_ru: "Bluetooth",
        title_en: "Bluetooth",
        description_ru: "Беспроводные наушники, колонки, геймпады и периферия",
        description_en: "Wireless headsets, speakers, gamepads, and Bluetooth peripherals",
        services: &["bthserv", "BTAGService", "BthAvctpSvc", "BluetoothUserService"],
    },
    ServiceFeaturePackDef {
        id: "faceit",
        title_ru: "FACEIT AC",
        title_en: "FACEIT AC",
        description_ru: "Античит и клиент FACEIT для матчей CS2 (включён по умолчанию)",
        description_en: "FACEIT Anti-Cheat and client for CS2 matches (enabled by default)",
        services: &["FACEIT", "FACEITService"],
    },
    ServiceFeaturePackDef {
        id: "camera",
        title_ru: "Веб-камера",
        title_en: "Webcam",
        description_ru: "Камера для OBS, Discord, трансляций и видеозвонков",
        description_en: "Webcam frame server for OBS, Discord, streaming, and video calls",
        services: &["FrameServer", "FrameServerMonitor", "StiSvc"],
    },
    ServiceFeaturePackDef {
        id: "xbox",
        title_ru: "Xbox / Store / Геймпад",
        title_en: "Xbox / Store / Gamepad",
        description_ru: "Microsoft Store, Game Pass, Xbox Live, Game Bar и геймпад Xbox",
        description_en: "Microsoft Store, PC Game Pass, Xbox Live, Game Bar, and Xbox controller",
        services: &[
            "XblAuthManager",
            "XblGameSave",
            "XboxGipSvc",
            "XboxNetApiSvc",
            "GamingServices",
            "GamingServicesNet",
            "BcastDVRUserService",
            "InstallService",
        ],
    },
    ServiceFeaturePackDef {
        id: "vpn",
        title_ru: "VPN / PPPoE",
        title_en: "VPN / PPPoE",
        description_ru: "Подключения VPN (L2TP/IKEv2/SSTP) и проводной PPPoE",
        description_en: "Built-in VPN connections (L2TP/IKEv2/SSTP) and wired PPPoE",
        services: &["RasMan", "RasAuto", "IKEEXT", "PolicyAgent"],
    },
    ServiceFeaturePackDef {
        id: "printer",
        title_ru: "Принтер / PDF",
        title_en: "Printer / PDF",
        description_ru: "Печать документов, виртуальный принтер PDF и сканеры",
        description_en: "Document printing, virtual PDF printer, and WIA scanners",
        services: &[
            "Spooler",
            "PrintNotify",
            "PrintWorkflowUserSvc",
            "PrintDeviceConfigurationService",
            "PrintScanBrokerService",
            "Fax",
        ],
    },
];

pub fn strip_exe_suffix(name: &str) -> &str {
    let trimmed = name.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe") {
        &trimmed[..bytes.len() - 4]
    } else {
        trimmed
    }
}

pub fn is_safe_identifier(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.contains("..") {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b' '))
}

pub fn classify_process_protection(name: &str) -> Option<&'static str> {
    let clean = strip_exe_suffix(name);
    if !is_safe_identifier(clean) {
        return Some("os_core");
    }
    if ["UltraGamingMode", "com.ultragamingmode.optimizer"]
        .iter()
        .any(|p| p.eq_ignore_ascii_case(clean))
    {
        return Some("self_app");
    }
    if [
        "vgk",
        "vgc",
        "EasyAntiCheat",
        "EasyAntiCheat_EOS",
        "BEService",
        "FACEIT",
        "FACEITClient",
        "FACEITService",
    ]
    .iter()
    .any(|p| p.eq_ignore_ascii_case(clean))
    {
        return Some("anticheat");
    }
    if ["steam", "steamservice", "steamwebhelper"]
        .iter()
        .any(|p| p.eq_ignore_ascii_case(clean))
    {
        return Some("game_client");
    }
    if ["winws", "winws2", "zapret"]
        .iter()
        .any(|p| p.eq_ignore_ascii_case(clean))
    {
        return Some("network_bypass");
    }
    if CRITICAL_PROTECTED_PROCESSES
        .iter()
        .any(|p| p.eq_ignore_ascii_case(clean))
    {
        return Some("os_core");
    }
    None
}

pub fn is_protected_process_name(name: &str) -> bool {
    classify_process_protection(name).is_some()
}

pub(crate) const EXACT_FIXED_VERSION_SERVICES: &[&str] = &["FontCache3.0.0.0", "igfxCUIService2.0.0.0"];

pub(crate) fn strip_per_user_service_suffix(name: &str) -> &str {
    if let Some(idx) = name.rfind('_') {
        let suffix = &name[idx + 1..];
        if (4..=16).contains(&suffix.len()) && suffix.chars().all(|c| c.is_ascii_hexdigit()) {
            return &name[..idx];
        }
    }
    name
}

pub fn strip_versioned_service_suffix(name: &str) -> &str {
    let trimmed = name.trim();
    if EXACT_FIXED_VERSION_SERVICES
        .iter()
        .any(|fixed| fixed.eq_ignore_ascii_case(trimmed))
    {
        return trimmed;
    }
    let bytes = trimmed.as_bytes();
    let mut i = bytes.len();
    let mut seg_count = 0usize;
    while seg_count < 4 {
        let seg_end = i;
        while i > 0 && bytes[i - 1].is_ascii_digit() {
            i -= 1;
        }
        if i == seg_end {
            return trimmed;
        }
        seg_count += 1;
        if seg_count < 4 {
            if i == 0 || bytes[i - 1] != b'.' {
                return trimmed;
            }
            i -= 1;
        }
    }
    if i > 0 && bytes[0].is_ascii_alphabetic() {
        &trimmed[..i]
    } else {
        trimmed
    }
}

pub fn canonical_service_name(name: &str) -> &str {
    let trimmed = name.trim();
    let without_luid = strip_per_user_service_suffix(trimmed);
    strip_versioned_service_suffix(without_luid)
}

pub fn service_names_match(a: &str, b: &str) -> bool {
    let a_t = a.trim();
    let b_t = b.trim();
    if a_t.is_empty() || b_t.is_empty() {
        return false;
    }
    a_t.eq_ignore_ascii_case(b_t)
        || canonical_service_name(a_t).eq_ignore_ascii_case(canonical_service_name(b_t))
}

pub(crate) fn normalize_safety_level(raw: &str, is_protected: bool) -> String {
    if is_protected {
        return "protected".to_string();
    }
    match raw.trim().to_ascii_lowercase().as_str() {
        "safe" => "safe".to_string(),
        "optional" => "optional".to_string(),
        "protected" => "protected".to_string(),
        _ => "optional".to_string(),
    }
}

pub fn is_immutable_core_service(name: &str) -> bool {
    let trimmed = name.trim();
    let canon = canonical_service_name(trimmed);
    IMMUTABLE_CORE_SERVICES
        .iter()
        .any(|s| s.eq_ignore_ascii_case(trimmed) || s.eq_ignore_ascii_case(canon))
}

pub(crate) fn format_fs_write_error(path: &Path, err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5) {
        format!(
            "Нет прав на запись в '{}' ({}). Запустите приложение от имени администратора или проверьте атрибуты доступа.",
            path.display(),
            err
        )
    } else {
        format!("Не удалось записать '{}': {}", path.display(), err)
    }
}

pub(crate) fn write_json_no_bom(path: &Path, val: &impl Serialize) -> Result<(), String> {
    static TMP_WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format_fs_write_error(parent, &e))?;
    }
    let serialized = serde_json::to_string_pretty(val)
        .map_err(|e| format!("Ошибка сериализации {}: {}", path.display(), e))?;
    let seq = TMP_WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = path.with_extension(format!("tmp.{}.{}", std::process::id(), seq));
    match std::fs::write(&tmp_path, serialized.as_bytes()) {
        Ok(()) => {
            if std::fs::rename(&tmp_path, path).is_ok() {
                return Ok(());
            }
            let _ = std::fs::remove_file(&tmp_path);
        }
        Err(_) => {
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
    std::fs::write(path, serialized.as_bytes())
        .map_err(|e| format_fs_write_error(path, &e))
}

#[cfg(test)]
mod tests {
    use super::strip_exe_suffix;

    #[test]
    fn strip_exe_suffix_handles_utf8_boundaries() {
        assert_eq!(strip_exe_suffix("—ab"), "—ab");
        assert_eq!(strip_exe_suffix("😀a"), "😀a");
        assert_eq!(strip_exe_suffix("игра.ExE"), "игра");
        assert_eq!(strip_exe_suffix("  Steam.EXE  "), "Steam");
        assert_eq!(strip_exe_suffix("x"), "x");
    }
}

