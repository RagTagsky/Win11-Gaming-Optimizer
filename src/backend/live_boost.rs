//! Instant no-reboot Quick Boost and smart background throttling (EcoQoS +
//! CPU topology-aware affinity parking) with crash-safe `(pid, create_time)`
//! rollback persisted in `Backups/quick_boost_state.json`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::backend::config::current_local_iso8601;
use crate::backend::registry_tweaks::GAME_IFEO_EXECUTABLES;
use crate::backend::types::{
    is_protected_process_name, strip_exe_suffix, tr, write_json_no_bom, ActionResult, TIMER_LOCKED,
};
use crate::themes::AppLanguage;

const STATE_FILE_NAME: &str = "quick_boost_state.json";
const DEFAULT_PURGE_RAM_FREE_PCT: u32 = 15;

const EXTRA_KNOWN_GAME_STEMS: &[&str] = &[
    "dota2",
    "eldenring",
    "cyberpunk2077",
    "helldivers2",
    "marvel-win64-shipping",
    "tslgame",
    "bf2042",
    "overwatch",
    "pathofexilesteam",
    "gta5",
    "rustclient",
    "deadlock",
    "escapefromtarkov",
    "valorant-win64-shipping",
    "cs2",
    "r5apex",
    "cod",
    "fortniteclient-win64-shipping",
];

/// Background applications eligible for Below-Normal priority, EcoQoS
/// Efficiency Mode, and topology-aware affinity parking while a boost is active.
/// Every candidate is still gated by `is_protected_process_name` and the
/// explicit streamer/audio/network/anti-cheat exclusions below.
const BACKGROUND_THROTTLE_STEMS: &[&str] = &[
    "discord",
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "browser",
    "telegram",
    "steamwebhelper",
    "epicwebhelper",
    "battle.net",
    "spotify",
    "overwolf",
    "overwolfbrowser",
    "wallpaper32",
    "wallpaper64",
    "gameoverlayui",
    "medal",
];

/// Heavy overlay processes targeted by the advisor's one-click throttle action.
const HEAVY_OVERLAY_STEMS: &[&str] = &[
    "overwolf",
    "overwolfbrowser",
    "wallpaper32",
    "wallpaper64",
    "gameoverlayui",
    "medal",
    "discord",
    "nvidia overlay",
    "nvidia share",
    "gamebar",
];

/// Non-game applications excluded from the fullscreen/borderless heuristic.
const FULLSCREEN_EXCLUDED_STEMS: &[&str] = &[
    "explorer",
    "dwm",
    "shellexperiencehost",
    "searchhost",
    "startmenuexperiencehost",
    "applicationframehost",
    "cmd",
    "powershell",
    "pwsh",
    "windowsterminal",
    "code",
    "devenv",
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "yandex",
    "browser",
    "discord",
    "telegram",
    "obs64",
    "ultragamingmode",
    "com.ultragamingmode.optimizer",
    "conhost",
    "openconsole",
    "taskmgr",
    "mmc",
    "regedit",
    "perfmon",
    "resmon",
    "notepad",
    "textinputhost",
    "lockapp",
    "sihost",
];

/// Explicit runtime exclusions for throttling in addition to `is_protected_process_name`.
const THROTTLE_EXCLUDED_STEMS: &[&str] = &[
    "obs64",
    "audiodg",
    "winws",
    "winws2",
    "zapret",
    "ultragamingmode",
    "com.ultragamingmode.optimizer",
    "vgk",
    "vgc",
];

const THROTTLE_EXCLUDED_PREFIXES: &[&str] = &["faceit", "easyanticheat", "beservice"];

fn default_true() -> bool {
    true
}

fn default_purge_ram_pct() -> u32 {
    DEFAULT_PURGE_RAM_FREE_PCT
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuTopologyKind {
    HybridPE,
    DualCcd,
    UniformLastCores,
    FallbackUnpinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreTopologyEntry {
    pub efficiency_class: u8,
    pub group: u16,
    pub mask: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheTopologyEntry {
    pub level: u8,
    pub size_bytes: u32,
    pub group: u16,
    pub mask: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuTopologyProfile {
    pub kind: CpuTopologyKind,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub p_core_mask: usize,
    pub e_core_mask: usize,
    pub primary_ccd_mask: usize,
    pub secondary_ccd_mask: usize,
    pub background_affinity_mask: Option<usize>,
    pub multi_group: bool,
}

impl CpuTopologyProfile {
    pub fn format_summary(&self, lang: AppLanguage) -> String {
        match self.kind {
            CpuTopologyKind::HybridPE => {
                let bg = self.background_affinity_mask.unwrap_or(self.e_core_mask);
                match lang {
                    AppLanguage::En => format!(
                        "Hybrid P+E ({}C/{}T) · bg -> E-cores 0x{:X}",
                        self.physical_cores, self.logical_threads, bg
                    ),
                    AppLanguage::Ru => format!(
                        "Гибридный P+E ({} яд./{} пот.) · фон -> E-ядра 0x{:X}",
                        self.physical_cores, self.logical_threads, bg
                    ),
                }
            }
            CpuTopologyKind::DualCcd => {
                let bg = self
                    .background_affinity_mask
                    .unwrap_or(self.secondary_ccd_mask);
                match lang {
                    AppLanguage::En => format!(
                        "Dual-CCD / X3D ({}C/{}T) · bg -> CCD2 0x{:X}",
                        self.physical_cores, self.logical_threads, bg
                    ),
                    AppLanguage::Ru => format!(
                        "Dual-CCD / X3D ({} яд./{} пот.) · фон -> CCD2 0x{:X}",
                        self.physical_cores, self.logical_threads, bg
                    ),
                }
            }
            CpuTopologyKind::UniformLastCores => {
                let bg = self.background_affinity_mask.unwrap_or(0);
                let tail_cores = if self.physical_cores >= 6 { 2 } else { 1 };
                match lang {
                    AppLanguage::En => format!(
                        "Uniform ({}C/{}T) · bg -> last {} cores 0x{:X}",
                        self.physical_cores, self.logical_threads, tail_cores, bg
                    ),
                    AppLanguage::Ru => format!(
                        "Однородный ({} яд./{} пот.) · фон -> посл. {} яд. 0x{:X}",
                        self.physical_cores, self.logical_threads, tail_cores, bg
                    ),
                }
            }
            CpuTopologyKind::FallbackUnpinned => match lang {
                AppLanguage::En => {
                    if self.multi_group {
                        format!(
                            "Multi-group ({}C/{}T) · EcoQoS only (unpinned)",
                            self.physical_cores, self.logical_threads
                        )
                    } else {
                        format!(
                            "Compact ({}C/{}T) · EcoQoS only (unpinned)",
                            self.physical_cores, self.logical_threads
                        )
                    }
                }
                AppLanguage::Ru => {
                    if self.multi_group {
                        format!(
                            "Мульти-групповой ЦП ({} яд./{} пот.) · только EcoQoS",
                            self.physical_cores, self.logical_threads
                        )
                    } else {
                        format!(
                            "Компактный ЦП ({} яд./{} пот.) · только EcoQoS",
                            self.physical_cores, self.logical_threads
                        )
                    }
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedGame {
    pub pid: u32,
    pub process_name: String,
    pub exe_name: String,
    pub is_foreground: bool,
    pub detection_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickBoostOptions {
    #[serde(default = "default_true")]
    pub enable_eco_qos_throttle: bool,
    #[serde(default)]
    pub auto_watch_games: bool,
    #[serde(default = "default_purge_ram_pct")]
    pub purge_ram_below_free_pct: u32,
    #[serde(default)]
    pub custom_games: Vec<String>,
}

impl Default for QuickBoostOptions {
    fn default() -> Self {
        Self {
            enable_eco_qos_throttle: true,
            auto_watch_games: false,
            purge_ram_below_free_pct: DEFAULT_PURGE_RAM_FREE_PCT,
            custom_games: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProcessState {
    pub pid: u32,
    pub create_time_100ns: u64,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub prev_priority_class: Option<u32>,
    #[serde(default)]
    pub prev_affinity_mask: Option<usize>,
    #[serde(default)]
    pub eco_qos_applied: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickBoostPersistState {
    pub engaged_at: String,
    #[serde(default)]
    pub auto_engaged: bool,
    #[serde(default)]
    pub overlay_only: bool,
    #[serde(default)]
    pub active_game_pid: Option<u32>,
    #[serde(default)]
    pub active_game_create_time_100ns: Option<u64>,
    #[serde(default)]
    pub active_game_name: Option<String>,
    #[serde(default)]
    pub locked_timer_by_quick_boost: bool,
    #[serde(default)]
    pub previous_power_scheme_guid: Option<String>,
    #[serde(default)]
    pub power_scheme_changed: bool,
    #[serde(default)]
    pub modified_processes: Vec<SavedProcessState>,
    #[serde(default)]
    pub topology_summary_ru: String,
    #[serde(default)]
    pub topology_summary_en: String,
    #[serde(default)]
    pub throttled_count: usize,
    #[serde(default)]
    pub boosted_game_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickBoostLiveStatus {
    pub active: bool,
    pub auto_engaged: bool,
    pub active_game: Option<DetectedGame>,
    pub topology: CpuTopologyProfile,
    pub topology_label: String,
    pub status_text: String,
    pub active_game_label: String,
    pub throttled_apps_count: usize,
    pub boosted_game_count: usize,
    pub timer_locked_by_boost: bool,
}

pub fn quick_boost_state_path(root: &Path) -> PathBuf {
    root.join("Backups").join(STATE_FILE_NAME)
}

pub fn load_quick_boost_state(root: &Path) -> Option<QuickBoostPersistState> {
    let path = quick_boost_state_path(root);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<QuickBoostPersistState>(raw.trim_start_matches('\u{feff}')).ok()
}

pub(crate) fn save_quick_boost_state(
    root: &Path,
    state: &QuickBoostPersistState,
) -> Result<(), String> {
    let path = quick_boost_state_path(root);
    write_json_no_bom(&path, state)
}

pub(crate) fn remove_quick_boost_state(root: &Path) {
    let _ = std::fs::remove_file(quick_boost_state_path(root));
}

pub fn normalize_exe_stem(name: &str) -> String {
    strip_exe_suffix(name).trim().to_ascii_lowercase()
}

pub fn is_excluded_from_throttling(name: &str) -> bool {
    let stem = normalize_exe_stem(name);
    if stem.is_empty() {
        return true;
    }
    if is_protected_process_name(&stem) {
        return true;
    }
    if THROTTLE_EXCLUDED_STEMS.iter().any(|ex| *ex == stem) {
        return true;
    }
    if THROTTLE_EXCLUDED_PREFIXES
        .iter()
        .any(|prefix| stem.starts_with(prefix))
    {
        return true;
    }
    false
}

pub fn is_background_throttle_eligible(name: &str, game_pids: &[u32], pid: u32) -> bool {
    if pid <= 4 || game_pids.contains(&pid) || is_excluded_from_throttling(name) {
        return false;
    }
    let stem = normalize_exe_stem(name);
    BACKGROUND_THROTTLE_STEMS.iter().any(|cand| *cand == stem)
}

pub fn is_heavy_overlay_eligible(name: &str, game_pids: &[u32], pid: u32) -> bool {
    if pid <= 4 || game_pids.contains(&pid) || is_excluded_from_throttling(name) {
        return false;
    }
    let stem = normalize_exe_stem(name);
    HEAVY_OVERLAY_STEMS.iter().any(|cand| *cand == stem)
}

pub fn is_excluded_from_fullscreen_heuristic(name: &str) -> bool {
    let stem = normalize_exe_stem(name);
    if stem.is_empty() || is_excluded_from_throttling(&stem) {
        return true;
    }
    FULLSCREEN_EXCLUDED_STEMS.iter().any(|ex| *ex == stem)
}

pub fn is_rect_covering_monitor(
    win_left: i32,
    win_top: i32,
    win_right: i32,
    win_bottom: i32,
    mon_left: i32,
    mon_top: i32,
    mon_right: i32,
    mon_bottom: i32,
) -> bool {
    let win_w = win_right.saturating_sub(win_left);
    let win_h = win_bottom.saturating_sub(win_top);
    let mon_w = mon_right.saturating_sub(mon_left);
    let mon_h = mon_bottom.saturating_sub(mon_top);
    if win_w <= 0 || win_h <= 0 || mon_w <= 0 || mon_h <= 0 {
        return false;
    }
    const EDGE_SLACK: i32 = 2;
    win_left <= mon_left + EDGE_SLACK
        && win_top <= mon_top + EDGE_SLACK
        && win_right >= mon_right - EDGE_SLACK
        && win_bottom >= mon_bottom - EDGE_SLACK
        && win_w >= mon_w - EDGE_SLACK * 2
        && win_h >= mon_h - EDGE_SLACK * 2
}

pub fn process_identity_matches(
    saved_pid: u32,
    saved_create_time_100ns: u64,
    live_pid: u32,
    live_create_time_100ns: u64,
) -> bool {
    saved_pid > 4
        && saved_create_time_100ns > 0
        && saved_pid == live_pid
        && saved_create_time_100ns == live_create_time_100ns
}

pub fn match_game_stem(name: &str, custom_games: &[String]) -> Option<&'static str> {
    let stem = normalize_exe_stem(name);
    if stem.is_empty() || is_excluded_from_throttling(&stem) {
        return None;
    }
    if custom_games.iter().any(|g| normalize_exe_stem(g) == stem) {
        return Some("custom_list");
    }
    let matches_ifeo = GAME_IFEO_EXECUTABLES
        .iter()
        .any(|g| normalize_exe_stem(g) == stem);
    if matches_ifeo || EXTRA_KNOWN_GAME_STEMS.iter().any(|g| *g == stem) {
        return Some("known_list");
    }
    None
}

pub fn build_topology_profile(
    cores: &[CoreTopologyEntry],
    l3_caches: &[CacheTopologyEntry],
    multi_group: bool,
) -> CpuTopologyProfile {
    let has_remote_group = multi_group
        || cores.iter().any(|c| c.group != 0)
        || l3_caches.iter().any(|c| c.group != 0);

    let mut g0_cores: Vec<CoreTopologyEntry> = cores
        .iter()
        .copied()
        .filter(|c| c.group == 0 && c.mask != 0)
        .collect();
    g0_cores.sort_by_key(|c| c.mask.trailing_zeros());

    let physical_cores = cores.iter().filter(|c| c.mask != 0).count();
    let logical_threads: usize = cores.iter().map(|c| c.mask.count_ones() as usize).sum();

    if has_remote_group || g0_cores.len() < 4 {
        return CpuTopologyProfile {
            kind: CpuTopologyKind::FallbackUnpinned,
            physical_cores,
            logical_threads,
            p_core_mask: 0,
            e_core_mask: 0,
            primary_ccd_mask: 0,
            secondary_ccd_mask: 0,
            background_affinity_mask: None,
            multi_group: has_remote_group,
        };
    }

    // 1. Hybrid P-core / E-core detection via EfficiencyClass.
    let min_eff = g0_cores.iter().map(|c| c.efficiency_class).min().unwrap_or(0);
    let max_eff = g0_cores.iter().map(|c| c.efficiency_class).max().unwrap_or(0);
    if max_eff > min_eff {
        let mut p_mask_u64 = 0u64;
        let mut e_mask_u64 = 0u64;
        for core in &g0_cores {
            if core.efficiency_class == max_eff {
                p_mask_u64 |= core.mask;
            } else {
                e_mask_u64 |= core.mask;
            }
        }
        let p_core_mask = p_mask_u64 as usize;
        let e_core_mask = e_mask_u64 as usize;
        if p_core_mask != 0 && e_core_mask != 0 {
            return CpuTopologyProfile {
                kind: CpuTopologyKind::HybridPE,
                physical_cores,
                logical_threads,
                p_core_mask,
                e_core_mask,
                primary_ccd_mask: 0,
                secondary_ccd_mask: 0,
                background_affinity_mask: Some(e_core_mask),
                multi_group: false,
            };
        }
    }

    // 2. Dual-CCD / X3D detection via distinct Level 3 cache affinity masks.
    let mut distinct_l3: Vec<(u64, u32)> = Vec::new();
    for cache in l3_caches {
        if cache.level == 3 && cache.group == 0 && cache.mask != 0 {
            if let Some(existing) = distinct_l3.iter_mut().find(|(m, _)| *m == cache.mask) {
                if cache.size_bytes > existing.1 {
                    existing.1 = cache.size_bytes;
                }
            } else {
                distinct_l3.push((cache.mask, cache.size_bytes));
            }
        }
    }
    if distinct_l3.len() >= 2 {
        // Largest L3 cache first (X3D V-Cache CCD), then widest group, then lowest core index.
        distinct_l3.sort_by_key(|&(mask, size)| {
            (
                std::cmp::Reverse(size),
                std::cmp::Reverse(mask.count_ones()),
                mask.trailing_zeros(),
            )
        });
        let primary_u64 = distinct_l3[0].0;
        let secondary_u64 = distinct_l3[1..]
            .iter()
            .fold(0u64, |acc, &(m, _)| acc | m)
            & !primary_u64;
        let primary_ccd_mask = primary_u64 as usize;
        let secondary_ccd_mask = secondary_u64 as usize;
        if primary_ccd_mask != 0 && secondary_ccd_mask != 0 {
            return CpuTopologyProfile {
                kind: CpuTopologyKind::DualCcd,
                physical_cores,
                logical_threads,
                p_core_mask: 0,
                e_core_mask: 0,
                primary_ccd_mask,
                secondary_ccd_mask,
                background_affinity_mask: Some(secondary_ccd_mask),
                multi_group: false,
            };
        }
    }

    // 3. Uniform single-CCD CPU: park background apps onto the last physical cores,
    //    strictly keeping Core 0 and Core 1 free for game/timer/DPC activity.
    let tail_count = if g0_cores.len() >= 6 { 2 } else { 1 };
    let guarded_cores_mask = g0_cores[0].mask | g0_cores[1].mask;
    let bg_u64 = g0_cores[g0_cores.len() - tail_count..]
        .iter()
        .fold(0u64, |acc, c| acc | c.mask)
        & !guarded_cores_mask;
    let bg_mask = bg_u64 as usize;
    if bg_mask == 0 {
        return CpuTopologyProfile {
            kind: CpuTopologyKind::FallbackUnpinned,
            physical_cores,
            logical_threads,
            p_core_mask: 0,
            e_core_mask: 0,
            primary_ccd_mask: 0,
            secondary_ccd_mask: 0,
            background_affinity_mask: None,
            multi_group: false,
        };
    }

    CpuTopologyProfile {
        kind: CpuTopologyKind::UniformLastCores,
        physical_cores,
        logical_threads,
        p_core_mask: 0,
        e_core_mask: 0,
        primary_ccd_mask: 0,
        secondary_ccd_mask: 0,
        background_affinity_mask: Some(bg_mask),
        multi_group: false,
    }
}

pub fn build_demo_quick_boost_status(lang: AppLanguage) -> QuickBoostLiveStatus {
    let demo_cores = [
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0x003,
        },
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0x00C,
        },
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0x030,
        },
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0x0C0,
        },
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0x300,
        },
        CoreTopologyEntry {
            efficiency_class: 0,
            group: 0,
            mask: 0xC00,
        },
    ];
    let topology = build_topology_profile(&demo_cores, &[], false);
    let topology_label = topology.format_summary(lang);
    let active_game = Some(DetectedGame {
        pid: 14820,
        process_name: "cs2".to_string(),
        exe_name: "cs2.exe".to_string(),
        is_foreground: true,
        detection_source: "known_list".to_string(),
    });
    QuickBoostLiveStatus {
        active: true,
        auto_engaged: false,
        active_game,
        topology,
        topology_label,
        status_text: tr(
            lang,
            "Active (demo): 0.500 ms · High · EcoQoS bg",
            "Активен (демо): 0.500 мс · Высокий · EcoQoS фона",
        )
        .to_string(),
        active_game_label: "cs2.exe".to_string(),
        throttled_apps_count: 5,
        boosted_game_count: 1,
        timer_locked_by_boost: true,
    }
}

pub(crate) fn safe_intersect_affinity(target_mask: usize, system_mask: usize) -> Option<usize> {
    let intersected = target_mask & system_mask;
    if intersected == 0 {
        None
    } else {
        Some(intersected)
    }
}

pub(crate) fn format_status_from_state(
    state: Option<&QuickBoostPersistState>,
    active_game: Option<&DetectedGame>,
    topology: CpuTopologyProfile,
    lang: AppLanguage,
) -> QuickBoostLiveStatus {
    let topology_label = topology.format_summary(lang);
    let active_game_label = active_game
        .map(|g| g.exe_name.clone())
        .or_else(|| {
            state
                .filter(|s| !s.overlay_only)
                .and_then(|s| s.active_game_name.clone())
        })
        .unwrap_or_else(|| tr(lang, "None", "Не обнаружена").to_string());

    if let Some(st) = state {
        if !st.overlay_only {
            let status_text = match lang {
                AppLanguage::En => {
                    let mode_tag = if st.auto_engaged { "Auto" } else { "Active" };
                    format!(
                        "{}: 0.500 ms · High ({}) · EcoQoS bg ({})",
                        mode_tag, st.boosted_game_count, st.throttled_count
                    )
                }
                AppLanguage::Ru => {
                    let mode_tag = if st.auto_engaged { "Авто" } else { "Активен" };
                    format!(
                        "{}: 0.500 мс · Высокий ({}) · EcoQoS фона ({})",
                        mode_tag, st.boosted_game_count, st.throttled_count
                    )
                }
            };
            return QuickBoostLiveStatus {
                active: true,
                auto_engaged: st.auto_engaged,
                active_game: active_game.cloned(),
                topology,
                topology_label,
                status_text,
                active_game_label,
                throttled_apps_count: st.throttled_count,
                boosted_game_count: st.boosted_game_count,
                timer_locked_by_boost: st.locked_timer_by_quick_boost,
            };
        }
        let status_text = match lang {
            AppLanguage::En => format!("Idle · Overlays throttled ({})", st.throttled_count),
            AppLanguage::Ru => format!("Ожидание · Придушены оверлеи ({})", st.throttled_count),
        };
        return QuickBoostLiveStatus {
            active: false,
            auto_engaged: false,
            active_game: active_game.cloned(),
            topology,
            topology_label,
            status_text,
            active_game_label,
            throttled_apps_count: st.throttled_count,
            boosted_game_count: 0,
            timer_locked_by_boost: false,
        };
    }

    let status_text = match (active_game, lang) {
        (Some(g), AppLanguage::En) => format!("Ready · detected {}", g.exe_name),
        (Some(g), AppLanguage::Ru) => format!("Готов · найдена {}", g.exe_name),
        (None, AppLanguage::En) => "Idle · no active boost".to_string(),
        (None, AppLanguage::Ru) => "Ожидание · буст выключен".to_string(),
    };
    QuickBoostLiveStatus {
        active: false,
        auto_engaged: false,
        active_game: active_game.cloned(),
        topology,
        topology_label,
        status_text,
        active_game_label,
        throttled_apps_count: 0,
        boosted_game_count: 0,
        timer_locked_by_boost: false,
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use crate::backend::config::{decode_powershell_output, resolve_system32_binary};
    use crate::backend::kernel_power_gpu::{
        exact_clean_guid, extract_first_guid, is_already_high_perf_scheme, HIGH_PERF_GUID,
        ULTIMATE_GUID,
    };
    use crate::backend::types::CREATE_NO_WINDOW;
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

    const PROCESS_POWER_THROTTLING_CLASS: u32 = 4;
    const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

    const RELATION_PROCESSOR_CORE: u32 = 0;
    const RELATION_CACHE: u32 = 2;
    const RELATION_GROUP: u32 = 4;

    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    #[repr(C)]
    struct PROCESSENTRY32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FILETIME {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MONITORINFO {
        cb_size: u32,
        rc_monitor: RECT,
        rc_work: RECT,
        dw_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct WinGuid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct GroupAffinity {
        mask: usize,
        group: u16,
        reserved: [u16; 3],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
        fn Process32FirstW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
        fn Process32NextW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn CloseHandle(hObject: isize) -> i32;
        fn GetModuleHandleA(lpModuleName: *const u8) -> *mut c_void;
        fn LoadLibraryExW(lpLibFileName: *const u16, hFile: *mut c_void, dwFlags: u32) -> *mut c_void;
        fn FreeLibrary(hLibModule: *mut c_void) -> i32;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
        fn LocalFree(hMem: *mut c_void) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    type GetLogicalProcessorInformationExFn =
        unsafe extern "system" fn(u32, *mut u8, *mut u32) -> i32;
    type SetProcessInformationFn =
        unsafe extern "system" fn(isize, u32, *const c_void, u32) -> i32;
    type GetProcessTimesFn =
        unsafe extern "system" fn(isize, *mut FILETIME, *mut FILETIME, *mut FILETIME, *mut FILETIME) -> i32;
    type GetPriorityClassFn = unsafe extern "system" fn(isize) -> u32;
    type SetPriorityClassFn = unsafe extern "system" fn(isize, u32) -> i32;
    type GetProcessAffinityMaskFn =
        unsafe extern "system" fn(isize, *mut usize, *mut usize) -> i32;
    type SetProcessAffinityMaskFn = unsafe extern "system" fn(isize, usize) -> i32;

    type GetForegroundWindowFn = unsafe extern "system" fn() -> isize;
    type GetWindowThreadProcessIdFn = unsafe extern "system" fn(isize, *mut u32) -> u32;
    type GetWindowRectFn = unsafe extern "system" fn(isize, *mut RECT) -> i32;
    type MonitorFromWindowFn = unsafe extern "system" fn(isize, u32) -> isize;
    type GetMonitorInfoWFn = unsafe extern "system" fn(isize, *mut MONITORINFO) -> i32;
    type IsWindowVisibleFn = unsafe extern "system" fn(isize) -> i32;
    type IsIconicFn = unsafe extern "system" fn(isize) -> i32;

    type PowerGetActiveSchemeFn = unsafe extern "system" fn(*const c_void, *mut *mut WinGuid) -> u32;
    type PowerSetActiveSchemeFn = unsafe extern "system" fn(*const c_void, *const WinGuid) -> u32;

    struct Kernel32Dyn {
        get_logical_proc_info_ex: Option<GetLogicalProcessorInformationExFn>,
        set_process_info: Option<SetProcessInformationFn>,
        get_process_times: Option<GetProcessTimesFn>,
        get_priority_class: Option<GetPriorityClassFn>,
        set_priority_class: Option<SetPriorityClassFn>,
        get_process_affinity_mask: Option<GetProcessAffinityMaskFn>,
        set_process_affinity_mask: Option<SetProcessAffinityMaskFn>,
    }

    fn load_kernel32_dyn() -> Kernel32Dyn {
        unsafe {
            let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
            if k32.is_null() {
                return Kernel32Dyn {
                    get_logical_proc_info_ex: None,
                    set_process_info: None,
                    get_process_times: None,
                    get_priority_class: None,
                    set_priority_class: None,
                    get_process_affinity_mask: None,
                    set_process_affinity_mask: None,
                };
            }
            let sym = |name: &'static [u8]| -> *mut c_void { GetProcAddress(k32, name.as_ptr()) };
            let p_topo = sym(b"GetLogicalProcessorInformationEx\0");
            let p_set_info = sym(b"SetProcessInformation\0");
            let p_times = sym(b"GetProcessTimes\0");
            let p_get_prio = sym(b"GetPriorityClass\0");
            let p_set_prio = sym(b"SetPriorityClass\0");
            let p_get_aff = sym(b"GetProcessAffinityMask\0");
            let p_set_aff = sym(b"SetProcessAffinityMask\0");
            Kernel32Dyn {
                get_logical_proc_info_ex: (!p_topo.is_null()).then(|| std::mem::transmute(p_topo)),
                set_process_info: (!p_set_info.is_null()).then(|| std::mem::transmute(p_set_info)),
                get_process_times: (!p_times.is_null()).then(|| std::mem::transmute(p_times)),
                get_priority_class: (!p_get_prio.is_null()).then(|| std::mem::transmute(p_get_prio)),
                set_priority_class: (!p_set_prio.is_null()).then(|| std::mem::transmute(p_set_prio)),
                get_process_affinity_mask: (!p_get_aff.is_null())
                    .then(|| std::mem::transmute(p_get_aff)),
                set_process_affinity_mask: (!p_set_aff.is_null())
                    .then(|| std::mem::transmute(p_set_aff)),
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) fn parse_guid_struct(raw: &str) -> Option<WinGuid> {
        let clean = exact_clean_guid(raw)?;
        let parts: Vec<&str> = clean.split('-').collect();
        if parts.len() != 5 {
            return None;
        }
        let data1 = u32::from_str_radix(parts[0], 16).ok()?;
        let data2 = u16::from_str_radix(parts[1], 16).ok()?;
        let data3 = u16::from_str_radix(parts[2], 16).ok()?;
        let p3 = parts[3];
        let p4 = parts[4];
        if p3.len() != 4 || p4.len() != 12 {
            return None;
        }
        let mut data4 = [0u8; 8];
        data4[0] = u8::from_str_radix(&p3[0..2], 16).ok()?;
        data4[1] = u8::from_str_radix(&p3[2..4], 16).ok()?;
        for i in 0..6 {
            data4[2 + i] = u8::from_str_radix(&p4[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(WinGuid {
            data1,
            data2,
            data3,
            data4,
        })
    }

    pub(super) fn format_guid_struct(g: &WinGuid) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            g.data1,
            g.data2,
            g.data3,
            g.data4[0],
            g.data4[1],
            g.data4[2],
            g.data4[3],
            g.data4[4],
            g.data4[5],
            g.data4[6],
            g.data4[7]
        )
    }

    fn query_rel_buffer(
        topo_fn: GetLogicalProcessorInformationExFn,
        relationship: u32,
    ) -> Option<Vec<u8>> {
        let mut needed: u32 = 0;
        let _ = unsafe { topo_fn(relationship, std::ptr::null_mut(), &mut needed) };
        let err = unsafe { GetLastError() };
        if needed == 0 || (err != ERROR_INSUFFICIENT_BUFFER && needed < 16) || needed > 4 * 1024 * 1024
        {
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe { topo_fn(relationship, buf.as_mut_ptr(), &mut needed) };
        if ok == 0 {
            return None;
        }
        buf.truncate(needed as usize);
        Some(buf)
    }

    pub fn detect_cpu_topology_native() -> CpuTopologyProfile {
        let k32 = load_kernel32_dyn();
        let Some(topo_fn) = k32.get_logical_proc_info_ex else {
            return build_topology_profile(&[], &[], false);
        };

        let mut multi_group = false;
        if let Some(group_buf) = query_rel_buffer(topo_fn, RELATION_GROUP) {
            let mut offset = 0usize;
            while offset + 12 <= group_buf.len() {
                let rel = u32::from_ne_bytes(group_buf[offset..offset + 4].try_into().unwrap());
                let size =
                    u32::from_ne_bytes(group_buf[offset + 4..offset + 8].try_into().unwrap())
                        as usize;
                if size < 12 || offset + size > group_buf.len() {
                    break;
                }
                if rel == RELATION_GROUP {
                    let active_groups =
                        u16::from_ne_bytes(group_buf[offset + 10..offset + 12].try_into().unwrap());
                    if active_groups > 1 {
                        multi_group = true;
                    }
                }
                offset += size;
            }
        }

        let mut cores = Vec::new();
        if let Some(core_buf) = query_rel_buffer(topo_fn, RELATION_PROCESSOR_CORE) {
            let ga_size = std::mem::size_of::<GroupAffinity>();
            let mut offset = 0usize;
            while offset + 32 <= core_buf.len() {
                let rel = u32::from_ne_bytes(core_buf[offset..offset + 4].try_into().unwrap());
                let size =
                    u32::from_ne_bytes(core_buf[offset + 4..offset + 8].try_into().unwrap())
                        as usize;
                if size < 32 || offset + size > core_buf.len() {
                    break;
                }
                if rel == RELATION_PROCESSOR_CORE {
                    let efficiency_class = core_buf[offset + 9];
                    let group_count =
                        u16::from_ne_bytes(core_buf[offset + 30..offset + 32].try_into().unwrap())
                            as usize;
                    let max_entries = (size.saturating_sub(32)) / ga_size;
                    for i in 0..group_count.min(max_entries) {
                        let ga_off = offset + 32 + i * ga_size;
                        let ga = unsafe {
                            std::ptr::read_unaligned(core_buf.as_ptr().add(ga_off) as *const GroupAffinity)
                        };
                        cores.push(CoreTopologyEntry {
                            efficiency_class,
                            group: ga.group,
                            mask: ga.mask as u64,
                        });
                    }
                }
                offset += size;
            }
        }

        let mut l3_caches = Vec::new();
        if let Some(cache_buf) = query_rel_buffer(topo_fn, RELATION_CACHE) {
            let ga_size = std::mem::size_of::<GroupAffinity>();
            let mut offset = 0usize;
            while offset + 40 + ga_size <= cache_buf.len() {
                let rel = u32::from_ne_bytes(cache_buf[offset..offset + 4].try_into().unwrap());
                let size =
                    u32::from_ne_bytes(cache_buf[offset + 4..offset + 8].try_into().unwrap())
                        as usize;
                if size < 40 + ga_size || offset + size > cache_buf.len() {
                    break;
                }
                if rel == RELATION_CACHE {
                    let level = cache_buf[offset + 8];
                    let cache_size =
                        u32::from_ne_bytes(cache_buf[offset + 12..offset + 16].try_into().unwrap());
                    let cache_type =
                        u32::from_ne_bytes(cache_buf[offset + 16..offset + 20].try_into().unwrap());
                    let raw_gc =
                        u16::from_ne_bytes(cache_buf[offset + 38..offset + 40].try_into().unwrap())
                            as usize;
                    let group_count = raw_gc.max(1);
                    let max_entries = (size.saturating_sub(40)) / ga_size;
                    // CacheUnified (0) or CacheData (2)
                    if level == 3 && (cache_type == 0 || cache_type == 2) {
                        for i in 0..group_count.min(max_entries) {
                            let ga_off = offset + 40 + i * ga_size;
                            let ga = unsafe {
                                std::ptr::read_unaligned(
                                    cache_buf.as_ptr().add(ga_off) as *const GroupAffinity,
                                )
                            };
                            l3_caches.push(CacheTopologyEntry {
                                level,
                                size_bytes: cache_size,
                                group: ga.group,
                                mask: ga.mask as u64,
                            });
                        }
                    }
                }
                offset += size;
            }
        }

        build_topology_profile(&cores, &l3_caches, multi_group)
    }

    fn snapshot_running_processes() -> Vec<(u32, String)> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == -1 || snap == 0 {
                return out;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let pid = entry.th32_process_id;
                    let end = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let exe_raw = String::from_utf16_lossy(&entry.sz_exe_file[..end]);
                    let exe_name = exe_raw.trim().to_string();
                    if pid > 4 && !exe_name.is_empty() {
                        out.push((pid, exe_name));
                    }
                    entry = std::mem::zeroed();
                    entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    fn query_foreground_fullscreen_pid() -> Option<(u32, bool)> {
        unsafe {
            let dll_w = to_wide("user32.dll");
            let mut user32 = GetModuleHandleA(b"user32.dll\0".as_ptr());
            let loaded = user32.is_null();
            if loaded {
                user32 = LoadLibraryExW(dll_w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            }
            if user32.is_null() {
                return None;
            }
            let p_fg = GetProcAddress(user32, b"GetForegroundWindow\0".as_ptr());
            let p_pid = GetProcAddress(user32, b"GetWindowThreadProcessId\0".as_ptr());
            let p_rect = GetProcAddress(user32, b"GetWindowRect\0".as_ptr());
            let p_mon = GetProcAddress(user32, b"MonitorFromWindow\0".as_ptr());
            let p_minfo = GetProcAddress(user32, b"GetMonitorInfoW\0".as_ptr());
            let p_vis = GetProcAddress(user32, b"IsWindowVisible\0".as_ptr());
            let p_ico = GetProcAddress(user32, b"IsIconic\0".as_ptr());
            if p_fg.is_null()
                || p_pid.is_null()
                || p_rect.is_null()
                || p_mon.is_null()
                || p_minfo.is_null()
                || p_vis.is_null()
                || p_ico.is_null()
            {
                if loaded {
                    let _ = FreeLibrary(user32);
                }
                return None;
            }

            let get_fg: GetForegroundWindowFn = std::mem::transmute(p_fg);
            let get_pid: GetWindowThreadProcessIdFn = std::mem::transmute(p_pid);
            let get_rect: GetWindowRectFn = std::mem::transmute(p_rect);
            let mon_from_win: MonitorFromWindowFn = std::mem::transmute(p_mon);
            let get_mon_info: GetMonitorInfoWFn = std::mem::transmute(p_minfo);
            let is_vis: IsWindowVisibleFn = std::mem::transmute(p_vis);
            let is_ico: IsIconicFn = std::mem::transmute(p_ico);

            let result = (|| {
                let hwnd = get_fg();
                if hwnd == 0 || is_vis(hwnd) == 0 || is_ico(hwnd) != 0 {
                    return None;
                }
                let mut pid = 0u32;
                let _ = get_pid(hwnd, &mut pid);
                if pid <= 4 {
                    return None;
                }
                let mut wrect = RECT::default();
                if get_rect(hwnd, &mut wrect) == 0 {
                    return Some((pid, false));
                }
                let hmon = mon_from_win(hwnd, MONITOR_DEFAULTTONEAREST);
                if hmon == 0 {
                    return Some((pid, false));
                }
                let mut minfo = MONITORINFO {
                    cb_size: std::mem::size_of::<MONITORINFO>() as u32,
                    rc_monitor: RECT::default(),
                    rc_work: RECT::default(),
                    dw_flags: 0,
                };
                if get_mon_info(hmon, &mut minfo) == 0 {
                    return Some((pid, false));
                }
                let covers = is_rect_covering_monitor(
                    wrect.left,
                    wrect.top,
                    wrect.right,
                    wrect.bottom,
                    minfo.rc_monitor.left,
                    minfo.rc_monitor.top,
                    minfo.rc_monitor.right,
                    minfo.rc_monitor.bottom,
                );
                Some((pid, covers))
            })();

            if loaded {
                let _ = FreeLibrary(user32);
            }
            result
        }
    }

    pub fn detect_active_game_native(custom_games: &[String]) -> Option<DetectedGame> {
        let procs = snapshot_running_processes();
        let self_pid = std::process::id();
        let fg_info = query_foreground_fullscreen_pid();

        if let Some((fg_pid, covers_monitor)) = fg_info {
            if fg_pid > 4 && fg_pid != self_pid {
                if let Some((_, exe_name)) = procs.iter().find(|(pid, _)| *pid == fg_pid) {
                    let stem = normalize_exe_stem(exe_name);
                    if let Some(src) = match_game_stem(&stem, custom_games) {
                        return Some(DetectedGame {
                            pid: fg_pid,
                            process_name: stem,
                            exe_name: exe_name.clone(),
                            is_foreground: true,
                            detection_source: src.to_string(),
                        });
                    }
                    if covers_monitor && !is_excluded_from_fullscreen_heuristic(&stem) {
                        return Some(DetectedGame {
                            pid: fg_pid,
                            process_name: stem,
                            exe_name: exe_name.clone(),
                            is_foreground: true,
                            detection_source: "fullscreen_heuristic".to_string(),
                        });
                    }
                }
            }
        }

        // Prefer user custom game matches over built-in matches when running in background.
        let mut built_in_match: Option<DetectedGame> = None;
        for (pid, exe_name) in procs {
            if pid <= 4 || pid == self_pid {
                continue;
            }
            let stem = normalize_exe_stem(&exe_name);
            if let Some(src) = match_game_stem(&stem, custom_games) {
                let g = DetectedGame {
                    pid,
                    process_name: stem,
                    exe_name,
                    is_foreground: false,
                    detection_source: src.to_string(),
                };
                if src == "custom_list" {
                    return Some(g);
                }
                if built_in_match.is_none() {
                    built_in_match = Some(g);
                }
            }
        }
        built_in_match
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dw_high_date_time as u64) << 32) | (ft.dw_low_date_time as u64)
    }

    fn query_create_time_100ns(k32: &Kernel32Dyn, h_proc: isize) -> Option<u64> {
        let get_times = k32.get_process_times?;
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok = unsafe { get_times(h_proc, &mut create, &mut exit, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        let val = filetime_to_u64(create);
        (val > 0).then_some(val)
    }

    fn open_process_for_tuning(pid: u32) -> (isize, u32) {
        let mut h = unsafe {
            OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, pid)
        };
        if h != 0 {
            return (h, 0);
        }
        let err1 = unsafe { GetLastError() };
        h = unsafe {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if h != 0 {
            return (h, 0);
        }
        let err2 = unsafe { GetLastError() };
        (0, if err2 != 0 { err2 } else { err1 })
    }

    fn verify_process_identity(k32: &Kernel32Dyn, pid: u32, expected_create_100ns: u64) -> bool {
        if pid <= 4 || expected_create_100ns == 0 {
            return false;
        }
        let h_query = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h_query == 0 {
            return false;
        }
        let live_ct = query_create_time_100ns(k32, h_query).unwrap_or(0);
        unsafe {
            let _ = CloseHandle(h_query);
        }
        process_identity_matches(pid, expected_create_100ns, pid, live_ct)
    }

    fn set_eco_qos_state(k32: &Kernel32Dyn, h_proc: isize, enable_efficiency_mode: bool) -> bool {
        let Some(set_info) = k32.set_process_info else {
            return false;
        };
        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: if enable_efficiency_mode {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        let ok = unsafe {
            set_info(
                h_proc,
                PROCESS_POWER_THROTTLING_CLASS,
                &state as *const ProcessPowerThrottlingState as *const c_void,
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            )
        };
        ok != 0
    }

    fn run_powercfg(args: &[&str]) -> Option<String> {
        let path = resolve_system32_binary("powercfg.exe")?;
        let out = Command::new(path)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            Some(decode_powershell_output(&out.stdout))
        } else {
            None
        }
    }

    fn with_powrprof<R, F: FnOnce(Option<PowerGetActiveSchemeFn>, Option<PowerSetActiveSchemeFn>) -> R>(
        f: F,
    ) -> R {
        unsafe {
            let dll_w = to_wide("powrprof.dll");
            let lib = LoadLibraryExW(dll_w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if lib.is_null() {
                return f(None, None);
            }
            let p_get = GetProcAddress(lib, b"PowerGetActiveScheme\0".as_ptr());
            let p_set = GetProcAddress(lib, b"PowerSetActiveScheme\0".as_ptr());
            let f_get = (!p_get.is_null()).then(|| std::mem::transmute(p_get));
            let f_set = (!p_set.is_null()).then(|| std::mem::transmute(p_set));
            let res = f(f_get, f_set);
            let _ = FreeLibrary(lib);
            res
        }
    }

    fn get_active_power_scheme_guid() -> Option<String> {
        let from_api = with_powrprof(|f_get, _| {
            let get_fn = f_get?;
            let mut guid_ptr: *mut WinGuid = std::ptr::null_mut();
            let rc = unsafe { get_fn(std::ptr::null(), &mut guid_ptr) };
            if rc != 0 || guid_ptr.is_null() {
                return None;
            }
            let s = unsafe { format_guid_struct(&*guid_ptr) };
            unsafe {
                let _ = LocalFree(guid_ptr as *mut c_void);
            }
            Some(s)
        });
        if from_api.is_some() {
            return from_api;
        }
        run_powercfg(&["/getactivescheme"]).and_then(|line| extract_first_guid(&line))
    }

    fn set_active_power_scheme_guid(guid_str: &str) -> bool {
        let Some(clean) = exact_clean_guid(guid_str) else {
            return false;
        };
        let api_ok = if let Some(guid) = parse_guid_struct(&clean) {
            with_powrprof(|_, f_set| match f_set {
                Some(set_fn) => unsafe { set_fn(std::ptr::null(), &guid) == 0 },
                None => false,
            })
        } else {
            false
        };
        if api_ok {
            return true;
        }
        run_powercfg(&["/setactive", &clean]).is_some()
    }

    fn switch_to_high_perf_scheme() -> (Option<String>, bool, Option<String>) {
        let prev_guid = get_active_power_scheme_guid();
        let active_line = run_powercfg(&["/getactivescheme"]).unwrap_or_default();
        if is_already_high_perf_scheme(prev_guid.as_deref(), &active_line) {
            return (prev_guid, false, None);
        }

        // Fast native path if Ultimate Performance already exists.
        if set_active_power_scheme_guid(ULTIMATE_GUID) {
            return (prev_guid, true, Some(ULTIMATE_GUID.to_string()));
        }

        let list_out = run_powercfg(&["/list"]).unwrap_or_default();
        let mut target_guid: Option<String> = None;
        for line in list_out.lines() {
            let lower = line.to_lowercase();
            if lower.contains("ultimate") || lower.contains("максимальная") {
                if let Some(g) = extract_first_guid(line) {
                    target_guid = Some(g);
                    break;
                }
            }
        }
        if target_guid.is_none() {
            if let Some(dup) = run_powercfg(&["/duplicatescheme", ULTIMATE_GUID]) {
                target_guid = extract_first_guid(&dup);
            }
        }
        if target_guid.is_none() && list_out.to_ascii_lowercase().contains(HIGH_PERF_GUID) {
            target_guid = Some(HIGH_PERF_GUID.to_string());
        }
        if let Some(ref target) = target_guid {
            if set_active_power_scheme_guid(target) {
                return (prev_guid, true, Some(target.clone()));
            }
        }
        if set_active_power_scheme_guid(HIGH_PERF_GUID) {
            return (prev_guid, true, Some(HIGH_PERF_GUID.to_string()));
        }
        (prev_guid, false, None)
    }

    fn boost_game_process(
        k32: &Kernel32Dyn,
        pid: u32,
        exe_name: &str,
        lang: AppLanguage,
        logs: &mut Vec<(String, String)>,
        mut persist_ctx: Option<(&Path, &mut QuickBoostPersistState)>,
    ) -> Option<SavedProcessState> {
        if pid <= 4 || pid == std::process::id() || is_excluded_from_throttling(exe_name) {
            return None;
        }
        let (h_proc, open_err) = open_process_for_tuning(pid);
        if h_proc == 0 {
            let level = if open_err == ERROR_ACCESS_DENIED {
                "warn"
            } else {
                "info"
            };
            logs.push((
                level.to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "Skipped priority elevation for {} (PID {}): access restricted (Win32 {}).",
                        exe_name, pid, open_err
                    ),
                    AppLanguage::Ru => format!(
                        "Пропущено повышение приоритета для {} (PID {}): доступ ограничен (Win32 {}).",
                        exe_name, pid, open_err
                    ),
                },
            ));
            return None;
        }
        let saved = (|| {
            let create_time_100ns = query_create_time_100ns(k32, h_proc)?;
            let prev_priority_class = k32
                .get_priority_class
                .and_then(|f| {
                    let p = unsafe { f(h_proc) };
                    (p != 0).then_some(p)
                });
            let mut flushed_idx: Option<usize> = None;
            if let Some((root, ref mut st)) = persist_ctx {
                flushed_idx = Some(st.modified_processes.len());
                st.modified_processes.push(SavedProcessState {
                    pid,
                    create_time_100ns,
                    name: exe_name.to_string(),
                    role: "game".to_string(),
                    prev_priority_class,
                    prev_affinity_mask: None,
                    eco_qos_applied: true,
                });
                let _ = save_quick_boost_state(root, st);
            }
            let prio_ok = k32
                .set_priority_class
                .map(|f| unsafe { f(h_proc, HIGH_PRIORITY_CLASS) != 0 })
                .unwrap_or(false);
            let eco_ok = set_eco_qos_state(k32, h_proc, false);
            if !prio_ok && !eco_ok {
                if let Some(idx) = flushed_idx {
                    if let Some((root, ref mut st)) = persist_ctx {
                        if idx < st.modified_processes.len() {
                            st.modified_processes.remove(idx);
                            let _ = save_quick_boost_state(root, st);
                        }
                    }
                }
                return None;
            }
            logs.push((
                "success".to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "Boosted {} (PID {}): High priority ({}), EcoQoS disabled ({}).",
                        exe_name,
                        pid,
                        if prio_ok { "ok" } else { "skipped" },
                        if eco_ok { "ok" } else { "skipped" }
                    ),
                    AppLanguage::Ru => format!(
                        "Ускорен процесс {} (PID {}): приоритет High ({}), EcoQoS отключён ({}).",
                        exe_name,
                        pid,
                        if prio_ok { "ок" } else { "пропуск" },
                        if eco_ok { "ок" } else { "пропуск" }
                    ),
                },
            ));
            let final_entry = SavedProcessState {
                pid,
                create_time_100ns,
                name: exe_name.to_string(),
                role: "game".to_string(),
                prev_priority_class,
                prev_affinity_mask: None,
                eco_qos_applied: eco_ok,
            };
            if let Some(idx) = flushed_idx {
                if let Some((root, ref mut st)) = persist_ctx {
                    if idx < st.modified_processes.len() {
                        st.modified_processes[idx] = final_entry.clone();
                        let _ = save_quick_boost_state(root, st);
                    }
                }
            }
            Some(final_entry)
        })();
        unsafe {
            let _ = CloseHandle(h_proc);
        }
        saved
    }

    fn throttle_single_process(
        k32: &Kernel32Dyn,
        pid: u32,
        exe_name: &str,
        role: &str,
        bg_affinity_mask: Option<usize>,
        mut persist_ctx: Option<(&Path, &mut QuickBoostPersistState)>,
    ) -> Option<SavedProcessState> {
        if pid <= 4 || pid == std::process::id() || is_excluded_from_throttling(exe_name) {
            return None;
        }
        let (h_proc, _err) = open_process_for_tuning(pid);
        if h_proc == 0 {
            return None;
        }
        let saved = (|| {
            let create_time_100ns = query_create_time_100ns(k32, h_proc)?;
            let prev_priority_class = k32.get_priority_class.and_then(|f| {
                let p = unsafe { f(h_proc) };
                (p != 0).then_some(p)
            });

            let mut target_safe_mask: Option<usize> = None;
            let mut baseline_proc_mask: Option<usize> = None;
            if let (Some(target_mask), Some(get_aff)) =
                (bg_affinity_mask, k32.get_process_affinity_mask)
            {
                let mut proc_mask: usize = 0;
                let mut sys_mask: usize = 0;
                if unsafe { get_aff(h_proc, &mut proc_mask, &mut sys_mask) != 0 } && proc_mask != 0
                {
                    if let Some(safe_mask) = safe_intersect_affinity(target_mask, sys_mask) {
                        if proc_mask != safe_mask {
                            baseline_proc_mask = Some(proc_mask);
                            target_safe_mask = Some(safe_mask);
                        }
                    }
                }
            }

            let mut flushed_idx: Option<usize> = None;
            if let Some((root, ref mut st)) = persist_ctx {
                flushed_idx = Some(st.modified_processes.len());
                st.modified_processes.push(SavedProcessState {
                    pid,
                    create_time_100ns,
                    name: exe_name.to_string(),
                    role: role.to_string(),
                    prev_priority_class,
                    prev_affinity_mask: baseline_proc_mask,
                    eco_qos_applied: true,
                });
                let _ = save_quick_boost_state(root, st);
            }

            let mut prev_affinity_mask: Option<usize> = None;
            let mut aff_applied = false;
            if let (Some(safe_mask), Some(set_aff)) = (target_safe_mask, k32.set_process_affinity_mask)
            {
                if unsafe { set_aff(h_proc, safe_mask) != 0 } {
                    prev_affinity_mask = baseline_proc_mask;
                    aff_applied = true;
                }
            }

            let prio_applied = k32
                .set_priority_class
                .map(|f| unsafe { f(h_proc, BELOW_NORMAL_PRIORITY_CLASS) != 0 })
                .unwrap_or(false);
            let eco_applied = set_eco_qos_state(k32, h_proc, true);

            if !prio_applied && !eco_applied && !aff_applied {
                if let Some(idx) = flushed_idx {
                    if let Some((root, ref mut st)) = persist_ctx {
                        if idx < st.modified_processes.len() {
                            st.modified_processes.remove(idx);
                            let _ = save_quick_boost_state(root, st);
                        }
                    }
                }
                return None;
            }
            let final_entry = SavedProcessState {
                pid,
                create_time_100ns,
                name: exe_name.to_string(),
                role: role.to_string(),
                prev_priority_class: prio_applied.then_some(prev_priority_class).flatten(),
                prev_affinity_mask,
                eco_qos_applied: eco_applied,
            };
            if let Some(idx) = flushed_idx {
                if let Some((root, ref mut st)) = persist_ctx {
                    if idx < st.modified_processes.len() {
                        st.modified_processes[idx] = final_entry.clone();
                        let _ = save_quick_boost_state(root, st);
                    }
                }
            }
            Some(final_entry)
        })();
        unsafe {
            let _ = CloseHandle(h_proc);
        }
        saved
    }

    fn restore_state_internal(
        k32: &Kernel32Dyn,
        state: &QuickBoostPersistState,
        unlock_timer_allowed: bool,
        lang: AppLanguage,
        logs: &mut Vec<(String, String)>,
    ) -> (usize, usize) {
        let mut restored = 0usize;
        let mut skipped_stale = 0usize;

        for saved in &state.modified_processes {
            if !verify_process_identity(k32, saved.pid, saved.create_time_100ns) {
                skipped_stale += 1;
                continue;
            }
            let (h_proc, _err) = open_process_for_tuning(saved.pid);
            if h_proc == 0 {
                skipped_stale += 1;
                continue;
            }
            // Re-check creation time on the opened handle before mutating anything.
            let handle_ct = query_create_time_100ns(k32, h_proc).unwrap_or(0);
            if !process_identity_matches(saved.pid, saved.create_time_100ns, saved.pid, handle_ct) {
                unsafe {
                    let _ = CloseHandle(h_proc);
                }
                skipped_stale += 1;
                continue;
            }

            let mut touched = false;
            if let (Some(orig_prio), Some(set_prio)) =
                (saved.prev_priority_class, k32.set_priority_class)
            {
                if unsafe { set_prio(h_proc, orig_prio) != 0 } {
                    touched = true;
                }
            }
            if saved.eco_qos_applied && set_eco_qos_state(k32, h_proc, false) {
                touched = true;
            }
            if let (Some(orig_aff), Some(set_aff)) =
                (saved.prev_affinity_mask, k32.set_process_affinity_mask)
            {
                if orig_aff != 0 && unsafe { set_aff(h_proc, orig_aff) != 0 } {
                    touched = true;
                }
            }
            unsafe {
                let _ = CloseHandle(h_proc);
            }
            if touched {
                restored += 1;
            }
        }

        if state.power_scheme_changed {
            if let Some(ref prev_guid) = state.previous_power_scheme_guid {
                if set_active_power_scheme_guid(prev_guid) {
                    logs.push((
                        "info".to_string(),
                        match lang {
                            AppLanguage::En => format!("Restored power scheme: {}.", prev_guid),
                            AppLanguage::Ru => format!("Восстановлена схема питания: {}.", prev_guid),
                        },
                    ));
                } else {
                    logs.push((
                        "warn".to_string(),
                        match lang {
                            AppLanguage::En => {
                                format!("Failed to restore previous power scheme ({}).", prev_guid)
                            }
                            AppLanguage::Ru => {
                                format!("Не удалось восстановить схему питания ({}).", prev_guid)
                            }
                        },
                    ));
                }
            }
        }

        if state.locked_timer_by_quick_boost && unlock_timer_allowed {
            match crate::backend::timer::unlock_timer_resolution() {
                Ok(ms) => logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => format!("System timer unlocked ({:.3} ms).", ms),
                        AppLanguage::Ru => format!("Системный таймер разблокирован ({:.3} мс).", ms),
                    },
                )),
                Err(e) => logs.push(("warn".to_string(), e)),
            }
        }

        (restored, skipped_stale)
    }

    fn collect_game_targets(
        procs: &[(u32, String)],
        primary_game: Option<&DetectedGame>,
        custom_games: &[String],
    ) -> Vec<(u32, String)> {
        let self_pid = std::process::id();
        let mut out: Vec<(u32, String)> = Vec::new();
        if let Some(g) = primary_game {
            if g.pid > 4 && g.pid != self_pid && !is_excluded_from_throttling(&g.exe_name) {
                out.push((g.pid, g.exe_name.clone()));
            }
        }
        for (pid, exe_name) in procs {
            if *pid <= 4 || *pid == self_pid || out.iter().any(|(p, _)| p == pid) {
                continue;
            }
            if match_game_stem(exe_name, custom_games).is_some() {
                out.push((*pid, exe_name.clone()));
            }
        }
        out
    }

    fn engage_quick_boost_internal(
        root: &Path,
        opts: &QuickBoostOptions,
        auto_engaged: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        let k32 = load_kernel32_dyn();
        let mut logs: Vec<(String, String)> = Vec::new();
        let mut carry_timer_ownership = false;

        // Recover any stale/previous Quick Boost state so original baselines are never lost.
        if let Some(prev_state) = load_quick_boost_state(root) {
            carry_timer_ownership = prev_state.locked_timer_by_quick_boost;
            let (restored, skipped) = restore_state_internal(&k32, &prev_state, false, lang, &mut logs);
            remove_quick_boost_state(root);
            logs.push((
                "info".to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "Recovered prior Quick Boost state ({} restored, {} stale skipped).",
                        restored, skipped
                    ),
                    AppLanguage::Ru => format!(
                        "Восстановлено предыдущее состояние быстрого буста ({} возвр., {} устар. проп.).",
                        restored, skipped
                    ),
                },
            ));
        }

        let topology = detect_cpu_topology_native();
        let topology_ru = topology.format_summary(AppLanguage::Ru);
        let topology_en = topology.format_summary(AppLanguage::En);
        logs.push((
            "info".to_string(),
            match lang {
                AppLanguage::En => format!("CPU topology: {}", topology_en),
                AppLanguage::Ru => format!("Топология ЦП: {}", topology_ru),
            },
        ));

        let procs = snapshot_running_processes();
        let active_game = detect_active_game_native(&opts.custom_games);
        let game_targets = collect_game_targets(&procs, active_game.as_ref(), &opts.custom_games);
        let game_pids: Vec<u32> = game_targets.iter().map(|(pid, _)| *pid).collect();

        let active_game_create_time_100ns = active_game.as_ref().and_then(|g| {
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, g.pid) };
            if h == 0 {
                return None;
            }
            let ct = query_create_time_100ns(&k32, h);
            unsafe {
                let _ = CloseHandle(h);
            }
            ct
        });

        let mut state = QuickBoostPersistState {
            engaged_at: current_local_iso8601(),
            auto_engaged,
            overlay_only: false,
            active_game_pid: active_game.as_ref().map(|g| g.pid),
            active_game_create_time_100ns,
            active_game_name: active_game.as_ref().map(|g| g.exe_name.clone()),
            locked_timer_by_quick_boost: carry_timer_ownership,
            previous_power_scheme_guid: get_active_power_scheme_guid(),
            power_scheme_changed: false,
            modified_processes: Vec::new(),
            topology_summary_ru: topology_ru,
            topology_summary_en: topology_en,
            throttled_count: 0,
            boosted_game_count: 0,
        };

        // Flush baseline state BEFORE any process, timer, or power scheme mutation.
        if let Err(err) = save_quick_boost_state(root, &state) {
            logs.push(("error".to_string(), err.clone()));
            return ActionResult {
                success: false,
                message: err,
                log_entries: logs,
            };
        }

        let mut boosted_game_count = 0usize;
        for (pid, exe_name) in &game_targets {
            if boost_game_process(&k32, *pid, exe_name, lang, &mut logs, Some((root, &mut state)))
                .is_some()
            {
                boosted_game_count += 1;
            }
        }
        state.boosted_game_count = boosted_game_count;

        // Lock 0.500 ms timer resolution and track ownership.
        let already_locked = TIMER_LOCKED.load(Ordering::SeqCst);
        let mut locked_timer_by_quick_boost = carry_timer_ownership;
        match crate::backend::timer::lock_timer_resolution_05ms() {
            Ok((cur_ms, _max_ms)) => {
                if !already_locked || carry_timer_ownership {
                    locked_timer_by_quick_boost = true;
                }
                state.locked_timer_by_quick_boost = locked_timer_by_quick_boost;
                let _ = save_quick_boost_state(root, &state);
                logs.push((
                    "success".to_string(),
                    match lang {
                        AppLanguage::En => format!("System timer locked at {:.3} ms.", cur_ms),
                        AppLanguage::Ru => format!("Системный таймер зафиксирован на {:.3} мс.", cur_ms),
                    },
                ));
            }
            Err(e) => logs.push(("warn".to_string(), e)),
        }

        // Switch to Ultimate / High Performance power plan.
        let (previous_power_scheme_guid, power_scheme_changed, activated_guid) =
            switch_to_high_perf_scheme();
        if previous_power_scheme_guid.is_some() {
            state.previous_power_scheme_guid = previous_power_scheme_guid;
        }
        state.power_scheme_changed = power_scheme_changed;
        let _ = save_quick_boost_state(root, &state);
        if power_scheme_changed {
            let tag = activated_guid.as_deref().unwrap_or(HIGH_PERF_GUID);
            logs.push((
                "success".to_string(),
                match lang {
                    AppLanguage::En => format!("Power scheme switched to high performance ({}).", tag),
                    AppLanguage::Ru => format!("Схема питания переключена на производительную ({}).", tag),
                },
            ));
        } else {
            logs.push((
                "info".to_string(),
                tr(
                    lang,
                    "Power scheme already optimal or unchanged.",
                    "Схема питания уже оптимальна или не изменялась.",
                )
                .to_string(),
            ));
        }

        // Optional threshold Standby RAM purge.
        if opts.purge_ram_below_free_pct > 0 {
            if let Some(bd) = crate::backend::actions::query_ram_breakdown_sync() {
                if bd.total_mb > 0 {
                    let free_pct = bd.free_mb.saturating_mul(100) / bd.total_mb;
                    if free_pct < opts.purge_ram_below_free_pct as u64 {
                        match crate::backend::actions::clean_memory_native_sync_lang(lang) {
                            Ok(res) => logs.push(("success".to_string(), res.message)),
                            Err(e) => logs.push(("warn".to_string(), e)),
                        }
                    } else {
                        logs.push((
                            "info".to_string(),
                            match lang {
                                AppLanguage::En => format!(
                                    "Standby RAM purge skipped ({}% free >= {}% threshold).",
                                    free_pct, opts.purge_ram_below_free_pct
                                ),
                                AppLanguage::Ru => format!(
                                    "Очистка Standby RAM пропущена (свободно {}% >= порог {}%).",
                                    free_pct, opts.purge_ram_below_free_pct
                                ),
                            },
                        ));
                    }
                }
            }
        }

        // Smart background throttling (EcoQoS + Below-Normal + topology affinity mask).
        let mut throttled_count = 0usize;
        if opts.enable_eco_qos_throttle {
            for (pid, exe_name) in &procs {
                if !is_background_throttle_eligible(exe_name, &game_pids, *pid) {
                    continue;
                }
                if throttle_single_process(
                    &k32,
                    *pid,
                    exe_name,
                    "background",
                    topology.background_affinity_mask,
                    Some((root, &mut state)),
                )
                .is_some()
                {
                    throttled_count += 1;
                }
            }
            logs.push((
                if throttled_count > 0 {
                    "success"
                } else {
                    "info"
                }
                .to_string(),
                match lang {
                    AppLanguage::En => {
                        format!("Smart background throttling applied to {} process(es).", throttled_count)
                    }
                    AppLanguage::Ru => {
                        format!("EcoQoS и парковка применены к {} фоновым процессам.", throttled_count)
                    }
                },
            ));
        }

        state.throttled_count = throttled_count;
        if state.active_game_create_time_100ns.is_none() {
            state.active_game_create_time_100ns = active_game.as_ref().and_then(|g| {
                state
                    .modified_processes
                    .iter()
                    .find(|m| m.pid == g.pid)
                    .map(|m| m.create_time_100ns)
            });
        }

        if let Err(err) = save_quick_boost_state(root, &state) {
            logs.push(("error".to_string(), err.clone()));
            return ActionResult {
                success: false,
                message: err,
                log_entries: logs,
            };
        }

        let msg = match lang {
            AppLanguage::En => format!(
                "Quick Boost enabled: 0.500 ms timer, games boosted: {}, background throttled: {}.",
                boosted_game_count, throttled_count
            ),
            AppLanguage::Ru => format!(
                "Быстрый буст включён: таймер 0.500 мс, ускорено игр: {}, придушено фона: {}.",
                boosted_game_count, throttled_count
            ),
        };
        ActionResult {
            success: true,
            message: msg,
            log_entries: logs,
        }
    }

    pub fn engage_quick_boost_native(
        root: &Path,
        opts: &QuickBoostOptions,
        lang: AppLanguage,
    ) -> ActionResult {
        engage_quick_boost_internal(root, opts, false, lang)
    }

    pub fn disengage_quick_boost_native(
        root: &Path,
        gaming_mode_active: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        let Some(state) = load_quick_boost_state(root) else {
            return ActionResult {
                success: true,
                message: tr(
                    lang,
                    "Quick Boost is not currently active.",
                    "Быстрый буст сейчас не активен.",
                )
                .to_string(),
                log_entries: Vec::new(),
            };
        };

        let k32 = load_kernel32_dyn();
        let mut logs: Vec<(String, String)> = Vec::new();
        let (restored, skipped_stale) =
            restore_state_internal(&k32, &state, !gaming_mode_active, lang, &mut logs);
        remove_quick_boost_state(root);

        let msg = match lang {
            AppLanguage::En => format!(
                "Quick Boost disabled: restored {} process(es), skipped {} exited/stale.",
                restored, skipped_stale
            ),
            AppLanguage::Ru => format!(
                "Быстрый буст выключен: восстановлено процессов: {}, пропущено завершённых: {}.",
                restored, skipped_stale
            ),
        };
        logs.push(("success".to_string(), msg.clone()));
        ActionResult {
            success: true,
            message: msg,
            log_entries: logs,
        }
    }

    pub fn throttle_heavy_overlays_only_native(root: &Path, lang: AppLanguage) -> ActionResult {
        let k32 = load_kernel32_dyn();
        let topology = detect_cpu_topology_native();
        let procs = snapshot_running_processes();
        let active_game = detect_active_game_native(&[]);
        let game_pids: Vec<u32> = active_game.iter().map(|g| g.pid).collect();

        let mut state = load_quick_boost_state(root).unwrap_or_else(|| QuickBoostPersistState {
            engaged_at: current_local_iso8601(),
            overlay_only: true,
            topology_summary_ru: topology.format_summary(AppLanguage::Ru),
            topology_summary_en: topology.format_summary(AppLanguage::En),
            ..Default::default()
        });

        let mut newly_throttled = 0usize;
        let mut logs: Vec<(String, String)> = Vec::new();
        for (pid, exe_name) in &procs {
            if !is_heavy_overlay_eligible(exe_name, &game_pids, *pid) {
                continue;
            }
            let already_saved = state
                .modified_processes
                .iter()
                .any(|m| m.pid == *pid && verify_process_identity(&k32, m.pid, m.create_time_100ns));
            if already_saved {
                continue;
            }
            if let Some(saved) = throttle_single_process(
                &k32,
                *pid,
                exe_name,
                "overlay",
                topology.background_affinity_mask,
                None,
            ) {
                state.modified_processes.push(saved);
                newly_throttled += 1;
            }
        }

        state.throttled_count = state
            .modified_processes
            .iter()
            .filter(|m| m.role == "background" || m.role == "overlay")
            .count();

        if newly_throttled > 0 {
            if let Err(err) = save_quick_boost_state(root, &state) {
                logs.push(("error".to_string(), err.clone()));
                return ActionResult {
                    success: false,
                    message: err,
                    log_entries: logs,
                };
            }
        }

        let msg = if newly_throttled > 0 {
            match lang {
                AppLanguage::En => format!(
                    "Throttled {} heavy overlay process(es) with EcoQoS and topology affinity.",
                    newly_throttled
                ),
                AppLanguage::Ru => format!(
                    "Придушено тяжёлых оверлеев: {} (EcoQoS и парковка по ядрам).",
                    newly_throttled
                ),
            }
        } else {
            tr(
                lang,
                "No additional unprotected heavy overlays needed throttling.",
                "Новых тяжёлых оверлеев для приглушения не найдено.",
            )
            .to_string()
        };
        logs.push((
            if newly_throttled > 0 {
                "success"
            } else {
                "info"
            }
            .to_string(),
            msg.clone(),
        ));
        ActionResult {
            success: true,
            message: msg,
            log_entries: logs,
        }
    }

    pub fn query_quick_boost_status(root: &Path, lang: AppLanguage) -> QuickBoostLiveStatus {
        let state = load_quick_boost_state(root);
        let topology = detect_cpu_topology_native();
        let active_game = detect_active_game_native(&[]);
        format_status_from_state(state.as_ref(), active_game.as_ref(), topology, lang)
    }

    pub fn poll_auto_watch_tick_native(
        root: &Path,
        opts: &QuickBoostOptions,
        gaming_mode_active: bool,
        lang: AppLanguage,
    ) -> QuickBoostLiveStatus {
        if crate::backend::types::is_demo_mode() {
            return build_demo_quick_boost_status(lang);
        }
        let topology = detect_cpu_topology_native();
        let active_game = detect_active_game_native(&opts.custom_games);
        let existing_state = load_quick_boost_state(root);

        if opts.auto_watch_games && !gaming_mode_active {
            let full_active = existing_state.as_ref().is_some_and(|s| !s.overlay_only);
            if active_game.is_some() && !full_active {
                let _ = engage_quick_boost_internal(root, opts, true, lang);
            } else if active_game.is_none() {
                if let Some(ref st) = existing_state {
                    if !st.overlay_only && st.auto_engaged {
                        let k32 = load_kernel32_dyn();
                        let tracked_alive = match (st.active_game_pid, st.active_game_create_time_100ns)
                        {
                            (Some(pid), Some(ct)) => verify_process_identity(&k32, pid, ct),
                            _ => false,
                        };
                        if !tracked_alive {
                            let _ = disengage_quick_boost_native(root, gaming_mode_active, lang);
                        }
                    }
                }
            }
        }

        let latest_state = load_quick_boost_state(root);
        format_status_from_state(latest_state.as_ref(), active_game.as_ref(), topology, lang)
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn detect_cpu_topology_native() -> CpuTopologyProfile {
        build_topology_profile(&[], &[], false)
    }

    pub fn detect_active_game_native(_custom_games: &[String]) -> Option<DetectedGame> {
        None
    }

    pub fn engage_quick_boost_native(
        _root: &Path,
        _opts: &QuickBoostOptions,
        lang: AppLanguage,
    ) -> ActionResult {
        ActionResult {
            success: true,
            message: tr(
                lang,
                "Quick Boost is available on Windows only.",
                "Быстрый буст доступен только в Windows.",
            )
            .to_string(),
            log_entries: vec![(
                "info".to_string(),
                tr(
                    lang,
                    "Skipped native Quick Boost on non-Windows host.",
                    "Пропущен нативный быстрый буст вне Windows.",
                )
                .to_string(),
            )],
        }
    }

    pub fn disengage_quick_boost_native(
        _root: &Path,
        _gaming_mode_active: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        ActionResult {
            success: true,
            message: tr(
                lang,
                "Quick Boost is available on Windows only.",
                "Быстрый буст доступен только в Windows.",
            )
            .to_string(),
            log_entries: Vec::new(),
        }
    }

    pub fn throttle_heavy_overlays_only_native(_root: &Path, lang: AppLanguage) -> ActionResult {
        ActionResult {
            success: true,
            message: tr(
                lang,
                "Overlay throttling is available on Windows only.",
                "Приглушение оверлеев доступно только в Windows.",
            )
            .to_string(),
            log_entries: Vec::new(),
        }
    }

    pub fn query_quick_boost_status(root: &Path, lang: AppLanguage) -> QuickBoostLiveStatus {
        let state = load_quick_boost_state(root);
        let topology = detect_cpu_topology_native();
        format_status_from_state(state.as_ref(), None, topology, lang)
    }

    pub fn poll_auto_watch_tick_native(
        root: &Path,
        _opts: &QuickBoostOptions,
        _gaming_mode_active: bool,
        lang: AppLanguage,
    ) -> QuickBoostLiveStatus {
        if crate::backend::types::is_demo_mode() {
            return build_demo_quick_boost_status(lang);
        }
        query_quick_boost_status(root, lang)
    }
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn core(efficiency_class: u8, group: u16, mask: u64) -> CoreTopologyEntry {
        CoreTopologyEntry {
            efficiency_class,
            group,
            mask,
        }
    }

    #[test]
    fn topology_hybrid_pe_parks_on_e_cores() {
        let cores = [
            core(1, 0, 0x003),
            core(1, 0, 0x00C),
            core(1, 0, 0x030),
            core(1, 0, 0x0C0),
            core(0, 0, 0x100),
            core(0, 0, 0x200),
            core(0, 0, 0x400),
            core(0, 0, 0x800),
        ];
        let profile = build_topology_profile(&cores, &[], false);
        assert_eq!(profile.kind, CpuTopologyKind::HybridPE);
        assert_eq!(profile.physical_cores, 8);
        assert_eq!(profile.logical_threads, 12);
        assert_eq!(profile.p_core_mask, 0x0FF);
        assert_eq!(profile.e_core_mask, 0xF00);
        assert_eq!(profile.background_affinity_mask, Some(0xF00));
        assert!(profile.format_summary(AppLanguage::En).contains("E-cores"));
        assert!(profile.format_summary(AppLanguage::Ru).contains("E-ядра"));
    }

    #[test]
    fn topology_dual_ccd_x3d_and_symmetric_parks_on_secondary_ccd() {
        // 16C/32T X3D where CCD1 (upper half) holds the larger 96 MB V-Cache.
        let mut cores = Vec::new();
        for i in 0..16u64 {
            cores.push(core(0, 0, 0b11 << (i * 2)));
        }
        let x3d_l3 = [
            CacheTopologyEntry {
                level: 3,
                size_bytes: 32 * 1024 * 1024,
                group: 0,
                mask: 0x0000_FFFF,
            },
            CacheTopologyEntry {
                level: 3,
                size_bytes: 96 * 1024 * 1024,
                group: 0,
                mask: 0xFFFF_0000,
            },
        ];
        let x3d = build_topology_profile(&cores, &x3d_l3, false);
        assert_eq!(x3d.kind, CpuTopologyKind::DualCcd);
        assert_eq!(x3d.primary_ccd_mask, 0xFFFF_0000);
        assert_eq!(x3d.secondary_ccd_mask, 0x0000_FFFF);
        assert_eq!(x3d.background_affinity_mask, Some(0x0000_FFFF));

        // Symmetric 32 MB + 32 MB keeps CCD0 primary and parks bg on CCD1.
        let sym_l3 = [
            CacheTopologyEntry {
                level: 3,
                size_bytes: 32 * 1024 * 1024,
                group: 0,
                mask: 0x0000_FFFF,
            },
            CacheTopologyEntry {
                level: 3,
                size_bytes: 32 * 1024 * 1024,
                group: 0,
                mask: 0xFFFF_0000,
            },
        ];
        let sym = build_topology_profile(&cores, &sym_l3, false);
        assert_eq!(sym.kind, CpuTopologyKind::DualCcd);
        assert_eq!(sym.primary_ccd_mask, 0x0000_FFFF);
        assert_eq!(sym.secondary_ccd_mask, 0xFFFF_0000);
        assert_eq!(sym.background_affinity_mask, Some(0xFFFF_0000));
    }

    #[test]
    fn topology_uniform_5600x_4core_and_small_cpu_guards() {
        let ryzen_5600x = [
            core(0, 0, 0x003),
            core(0, 0, 0x00C),
            core(0, 0, 0x030),
            core(0, 0, 0x0C0),
            core(0, 0, 0x300),
            core(0, 0, 0xC00),
        ];
        let p6 = build_topology_profile(&ryzen_5600x, &[], false);
        assert_eq!(p6.kind, CpuTopologyKind::UniformLastCores);
        assert_eq!(p6.background_affinity_mask, Some(0xF00));
        assert_eq!(p6.background_affinity_mask.unwrap() & 0x00F, 0);

        let quad = [
            core(0, 0, 0x03),
            core(0, 0, 0x0C),
            core(0, 0, 0x30),
            core(0, 0, 0xC0),
        ];
        let p4 = build_topology_profile(&quad, &[], false);
        assert_eq!(p4.kind, CpuTopologyKind::UniformLastCores);
        assert_eq!(p4.background_affinity_mask, Some(0xC0));
        assert_eq!(p4.background_affinity_mask.unwrap() & 0x0F, 0);

        let dual = [core(0, 0, 0x03), core(0, 0, 0x0C)];
        let p2 = build_topology_profile(&dual, &[], false);
        assert_eq!(p2.kind, CpuTopologyKind::FallbackUnpinned);
        assert_eq!(p2.background_affinity_mask, None);

        let p_multi = build_topology_profile(&ryzen_5600x, &[], true);
        assert_eq!(p_multi.kind, CpuTopologyKind::FallbackUnpinned);
        assert_eq!(p_multi.background_affinity_mask, None);
        assert!(p_multi.multi_group);

        assert_eq!(safe_intersect_affinity(0xF00, 0x00F), None);
        assert_eq!(safe_intersect_affinity(0xF00, 0x3FF), Some(0x300));
    }

    #[test]
    fn protected_and_streamer_process_exclusions() {
        for forbidden in [
            "obs64.exe",
            "audiodg",
            "winws.exe",
            "winws2",
            "zapret",
            "UltraGamingMode.exe",
            "vgk.exe",
            "vgc",
            "FACEITService.exe",
            "EasyAntiCheat_EOS.exe",
            "BEService",
            "dwm.exe",
            "explorer.exe",
            "lsass",
            "steamwebhelper.exe",
        ] {
            assert!(
                is_excluded_from_throttling(forbidden),
                "must exclude {forbidden}"
            );
            assert!(
                !is_background_throttle_eligible(forbidden, &[], 5000),
                "must not throttle {forbidden}"
            );
            assert!(
                !is_heavy_overlay_eligible(forbidden, &[], 5000),
                "must not overlay-throttle {forbidden}"
            );
        }

        assert!(is_background_throttle_eligible("Discord.exe", &[], 2200));
        assert!(is_background_throttle_eligible("chrome.exe", &[999], 2201));
        assert!(!is_background_throttle_eligible("chrome.exe", &[2201], 2201));
        assert!(is_heavy_overlay_eligible("OverwolfBrowser.exe", &[], 3333));
        assert!(is_heavy_overlay_eligible("wallpaper64.exe", &[], 3334));
    }

    #[test]
    fn stale_pid_create_time_guard_and_state_json_roundtrip() {
        assert!(process_identity_matches(4242, 133_700_000_000, 4242, 133_700_000_000));
        assert!(!process_identity_matches(4242, 133_700_000_000, 4242, 133_700_000_001));
        assert!(!process_identity_matches(4242, 133_700_000_000, 4243, 133_700_000_000));
        assert!(!process_identity_matches(4242, 0, 4242, 0));
        assert!(!process_identity_matches(4, 100, 4, 100));

        let tmp = std::env::temp_dir().join(format!("ugm_live_boost_rt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = QuickBoostPersistState {
            engaged_at: "2026-12-25T12:00:00Z".to_string(),
            auto_engaged: true,
            overlay_only: false,
            active_game_pid: Some(14820),
            active_game_create_time_100ns: Some(133_700_555_000),
            active_game_name: Some("cs2.exe".to_string()),
            locked_timer_by_quick_boost: true,
            previous_power_scheme_guid: Some("381b4222-f694-41f0-9685-ff5bb260df2e".to_string()),
            power_scheme_changed: true,
            modified_processes: vec![SavedProcessState {
                pid: 8800,
                create_time_100ns: 133_700_111_000,
                name: "discord.exe".to_string(),
                role: "background".to_string(),
                prev_priority_class: Some(0x20),
                prev_affinity_mask: Some(0xFFF),
                eco_qos_applied: true,
            }],
            topology_summary_ru: "ru".to_string(),
            topology_summary_en: "en".to_string(),
            throttled_count: 1,
            boosted_game_count: 1,
        };
        save_quick_boost_state(&tmp, &state).expect("save quick boost state");
        let bytes = std::fs::read(quick_boost_state_path(&tmp)).expect("read bytes");
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let loaded = load_quick_boost_state(&tmp).expect("load quick boost state");
        assert_eq!(loaded, state);
        remove_quick_boost_state(&tmp);
        assert!(load_quick_boost_state(&tmp).is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn game_stem_matching_and_fullscreen_heuristic() {
        let custom = vec!["MyIndieGame.exe".to_string()];
        assert_eq!(match_game_stem("myindiegame.exe", &custom), Some("custom_list"));
        assert_eq!(match_game_stem("cs2.exe", &custom), Some("known_list"));
        assert_eq!(match_game_stem("VALORANT-Win64-Shipping.exe", &[]), Some("known_list"));
        assert_eq!(match_game_stem("Marvel-Win64-Shipping.exe", &[]), Some("known_list"));
        assert_eq!(match_game_stem("obs64.exe", &["obs64".to_string()]), None);
        assert_eq!(match_game_stem("discord.exe", &[]), None);

        assert!(is_rect_covering_monitor(0, 0, 1920, 1080, 0, 0, 1920, 1080));
        assert!(is_rect_covering_monitor(-1, 0, 1921, 1080, 0, 0, 1920, 1080));
        assert!(!is_rect_covering_monitor(100, 100, 1800, 980, 0, 0, 1920, 1080));
        assert!(!is_rect_covering_monitor(0, 0, 0, 0, 0, 0, 1920, 1080));

        for non_game in [
            "explorer.exe",
            "chrome.exe",
            "obs64.exe",
            "WindowsTerminal.exe",
            "Code.exe",
            "UltraGamingMode.exe",
            "discord.exe",
            "telegram.exe",
        ] {
            assert!(is_excluded_from_fullscreen_heuristic(non_game), "{non_game}");
        }
        assert!(!is_excluded_from_fullscreen_heuristic("SomeNewGame-Win64-Shipping.exe"));
    }

    #[test]
    fn demo_status_and_guid_roundtrip() {
        let ru = build_demo_quick_boost_status(AppLanguage::Ru);
        let en = build_demo_quick_boost_status(AppLanguage::En);
        assert!(ru.active && en.active);
        assert_eq!(ru.active_game_label, "cs2.exe");
        assert!(ru.status_text.contains("0.500"));
        assert!(en.status_text.contains("0.500"));

        #[cfg(target_os = "windows")]
        {
            let sample = "e9a42b02-d5df-448d-aa00-03f14749eb61";
            let parsed = imp::parse_guid_struct(sample).expect("parse guid");
            assert_eq!(imp::format_guid_struct(&parsed), sample);
            assert!(imp::parse_guid_struct("not-a-guid").is_none());
        }
    }
}
