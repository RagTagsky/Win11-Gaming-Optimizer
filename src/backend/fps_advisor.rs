//! Read-only hardware / BIOS / Display Hz / Heavy Overlay FPS bottleneck scanner
//! and 1-click native monitor refresh rate fixer.
//!
//! 100% native Rust + Win32 / SMBIOS / SetupAPI / CfgMgr32 / User32 FFI
//! (zero WMI, zero PowerShell, zero external binaries).

use serde::{Deserialize, Serialize};

use crate::backend::types::ActionResult;
use crate::themes::AppLanguage;

pub const RAM_32GB_THRESHOLD_BYTES: u64 = 30 * 1024 * 1024 * 1024;
pub const REBAR_ENABLED_MIN_BAR_BYTES: u64 = 512 * 1024 * 1024;
pub const REBAR_WARN_MIN_VRAM_BYTES: u64 = 6 * 1024 * 1024 * 1024;
pub const REBAR_OK_MIN_VRAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvisorSeverity {
    Ok,
    Warn,
    Info,
}

impl AdvisorSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            AdvisorSeverity::Ok => "ok",
            AdvisorSeverity::Warn => "warn",
            AdvisorSeverity::Info => "info",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AdvisorFinding {
    pub id: String,
    pub category: String,
    pub title: String,
    pub value_text: String,
    pub detail: String,
    pub severity: AdvisorSeverity,
    pub action_id: String,
    pub action_label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FpsAdvisorReport {
    pub findings: Vec<AdvisorFinding>,
    pub warn_count: usize,
    pub summary_badge: String,
}

impl FpsAdvisorReport {
    pub fn from_findings(findings: Vec<AdvisorFinding>, lang: AppLanguage) -> Self {
        let warn_count = findings
            .iter()
            .filter(|f| f.severity == AdvisorSeverity::Warn)
            .count();
        let summary_badge = match (warn_count, lang) {
            (0, AppLanguage::En) => "Optimal · 0 warnings".to_string(),
            (0, AppLanguage::Ru) => "Оптимально · 0 замечаний".to_string(),
            (1, AppLanguage::En) => "1 bottleneck found".to_string(),
            (n, AppLanguage::En) => format!("{n} bottlenecks found"),
            (n, AppLanguage::Ru) => format!("Найдено узких мест: {n}"),
        };
        Self {
            findings,
            warn_count,
            summary_badge,
        }
    }
}

// ---------------------------------------------------------------------------
// Check 1: Display Refresh Rate pure evaluator
// ---------------------------------------------------------------------------

/// Evaluates whether a monitor is running significantly below its native max Hz
/// (e.g. a 144/165/240 Hz display reset to 60 Hz after a driver update).
/// Returns `(severity, needs_fix)`.
pub fn evaluate_refresh_rate(current_hz: u32, max_hz: u32) -> (AdvisorSeverity, bool) {
    if current_hz == 0 || max_hz == 0 {
        return (AdvisorSeverity::Info, false);
    }
    if max_hz >= 100 && current_hz.saturating_add(5) < max_hz {
        (AdvisorSeverity::Warn, true)
    } else {
        (AdvisorSeverity::Ok, false)
    }
}

// ---------------------------------------------------------------------------
// Check 2: Pure SMBIOS Type 17 RAM Parser
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SmbiosMemoryStick {
    pub size_mb: u32,
    pub memory_type_code: u8,
    pub memory_type_label: String,
    pub speed_mts: u32,
    pub configured_speed_mts: u32,
    pub effective_speed_mts: u32,
    pub device_locator: String,
    pub bank_locator: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SmbiosRamSummary {
    pub sticks: Vec<SmbiosMemoryStick>,
    pub populated_count: usize,
    pub total_mb: u64,
    pub channel_count: usize,
    pub is_single_channel: bool,
    pub memory_type_label: String,
    pub memory_type_code: u8,
    pub effective_speed_mts: u32,
    pub jedec_stock_warning: bool,
}

fn smbios_memory_type_label(code: u8) -> &'static str {
    match code {
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => "RAM",
    }
}

fn is_jedec_stock_without_xmp(memory_type_code: u8, effective_speed_mts: u32) -> bool {
    if effective_speed_mts == 0 {
        return false;
    }
    match memory_type_code {
        0x1A => effective_speed_mts <= 2400, // DDR4 stock JEDEC 2133 / 2400
        0x22 => effective_speed_mts <= 4800, // DDR5 stock JEDEC 4800 (or 3600/4000)
        0x18 => effective_speed_mts <= 1333, // DDR3 stock JEDEC 1066 / 1333
        _ => false,                          // Never false-warn soldered LPDDR4/LPDDR5
    }
}

fn extract_explicit_channel_id(text: &str) -> Option<char> {
    let upper = text.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return None;
    }
    // Look for "CHANNEL A" / "CHANNEL_B" / "CHANNELA" / "CH A" / "CH0"
    for prefix in ["CHANNEL", "CH"] {
        if let Some(idx) = upper.find(prefix) {
            let rest = &upper[idx + prefix.len()..];
            let rest = rest.trim_start_matches(|c: char| matches!(c, ' ' | '_' | '-' | ':'));
            if let Some(ch) = rest.chars().next() {
                if matches!(ch, 'A'..='H' | '0'..='7') {
                    return Some(ch);
                }
            }
        }
    }
    // Look for slot patterns like "DIMM_A1", "DIMM B2", "A1", "B2"
    for tok in upper.split(|c: char| !c.is_ascii_alphanumeric()) {
        let b = tok.as_bytes();
        if b.len() == 2 && matches!(b[0], b'A'..=b'H') && b[1].is_ascii_digit() {
            return Some(b[0] as char);
        }
    }
    None
}

fn infer_ram_channel_count(sticks: &[SmbiosMemoryStick]) -> usize {
    if sticks.len() <= 1 {
        return sticks.len();
    }
    let mut explicit_channels: Vec<char> = Vec::new();
    let mut all_have_explicit = true;
    for stick in sticks {
        let ch = extract_explicit_channel_id(&stick.device_locator)
            .or_else(|| extract_explicit_channel_id(&stick.bank_locator));
        match ch {
            Some(c) => {
                if !explicit_channels.contains(&c) {
                    explicit_channels.push(c);
                }
            }
            None => {
                all_have_explicit = false;
            }
        }
    }
    if all_have_explicit && !explicit_channels.is_empty() {
        return explicit_channels.len();
    }
    // Fallback: distinct non-empty locators across >= 2 sticks imply dual/quad channel
    let mut distinct_locators: Vec<String> = Vec::new();
    for stick in sticks {
        let key = format!(
            "{}|{}",
            stick.bank_locator.trim().to_ascii_uppercase(),
            stick.device_locator.trim().to_ascii_uppercase()
        );
        if key != "|" && !distinct_locators.contains(&key) {
            distinct_locators.push(key);
        }
    }
    if sticks.len() >= 4 && distinct_locators.len() >= 4 {
        4
    } else if sticks.len() >= 2 {
        2
    } else {
        1
    }
}

/// 100% safe, bounds-checked SMBIOS `RawSMBIOSData` ('RSMB') Type 17 parser.
/// Never panics on malformed, truncated, or empty buffers.
pub fn parse_smbios_memory_devices(raw_rsmb: &[u8]) -> SmbiosRamSummary {
    if raw_rsmb.len() < 8 {
        return SmbiosRamSummary::default();
    }
    let declared_len = u32::from_le_bytes([raw_rsmb[4], raw_rsmb[5], raw_rsmb[6], raw_rsmb[7]]) as usize;
    let table_end = raw_rsmb.len().min(8usize.saturating_add(declared_len));
    let table = &raw_rsmb[8..table_end];

    let mut sticks: Vec<SmbiosMemoryStick> = Vec::new();
    let mut pos = 0usize;

    while pos + 4 <= table.len() {
        let type_id = table[pos];
        let formatted_len = table[pos + 1] as usize;
        if formatted_len < 4 || pos.saturating_add(formatted_len) > table.len() {
            break;
        }
        let formatted = &table[pos..pos + formatted_len];

        // Parse SMBIOS unformatted string-set terminated by double NUL (\0\0).
        let str_start = pos + formatted_len;
        let mut strings: Vec<&str> = Vec::new();
        let mut cur = str_start;
        let next_pos = loop {
            if cur >= table.len() {
                break table.len();
            }
            if table[cur] == 0 {
                // Empty string-set is \0\0 (2 bytes); after >= 1 string, the last string already
                // consumed its own single NUL, so this NUL is the terminating second NUL.
                let skip = if strings.is_empty() { 2 } else { 1 };
                break cur.saturating_add(skip).min(table.len());
            }
            match table[cur..].iter().position(|&b| b == 0) {
                Some(len) => {
                    let s = std::str::from_utf8(&table[cur..cur + len])
                        .unwrap_or("")
                        .trim();
                    strings.push(s);
                    cur = cur + len + 1;
                }
                None => break table.len(),
            }
        };

        if type_id == 127 {
            break; // End-of-Table structure
        }

        if type_id == 17 && formatted_len >= 0x13 {
            let raw_size = u16::from_le_bytes([formatted[0x0C], formatted[0x0D]]);
            if raw_size != 0 && raw_size != 0xFFFF {
                let size_mb = if raw_size == 0x7FFF && formatted_len >= 0x20 {
                    let ext = u32::from_le_bytes([
                        formatted[0x1C],
                        formatted[0x1D],
                        formatted[0x1E],
                        formatted[0x1F],
                    ]);
                    ext & 0x7FFF_FFFF
                } else if (raw_size & 0x8000) != 0 {
                    ((raw_size & 0x7FFF) as u32) / 1024
                } else {
                    raw_size as u32
                };

                if size_mb > 0 {
                    let get_str = |idx: u8| -> String {
                        if idx == 0 {
                            return String::new();
                        }
                        strings
                            .get((idx - 1) as usize)
                            .copied()
                            .unwrap_or("")
                            .to_string()
                    };
                    let device_locator = get_str(formatted[0x10]);
                    let bank_locator = get_str(formatted[0x11]);
                    let memory_type_code = formatted[0x12];
                    let memory_type_label = smbios_memory_type_label(memory_type_code).to_string();

                    let mut speed_mts = if formatted_len >= 0x17 {
                        let raw_spd = u16::from_le_bytes([formatted[0x15], formatted[0x16]]);
                        if raw_spd == 0xFFFF && formatted_len >= 0x58 {
                            u32::from_le_bytes([
                                formatted[0x54],
                                formatted[0x55],
                                formatted[0x56],
                                formatted[0x57],
                            ])
                        } else if raw_spd == 0xFFFF {
                            0
                        } else {
                            raw_spd as u32
                        }
                    } else {
                        0
                    };

                    let configured_speed_mts = if formatted_len >= 0x22 {
                        let raw_cfg = u16::from_le_bytes([formatted[0x20], formatted[0x21]]);
                        if raw_cfg == 0xFFFF && formatted_len >= 0x5C {
                            u32::from_le_bytes([
                                formatted[0x58],
                                formatted[0x59],
                                formatted[0x5A],
                                formatted[0x5B],
                            ])
                        } else if raw_cfg == 0 || raw_cfg == 0xFFFF {
                            speed_mts
                        } else {
                            raw_cfg as u32
                        }
                    } else {
                        speed_mts
                    };

                    if speed_mts == 0 {
                        speed_mts = configured_speed_mts;
                    }
                    let effective_speed_mts = if configured_speed_mts > 0 {
                        configured_speed_mts
                    } else {
                        speed_mts
                    };

                    sticks.push(SmbiosMemoryStick {
                        size_mb,
                        memory_type_code,
                        memory_type_label,
                        speed_mts,
                        configured_speed_mts,
                        effective_speed_mts,
                        device_locator,
                        bank_locator,
                    });
                }
            }
        }

        if next_pos <= pos {
            break;
        }
        pos = next_pos;
    }

    if sticks.is_empty() {
        return SmbiosRamSummary::default();
    }

    let populated_count = sticks.len();
    let total_mb: u64 = sticks.iter().map(|s| s.size_mb as u64).sum();
    let channel_count = infer_ram_channel_count(&sticks);
    let is_single_channel = channel_count <= 1;
    let memory_type_code = sticks[0].memory_type_code;
    let memory_type_label = sticks[0].memory_type_label.clone();
    // Use the lowest non-zero configured speed across sticks (RAM bus runs at slowest stick)
    let effective_speed_mts = sticks
        .iter()
        .map(|s| s.effective_speed_mts)
        .filter(|&v| v > 0)
        .min()
        .unwrap_or(0);
    let jedec_stock_warning = is_jedec_stock_without_xmp(memory_type_code, effective_speed_mts);

    SmbiosRamSummary {
        sticks,
        populated_count,
        total_mb,
        channel_count,
        is_single_channel,
        memory_type_label,
        memory_type_code,
        effective_speed_mts,
        jedec_stock_warning,
    }
}

// ---------------------------------------------------------------------------
// Check 3: Pure PCIe Link Width/Gen & ReBAR / SAM Evaluators
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcieLinkVerdict {
    pub severity: AdvisorSeverity,
    pub width_degraded: bool,
    pub gen_low_max: bool,
    pub idle_aspm_downclocked: bool,
}

/// Evaluates GPU PCIe link width & speed.
/// Deliberately does NOT false-warn when `current_speed < max_speed` because modern GPUs
/// drop to PCIe Gen1/Gen2 at desktop idle (PCIe ASPM). Warns on degraded lane width
/// (`current_width < max_width`) or very old max Gen (`max_speed <= 2` on >= x8 GPU).
pub fn evaluate_pcie_link(
    current_width: Option<u32>,
    max_width: Option<u32>,
    current_speed: Option<u32>,
    max_speed: Option<u32>,
) -> PcieLinkVerdict {
    let width_degraded = match (current_width, max_width) {
        (Some(cw), Some(mw)) if cw > 0 && mw > 0 && cw < mw => true,
        _ => false,
    };
    let gen_low_max = match (max_speed, max_width) {
        (Some(ms), Some(mw)) if ms > 0 && ms <= 2 && mw >= 8 => true,
        (Some(ms), None) if ms > 0 && ms <= 2 => true,
        _ => false,
    };
    let idle_aspm_downclocked = match (current_speed, max_speed) {
        (Some(cs), Some(ms)) if cs > 0 && ms > 0 && cs < ms => true,
        _ => false,
    };

    let has_any = current_width.is_some()
        || max_width.is_some()
        || current_speed.is_some()
        || max_speed.is_some();

    let severity = if width_degraded || gen_low_max {
        AdvisorSeverity::Warn
    } else if has_any {
        AdvisorSeverity::Ok
    } else {
        AdvisorSeverity::Info
    };

    PcieLinkVerdict {
        severity,
        width_degraded,
        gen_low_max,
        idle_aspm_downclocked,
    }
}

/// Evaluates Resizable BAR / AMD SAM status from total GPU VRAM and largest PCI BAR aperture.
/// Returns `(severity, rebar_enabled)`.
pub fn evaluate_rebar_status(vram_bytes: u64, max_bar_bytes: u64) -> (AdvisorSeverity, bool) {
    if max_bar_bytes >= REBAR_ENABLED_MIN_BAR_BYTES
        && (vram_bytes == 0 || vram_bytes >= REBAR_OK_MIN_VRAM_BYTES)
    {
        return (AdvisorSeverity::Ok, true);
    }
    if max_bar_bytes > 0
        && max_bar_bytes < REBAR_ENABLED_MIN_BAR_BYTES
        && vram_bytes >= REBAR_WARN_MIN_VRAM_BYTES
    {
        return (AdvisorSeverity::Warn, false);
    }
    (AdvisorSeverity::Info, false)
}

// ---------------------------------------------------------------------------
// Check 4: Pure Heavy Overlay & 32 GB Memory Compression Evaluators
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OverlayScanResult {
    pub heavy_overlays: Vec<String>,
    pub moderate_overlays: Vec<String>,
    pub severity: AdvisorSeverity,
    pub can_throttle: bool,
}

impl Default for AdvisorSeverity {
    fn default() -> Self {
        AdvisorSeverity::Info
    }
}

fn normalize_exe_stem(name: &str) -> String {
    let trimmed = name.trim();
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    let lower = base.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// Classifies running process names into heavy frame-pacing overlays (flag `Warn` +
/// `"throttle_overlays"`) vs moderate/benign overlays (Discord / Steam Overlay / NVIDIA Overlay).
pub fn classify_running_overlays<I, S>(process_names: I) -> OverlayScanResult
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut heavy: Vec<String> = Vec::new();
    let mut moderate: Vec<String> = Vec::new();

    let push_unique = |list: &mut Vec<String>, label: &str| {
        if !list.iter().any(|x| x == label) {
            list.push(label.to_string());
        }
    };

    for raw in process_names {
        let stem = normalize_exe_stem(raw.as_ref());
        match stem.as_str() {
            "overwolf" | "overwolfbrowser" => push_unique(&mut heavy, "Overwolf"),
            "wallpaper32" | "wallpaper64" => push_unique(&mut heavy, "Wallpaper Engine"),
            "gamebar" => push_unique(&mut heavy, "Xbox Game Bar"),
            "medal" => push_unique(&mut heavy, "Medal"),
            "nvidia overlay" | "nvidia share" => push_unique(&mut moderate, "NVIDIA Overlay"),
            "gameoverlayui" => push_unique(&mut moderate, "Steam Overlay"),
            "discord" => push_unique(&mut moderate, "Discord"),
            _ => {}
        }
    }

    let (severity, can_throttle) = if !heavy.is_empty() {
        (AdvisorSeverity::Warn, true)
    } else if !moderate.is_empty() {
        (AdvisorSeverity::Info, false)
    } else {
        (AdvisorSeverity::Ok, false)
    };

    OverlayScanResult {
        heavy_overlays: heavy,
        moderate_overlays: moderate,
        severity,
        can_throttle,
    }
}

/// Evaluates whether Windows Memory Compression should be flagged on >= 32 GB systems.
/// Returns `(severity, suggest_disable)`.
pub fn evaluate_memory_compression(
    total_ram_bytes: u64,
    mem_compression_active: bool,
) -> (AdvisorSeverity, bool) {
    if total_ram_bytes >= RAM_32GB_THRESHOLD_BYTES {
        if mem_compression_active {
            (AdvisorSeverity::Warn, true)
        } else {
            (AdvisorSeverity::Ok, false)
        }
    } else if mem_compression_active {
        (AdvisorSeverity::Ok, false)
    } else {
        (AdvisorSeverity::Info, false)
    }
}

// ---------------------------------------------------------------------------
// Demo Mode Report Builder (bilingual RU / EN)
// ---------------------------------------------------------------------------

pub fn build_demo_fps_advisor_report(lang: AppLanguage) -> FpsAdvisorReport {
    let findings = match lang {
        AppLanguage::En => vec![
            AdvisorFinding {
                id: "display_hz".to_string(),
                category: "Display".to_string(),
                title: "Monitor Refresh Rate".to_string(),
                value_text: "60 Hz / 165 Hz max (2560×1440)".to_string(),
                detail: "Primary display is running at 60 Hz while supporting 165 Hz at native resolution. Click to switch to 165 Hz immediately.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "fix_hz".to_string(),
                action_label: "Set 165 Hz".to_string(),
            },
            AdvisorFinding {
                id: "ram_xmp_channel".to_string(),
                category: "Memory / BIOS".to_string(),
                title: "RAM Speed (XMP/EXPO) & Channels".to_string(),
                value_text: "32 GB DDR5-6000 · Dual-Channel (2×16 GB)".to_string(),
                detail: "XMP/EXPO profile is active and modules run in Dual-Channel mode.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "pcie_link".to_string(),
                category: "GPU / PCIe".to_string(),
                title: "GPU PCIe Bus Link".to_string(),
                value_text: "PCIe x16 (Max Gen 4 · idle Gen 1 ASPM)".to_string(),
                detail: "NVIDIA GeForce RTX 4080 SUPER uses full x16 lane width. Lower Gen at desktop idle is normal PCIe ASPM power saving.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "rebar_sam".to_string(),
                category: "GPU / BIOS".to_string(),
                title: "Resizable BAR / AMD SAM".to_string(),
                value_text: "Enabled (16.0 GB BAR)".to_string(),
                detail: "Large PCIe BAR aperture is active, allowing direct CPU access to full GPU VRAM.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "heavy_overlays".to_string(),
                category: "Overlays".to_string(),
                title: "Frame-Pacing Overlays".to_string(),
                value_text: "Detected: Overwolf, Wallpaper Engine".to_string(),
                detail: "Heavy overlays hook DirectX/Vulkan presentation and can degrade 1% Low FPS. Throttle them to EcoQoS background priority.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "throttle_overlays".to_string(),
                action_label: "Throttle Overlays".to_string(),
            },
            AdvisorFinding {
                id: "shader_cache".to_string(),
                category: "GPU / Cache".to_string(),
                title: "GPU Shader Cache".to_string(),
                value_text: "NVIDIA DXCache · 1.2 GB (184 files)".to_string(),
                detail: "Shader cache is active and healthy, minimizing in-game shader compilation stutters.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "memory_compression".to_string(),
                category: "Memory / OS".to_string(),
                title: "Windows Memory Compression".to_string(),
                value_text: "Active on 32 GB RAM".to_string(),
                detail: "With 32+ GB of RAM, kernel page compression adds CPU overhead without preventing paging. Recommended to disable.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "toggle_mem_comp".to_string(),
                action_label: "Disable Compression".to_string(),
            },
        ],
        AppLanguage::Ru => vec![
            AdvisorFinding {
                id: "display_hz".to_string(),
                category: "Дисплей".to_string(),
                title: "Частота обновления монитора".to_string(),
                value_text: "60 Гц / макс. 165 Гц (2560×1440)".to_string(),
                detail: "Основной монитор работает на 60 Гц при поддержке 165 Гц в нативном разрешении. Нажмите, чтобы сразу включить 165 Гц.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "fix_hz".to_string(),
                action_label: "Включить 165 Гц".to_string(),
            },
            AdvisorFinding {
                id: "ram_xmp_channel".to_string(),
                category: "Память / BIOS".to_string(),
                title: "Частота ОЗУ (XMP/EXPO) и каналы".to_string(),
                value_text: "32 ГБ DDR5-6000 · Двухканальный (2×16 ГБ)".to_string(),
                detail: "Профиль XMP/EXPO активен, модули работают в двухканальном режиме.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "pcie_link".to_string(),
                category: "GPU / PCIe".to_string(),
                title: "Шина PCIe видеокарты".to_string(),
                value_text: "PCIe x16 (макс. Gen 4 · простой Gen 1 ASPM)".to_string(),
                detail: "NVIDIA GeForce RTX 4080 SUPER использует все 16 линий PCIe. Снижение Gen на рабочем столе — штатное энергосбережение ASPM.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "rebar_sam".to_string(),
                category: "GPU / BIOS".to_string(),
                title: "Resizable BAR / AMD SAM".to_string(),
                value_text: "Включён (BAR 16.0 ГБ)".to_string(),
                detail: "Расширенное окно PCIe BAR активно — процессор обращается ко всей видеопамяти напрямую.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "heavy_overlays".to_string(),
                category: "Оверлеи".to_string(),
                title: "Тяжёлые оверлеи и перехват кадров".to_string(),
                value_text: "Найдены: Overwolf, Wallpaper Engine".to_string(),
                detail: "Тяжёлые оверлеи перехватывают DirectX/Vulkan и ухудшают 1% Low FPS. Переведите их в фоновый EcoQoS.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "throttle_overlays".to_string(),
                action_label: "Приглушить оверлеи".to_string(),
            },
            AdvisorFinding {
                id: "shader_cache".to_string(),
                category: "GPU / Кэш".to_string(),
                title: "Шейдерный кэш видеокарты".to_string(),
                value_text: "NVIDIA DXCache · 1.2 ГБ (184 файла)".to_string(),
                detail: "Шейдерный кэш активен и заполнен — фризы компиляции шейдеров в играх сведены к минимуму.".to_string(),
                severity: AdvisorSeverity::Ok,
                action_id: String::new(),
                action_label: String::new(),
            },
            AdvisorFinding {
                id: "memory_compression".to_string(),
                category: "Память / ОС".to_string(),
                title: "Сжатие памяти Windows".to_string(),
                value_text: "Активно при 32 ГБ ОЗУ".to_string(),
                detail: "При 32+ ГБ ОЗУ сжатие страниц ядром тратит ресурсы CPU без практической пользы. Рекомендуется отключить.".to_string(),
                severity: AdvisorSeverity::Warn,
                action_id: "toggle_mem_comp".to_string(),
                action_label: "Откл. сжатие ОЗУ".to_string(),
            },
        ],
    };

    FpsAdvisorReport::from_findings(findings, lang)
}

// ---------------------------------------------------------------------------
// Native Windows FFI Implementation
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win_native {
    use super::*;
    use crate::backend::registry_tweaks::GpuVendorKind;
    use crate::backend::win_hw;
    use std::ffi::c_void;
    use std::path::PathBuf;

    const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const REG_SZ: u32 = 1;
    const REG_BINARY: u32 = 3;
    const REG_DWORD: u32 = 4;
    const REG_QWORD: u32 = 11;

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    const DISPLAY_DEVICE_ACTIVE: u32 = 0x0000_0001;
    const DISPLAY_DEVICE_PRIMARY_DEVICE: u32 = 0x0000_0004;
    const DISPLAY_DEVICE_MIRRORING_DRIVER: u32 = 0x0000_0008;
    const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
    const DM_BITSPERPEL: u32 = 0x0004_0000;
    const DM_PELSWIDTH: u32 = 0x0008_0000;
    const DM_PELSHEIGHT: u32 = 0x0010_0000;
    const DM_DISPLAYFREQUENCY: u32 = 0x0040_0000;
    const CDS_UPDATEREGISTRY: u32 = 0x0000_0001;
    const CDS_TEST: u32 = 0x0000_0002;
    const DISP_CHANGE_SUCCESSFUL: i32 = 0;

    const RSMB_SIGNATURE: u32 = 0x5253_4D42; // 'RSMB'

    const DIGCF_PRESENT: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;
    const CR_SUCCESS: u32 = 0;
    const ALLOC_LOG_CONF: u32 = 0x0000_0002;
    const RES_TYPE_MEM: u32 = 0x0000_0001;
    const RES_TYPE_MEM_LARGE: u32 = 0x0000_0007;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lpModuleName: *const u8) -> *mut c_void;
        fn LoadLibraryExW(
            lpLibFileName: *const u16,
            hFile: *mut c_void,
            dwFlags: u32,
        ) -> *mut c_void;
        fn FreeLibrary(hLibModule: *mut c_void) -> i32;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
        ) -> i32;
        fn RegQueryValueExW(
            hKey: usize,
            lpValueName: *const u16,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        fn RegCloseKey(hKey: usize) -> i32;
    }

    struct ScopedDll {
        handle: *mut c_void,
        owned: bool,
    }

    impl ScopedDll {
        unsafe fn load_system32(ansi_name: &[u8], wide_name: &str) -> Option<Self> {
            let existing = GetModuleHandleA(ansi_name.as_ptr());
            if !existing.is_null() {
                return Some(Self {
                    handle: existing,
                    owned: false,
                });
            }
            let w = to_wide(wide_name);
            let loaded = LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if loaded.is_null() {
                None
            } else {
                Some(Self {
                    handle: loaded,
                    owned: true,
                })
            }
        }

        unsafe fn proc(&self, symbol: &[u8]) -> *mut c_void {
            GetProcAddress(self.handle, symbol.as_ptr())
        }
    }

    impl Drop for ScopedDll {
        fn drop(&mut self) {
            if self.owned && !self.handle.is_null() {
                unsafe {
                    let _ = FreeLibrary(self.handle);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_slice_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    fn read_hklm_raw(subkey: &str, value_name: &str) -> Option<(u32, Vec<u8>)> {
        let sub_w = to_wide(subkey);
        let val_w = to_wide(value_name);
        let mut hkey: usize = 0;
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                sub_w.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut hkey,
            )
        };
        if rc != 0 {
            return None;
        }
        let mut reg_type = 0u32;
        let mut size = 0u32;
        let rc1 = unsafe {
            RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if rc1 != 0 || size == 0 || size > 65536 {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let mut actual = size;
        let rc2 = unsafe {
            RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                buf.as_mut_ptr(),
                &mut actual,
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if rc2 != 0 {
            return None;
        }
        buf.truncate(actual as usize);
        Some((reg_type, buf))
    }

    fn read_hklm_u64_or_binary(subkey: &str, value_name: &str) -> Option<u64> {
        let (rtype, buf) = read_hklm_raw(subkey, value_name)?;
        match rtype {
            REG_QWORD if buf.len() >= 8 => Some(u64::from_le_bytes([
                buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
            ])),
            REG_DWORD if buf.len() >= 4 => {
                Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64)
            }
            REG_BINARY if buf.len() >= 8 => Some(u64::from_le_bytes([
                buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
            ])),
            REG_BINARY if buf.len() >= 4 => {
                Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64)
            }
            _ => None,
        }
    }

    // -----------------------------------------------------------------------
    // User32 Display Structures & Dynamic Loaders
    // -----------------------------------------------------------------------

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct DisplayDeviceW {
        pub cb: u32,
        pub device_name: [u16; 32],
        pub device_string: [u16; 128],
        pub state_flags: u32,
        pub device_id: [u16; 128],
        pub device_key: [u16; 128],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct DevModeW {
        pub dm_device_name: [u16; 32],
        pub dm_spec_version: u16,
        pub dm_driver_version: u16,
        pub dm_size: u16,
        pub dm_driver_extra: u16,
        pub dm_fields: u32,
        pub dm_position_x: i32,
        pub dm_position_y: i32,
        pub dm_display_orientation: u32,
        pub dm_display_fixed_output: u32,
        pub dm_color: i16,
        pub dm_duplex: i16,
        pub dm_y_resolution: i16,
        pub dm_tt_option: i16,
        pub dm_collate: i16,
        pub dm_form_name: [u16; 32],
        pub dm_log_pixels: u16,
        pub dm_bits_per_pel: u32,
        pub dm_pels_width: u32,
        pub dm_pels_height: u32,
        pub dm_display_flags: u32,
        pub dm_display_frequency: u32,
        pub dm_icm_method: u32,
        pub dm_icm_intent: u32,
        pub dm_media_type: u32,
        pub dm_dither_type: u32,
        pub dm_reserved1: u32,
        pub dm_reserved2: u32,
        pub dm_panning_width: u32,
        pub dm_panning_height: u32,
    }

    type EnumDisplayDevicesWFn =
        unsafe extern "system" fn(*const u16, u32, *mut DisplayDeviceW, u32) -> i32;
    type EnumDisplaySettingsExWFn =
        unsafe extern "system" fn(*const u16, u32, *mut DevModeW, u32) -> i32;
    type ChangeDisplaySettingsExWFn =
        unsafe extern "system" fn(*const u16, *mut DevModeW, isize, u32, *mut c_void) -> i32;

    #[derive(Clone)]
    struct ProbedDisplay {
        device_name_w: Vec<u16>,
        device_label: String,
        is_primary: bool,
        width: u32,
        height: u32,
        bpp: u32,
        current_hz: u32,
        max_hz: u32,
        best_mode: DevModeW,
    }

    fn probe_active_displays() -> Vec<ProbedDisplay> {
        let mut out = Vec::new();
        unsafe {
            let Some(user32) = ScopedDll::load_system32(b"user32.dll\0", "user32.dll") else {
                return out;
            };
            let p_enum_dev = user32.proc(b"EnumDisplayDevicesW\0");
            let p_enum_set = user32.proc(b"EnumDisplaySettingsExW\0");
            if p_enum_dev.is_null() || p_enum_set.is_null() {
                return out;
            }
            let enum_devices: EnumDisplayDevicesWFn = std::mem::transmute(p_enum_dev);
            let enum_settings: EnumDisplaySettingsExWFn = std::mem::transmute(p_enum_set);

            for dev_idx in 0u32..32 {
                let mut dd: DisplayDeviceW = std::mem::zeroed();
                dd.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
                if enum_devices(std::ptr::null(), dev_idx, &mut dd, 0) == 0 {
                    break;
                }
                if (dd.state_flags & DISPLAY_DEVICE_ACTIVE) == 0
                    || (dd.state_flags & DISPLAY_DEVICE_MIRRORING_DRIVER) != 0
                {
                    continue;
                }
                let dev_name = wide_slice_to_string(&dd.device_name);
                if dev_name.is_empty() {
                    continue;
                }
                let dev_name_w = to_wide(&dev_name);

                let mut cur_mode: DevModeW = std::mem::zeroed();
                cur_mode.dm_size = std::mem::size_of::<DevModeW>() as u16;
                if enum_settings(dev_name_w.as_ptr(), ENUM_CURRENT_SETTINGS, &mut cur_mode, 0) == 0
                {
                    continue;
                }
                if cur_mode.dm_pels_width == 0 || cur_mode.dm_pels_height == 0 {
                    continue;
                }

                // Resolve friendly monitor name if available
                let mut mon_dd: DisplayDeviceW = std::mem::zeroed();
                mon_dd.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
                let friendly = if enum_devices(dev_name_w.as_ptr(), 0, &mut mon_dd, 0) != 0 {
                    let s = wide_slice_to_string(&mon_dd.device_string);
                    if s.is_empty() {
                        dev_name.clone()
                    } else {
                        s
                    }
                } else {
                    dev_name.clone()
                };

                let mut max_hz = cur_mode.dm_display_frequency;
                let mut best_mode = cur_mode;

                for mode_idx in 0u32..4096 {
                    let mut cand: DevModeW = std::mem::zeroed();
                    cand.dm_size = std::mem::size_of::<DevModeW>() as u16;
                    if enum_settings(dev_name_w.as_ptr(), mode_idx, &mut cand, 0) == 0 {
                        break;
                    }
                    if cand.dm_pels_width == cur_mode.dm_pels_width
                        && cand.dm_pels_height == cur_mode.dm_pels_height
                        && cand.dm_bits_per_pel == cur_mode.dm_bits_per_pel
                        && cand.dm_display_frequency > 1
                        && cand.dm_display_frequency > max_hz
                    {
                        max_hz = cand.dm_display_frequency;
                        best_mode = cand;
                    }
                }

                out.push(ProbedDisplay {
                    device_name_w: dev_name_w,
                    device_label: friendly,
                    is_primary: (dd.state_flags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0,
                    width: cur_mode.dm_pels_width,
                    height: cur_mode.dm_pels_height,
                    bpp: cur_mode.dm_bits_per_pel,
                    current_hz: cur_mode.dm_display_frequency,
                    max_hz,
                    best_mode,
                });
            }
        }
        out
    }

    fn select_target_display(displays: &[ProbedDisplay]) -> Option<&ProbedDisplay> {
        // Prefer any primary display needing a Hz fix, else any display needing a Hz fix,
        // else the primary display, else the first active display.
        displays
            .iter()
            .find(|d| d.is_primary && evaluate_refresh_rate(d.current_hz, d.max_hz).1)
            .or_else(|| {
                displays
                    .iter()
                    .find(|d| evaluate_refresh_rate(d.current_hz, d.max_hz).1)
            })
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .or_else(|| displays.first())
    }

    fn build_display_hz_finding(lang: AppLanguage) -> AdvisorFinding {
        let displays = probe_active_displays();
        let Some(target) = select_target_display(&displays) else {
            return AdvisorFinding {
                id: "display_hz".to_string(),
                category: match lang {
                    AppLanguage::En => "Display".to_string(),
                    AppLanguage::Ru => "Дисплей".to_string(),
                },
                title: match lang {
                    AppLanguage::En => "Monitor Refresh Rate".to_string(),
                    AppLanguage::Ru => "Частота обновления монитора".to_string(),
                },
                value_text: match lang {
                    AppLanguage::En => "Unavailable".to_string(),
                    AppLanguage::Ru => "Не определено".to_string(),
                },
                detail: match lang {
                    AppLanguage::En => "Could not query active desktop display modes via User32.".to_string(),
                    AppLanguage::Ru => "Не удалось получить режимы активного дисплея через User32.".to_string(),
                },
                severity: AdvisorSeverity::Info,
                action_id: String::new(),
                action_label: String::new(),
            };
        };

        let (severity, needs_fix) = evaluate_refresh_rate(target.current_hz, target.max_hz);
        let res_str = format!("{}×{}", target.width, target.height);

        let (value_text, detail, action_id, action_label) = if needs_fix {
            match lang {
                AppLanguage::En => (
                    format!(
                        "{} Hz / {} Hz max ({})",
                        target.current_hz, target.max_hz, res_str
                    ),
                    format!(
                        "{} is running at {} Hz while supporting {} Hz at {} ({}-bit). Click to apply {} Hz immediately.",
                        target.device_label, target.current_hz, target.max_hz, res_str, target.bpp, target.max_hz
                    ),
                    "fix_hz".to_string(),
                    format!("Set {} Hz", target.max_hz),
                ),
                AppLanguage::Ru => (
                    format!(
                        "{} Гц / макс. {} Гц ({})",
                        target.current_hz, target.max_hz, res_str
                    ),
                    format!(
                        "{} работает на {} Гц при поддержке {} Гц в разрешении {} ({} бит). Нажмите, чтобы сразу включить {} Гц.",
                        target.device_label, target.current_hz, target.max_hz, res_str, target.bpp, target.max_hz
                    ),
                    "fix_hz".to_string(),
                    format!("Включить {} Гц", target.max_hz),
                ),
            }
        } else {
            match lang {
                AppLanguage::En => (
                    format!("{} Hz ({} · max {} Hz)", target.current_hz, res_str, target.max_hz),
                    format!(
                        "{} is already running at its optimal native refresh rate.",
                        target.device_label
                    ),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    format!("{} Гц ({} · макс. {} Гц)", target.current_hz, res_str, target.max_hz),
                    format!(
                        "{} уже работает на максимальной нативной частоте обновления.",
                        target.device_label
                    ),
                    String::new(),
                    String::new(),
                ),
            }
        };

        AdvisorFinding {
            id: "display_hz".to_string(),
            category: match lang {
                AppLanguage::En => "Display".to_string(),
                AppLanguage::Ru => "Дисплей".to_string(),
            },
            title: match lang {
                AppLanguage::En => "Monitor Refresh Rate".to_string(),
                AppLanguage::Ru => "Частота обновления монитора".to_string(),
            },
            value_text,
            detail,
            severity,
            action_id,
            action_label,
        }
    }

    pub fn fix_primary_display_max_hz_native(lang: AppLanguage) -> ActionResult {
        let displays = probe_active_displays();
        let Some(target) = select_target_display(&displays) else {
            let msg = match lang {
                AppLanguage::En => "No active desktop display found to adjust refresh rate.".to_string(),
                AppLanguage::Ru => "Не найден активный дисплей для настройки герцовки.".to_string(),
            };
            return ActionResult {
                success: false,
                message: msg.clone(),
                log_entries: vec![("error".to_string(), msg)],
            };
        };

        if target.max_hz <= target.current_hz {
            let msg = match lang {
                AppLanguage::En => format!(
                    "Display is already running at maximum refresh rate ({} Hz, {}×{}).",
                    target.current_hz, target.width, target.height
                ),
                AppLanguage::Ru => format!(
                    "Монитор уже работает на максимальной частоте ({} Гц, {}×{}).",
                    target.current_hz, target.width, target.height
                ),
            };
            return ActionResult {
                success: true,
                message: msg.clone(),
                log_entries: vec![("info".to_string(), msg)],
            };
        }

        unsafe {
            let Some(user32) = ScopedDll::load_system32(b"user32.dll\0", "user32.dll") else {
                let msg = match lang {
                    AppLanguage::En => "Failed to load user32.dll for ChangeDisplaySettingsExW.".to_string(),
                    AppLanguage::Ru => "Не удалось загрузить user32.dll для ChangeDisplaySettingsExW.".to_string(),
                };
                return ActionResult {
                    success: false,
                    message: msg.clone(),
                    log_entries: vec![("error".to_string(), msg)],
                };
            };
            let p_change = user32.proc(b"ChangeDisplaySettingsExW\0");
            if p_change.is_null() {
                let msg = match lang {
                    AppLanguage::En => "ChangeDisplaySettingsExW entry point was not found.".to_string(),
                    AppLanguage::Ru => "Функция ChangeDisplaySettingsExW не найдена.".to_string(),
                };
                return ActionResult {
                    success: false,
                    message: msg.clone(),
                    log_entries: vec![("error".to_string(), msg)],
                };
            }
            let change_settings: ChangeDisplaySettingsExWFn = std::mem::transmute(p_change);

            let mut best = target.best_mode;
            best.dm_size = std::mem::size_of::<DevModeW>() as u16;
            best.dm_fields |=
                DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;

            let test_rc = change_settings(
                target.device_name_w.as_ptr(),
                &mut best,
                0,
                CDS_TEST,
                std::ptr::null_mut(),
            );
            if test_rc != DISP_CHANGE_SUCCESSFUL {
                let msg = match lang {
                    AppLanguage::En => format!(
                        "Display driver rejected {} Hz mode test (code {}).",
                        best.dm_display_frequency, test_rc
                    ),
                    AppLanguage::Ru => format!(
                        "Драйвер дисплея отклонил проверку режима {} Гц (код {}).",
                        best.dm_display_frequency, test_rc
                    ),
                };
                return ActionResult {
                    success: false,
                    message: msg.clone(),
                    log_entries: vec![("warn".to_string(), msg)],
                };
            }

            let apply_rc = change_settings(
                target.device_name_w.as_ptr(),
                &mut best,
                0,
                CDS_UPDATEREGISTRY,
                std::ptr::null_mut(),
            );
            if apply_rc == DISP_CHANGE_SUCCESSFUL {
                let msg = match lang {
                    AppLanguage::En => format!(
                        "Monitor refresh rate upgraded: {} Hz -> {} Hz ({}×{}).",
                        target.current_hz, best.dm_display_frequency, best.dm_pels_width, best.dm_pels_height
                    ),
                    AppLanguage::Ru => format!(
                        "Частота монитора повышена: {} Гц -> {} Гц ({}×{}).",
                        target.current_hz, best.dm_display_frequency, best.dm_pels_width, best.dm_pels_height
                    ),
                };
                ActionResult {
                    success: true,
                    message: msg.clone(),
                    log_entries: vec![("success".to_string(), msg)],
                }
            } else {
                let msg = match lang {
                    AppLanguage::En => format!(
                        "ChangeDisplaySettingsExW failed to apply {} Hz (code {}).",
                        best.dm_display_frequency, apply_rc
                    ),
                    AppLanguage::Ru => format!(
                        "ChangeDisplaySettingsExW не смог применить {} Гц (код {}).",
                        best.dm_display_frequency, apply_rc
                    ),
                };
                ActionResult {
                    success: false,
                    message: msg.clone(),
                    log_entries: vec![("error".to_string(), msg)],
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Check 2: Raw SMBIOS Type 17 Probe
    // -----------------------------------------------------------------------

    type GetSystemFirmwareTableFn = unsafe extern "system" fn(u32, u32, *mut u8, u32) -> u32;

    fn read_raw_smbios_table() -> Option<Vec<u8>> {
        unsafe {
            let k32 = ScopedDll::load_system32(b"kernel32.dll\0", "kernel32.dll")?;
            let p_fn = k32.proc(b"GetSystemFirmwareTable\0");
            if p_fn.is_null() {
                return None;
            }
            let get_table: GetSystemFirmwareTableFn = std::mem::transmute(p_fn);
            let needed = get_table(RSMB_SIGNATURE, 0, std::ptr::null_mut(), 0);
            if needed < 8 || needed > 4 * 1024 * 1024 {
                return None;
            }
            let mut buf = vec![0u8; needed as usize];
            let written = get_table(RSMB_SIGNATURE, 0, buf.as_mut_ptr(), needed);
            if written < 8 || written > needed {
                return None;
            }
            buf.truncate(written as usize);
            Some(buf)
        }
    }

    fn build_smbios_ram_finding(lang: AppLanguage) -> AdvisorFinding {
        let raw = read_raw_smbios_table();
        let summary = raw
            .as_deref()
            .map(parse_smbios_memory_devices)
            .unwrap_or_default();

        if summary.populated_count == 0 {
            return AdvisorFinding {
                id: "ram_xmp_channel".to_string(),
                category: match lang {
                    AppLanguage::En => "Memory / BIOS".to_string(),
                    AppLanguage::Ru => "Память / BIOS".to_string(),
                },
                title: match lang {
                    AppLanguage::En => "RAM Speed (XMP/EXPO) & Channels".to_string(),
                    AppLanguage::Ru => "Частота ОЗУ (XMP/EXPO) и каналы".to_string(),
                },
                value_text: match lang {
                    AppLanguage::En => "SMBIOS Type 17 unavailable".to_string(),
                    AppLanguage::Ru => "SMBIOS Type 17 недоступен".to_string(),
                },
                detail: match lang {
                    AppLanguage::En => "Firmware did not expose SMBIOS memory stick descriptors (common in VMs).".to_string(),
                    AppLanguage::Ru => "Прошивка не отдала таблицу SMBIOS Type 17 (часто встречается в ВМ).".to_string(),
                },
                severity: AdvisorSeverity::Info,
                action_id: String::new(),
                action_label: String::new(),
            };
        }

        let total_gb = (summary.total_mb as f64 / 1024.0).round() as u64;
        let speed_part = if summary.effective_speed_mts > 0 {
            format!("{}-{}", summary.memory_type_label, summary.effective_speed_mts)
        } else {
            summary.memory_type_label.clone()
        };
        let channel_label = match (summary.channel_count, lang) {
            (0 | 1, AppLanguage::En) => "Single-Channel",
            (0 | 1, AppLanguage::Ru) => "Одноканальный",
            (2 | 3, AppLanguage::En) => "Dual-Channel",
            (2 | 3, AppLanguage::Ru) => "Двухканальный",
            (_, AppLanguage::En) => "Quad-Channel",
            (_, AppLanguage::Ru) => "Четырёхканальный",
        };

        let value_text = match lang {
            AppLanguage::En => format!(
                "{total_gb} GB {speed_part} · {channel_label} ({} stick{})",
                summary.populated_count,
                if summary.populated_count == 1 { "" } else { "s" }
            ),
            AppLanguage::Ru => format!(
                "{total_gb} ГБ {speed_part} · {channel_label} ({} шт.)",
                summary.populated_count
            ),
        };

        let severity = if summary.is_single_channel || summary.jedec_stock_warning {
            AdvisorSeverity::Warn
        } else {
            AdvisorSeverity::Ok
        };

        let detail = match (summary.is_single_channel, summary.jedec_stock_warning, lang) {
            (true, true, AppLanguage::En) => format!(
                "Single-Channel memory AND stock JEDEC speed ({} MT/s — XMP/EXPO/DOCP likely disabled). Both halve memory bandwidth and hurt 1% Low FPS; enable XMP/EXPO in BIOS and populate 2 matching channels.",
                summary.effective_speed_mts
            ),
            (true, true, AppLanguage::Ru) => format!(
                "Одноканальный режим И базовая частота JEDEC ({} MT/s — XMP/EXPO/DOCP вероятно выключен). Это сильно режет 1% Low FPS: включите XMP/EXPO в BIOS и используйте 2 канала.",
                summary.effective_speed_mts
            ),
            (true, false, AppLanguage::En) => "RAM is running in Single-Channel mode, cutting memory bandwidth in half and reducing 1% Low FPS. Install a matched second stick in slots A2+B2.".to_string(),
            (true, false, AppLanguage::Ru) => "Оперативная память работает в одноканальном режиме (Single-Channel), что снижает 1% Low FPS. Установите вторую планку в парные слоты A2+B2.".to_string(),
            (false, true, AppLanguage::En) => {
                let profile = if summary.memory_type_code == 0x22 {
                    "XMP/EXPO"
                } else {
                    "XMP/DOCP"
                };
                format!(
                    "Memory runs at stock JEDEC {} MT/s ({profile} likely disabled). Enable {profile} in BIOS for higher FPS and smoother frame times.",
                    summary.effective_speed_mts
                )
            }
            (false, true, AppLanguage::Ru) => {
                let profile = if summary.memory_type_code == 0x22 {
                    "XMP/EXPO"
                } else {
                    "XMP/DOCP"
                };
                format!(
                    "Память работает на базовой частоте JEDEC {} MT/s ({profile} вероятно выключен). Включите {profile} в BIOS для роста FPS и 1% Low.",
                    summary.effective_speed_mts
                )
            }
            (false, false, AppLanguage::En) => {
                "Multi-channel memory with active high-frequency profile detected.".to_string()
            }
            (false, false, AppLanguage::Ru) => {
                "Многоканальный режим и повышенная частота ОЗУ активны — узких мест нет.".to_string()
            }
        };

        AdvisorFinding {
            id: "ram_xmp_channel".to_string(),
            category: match lang {
                AppLanguage::En => "Memory / BIOS".to_string(),
                AppLanguage::Ru => "Память / BIOS".to_string(),
            },
            title: match lang {
                AppLanguage::En => "RAM Speed (XMP/EXPO) & Channels".to_string(),
                AppLanguage::Ru => "Частота ОЗУ (XMP/EXPO) и каналы".to_string(),
            },
            value_text,
            detail,
            severity,
            action_id: String::new(),
            action_label: String::new(),
        }
    }

    // -----------------------------------------------------------------------
    // Check 3: SetupAPI PCIe Link Width/Gen + CfgMgr32 ReBAR / SAM Probe
    // -----------------------------------------------------------------------

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct Guid {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct DevPropKey {
        pub fmtid: Guid,
        pub pid: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct SpDevinfoData {
        pub cb_size: u32,
        pub class_guid: Guid,
        pub dev_inst: u32,
        pub reserved: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MemDesHeader {
        pub md_count: u32,
        pub md_type: u32,
        pub md_alloc_base: u64,
        pub md_alloc_end: u64,
        pub md_flags: u32,
        pub md_reserved: u32,
    }

    const GUID_DEVCLASS_DISPLAY: Guid = Guid {
        data1: 0x4d36_e968,
        data2: 0xe325,
        data3: 0x11ce,
        data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
    };

    const FMTID_DEVICE: Guid = Guid {
        data1: 0xa45c_254e,
        data2: 0xdf1c,
        data3: 0x4efd,
        data4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    };

    const FMTID_PCI_DEVICE: Guid = Guid {
        data1: 0x3ab2_2e31,
        data2: 0x8264,
        data3: 0x4b4e,
        data4: [0x9a, 0xf5, 0xa8, 0xd2, 0xd8, 0xe3, 0x3e, 0x62],
    };

    const DEVPKEY_DEVICE_DESC: DevPropKey = DevPropKey {
        fmtid: FMTID_DEVICE,
        pid: 2,
    };
    const DEVPKEY_DEVICE_HARDWARE_IDS: DevPropKey = DevPropKey {
        fmtid: FMTID_DEVICE,
        pid: 3,
    };
    const DEVPKEY_DEVICE_DRIVER: DevPropKey = DevPropKey {
        fmtid: FMTID_DEVICE,
        pid: 11,
    };
    const DEVPKEY_DEVICE_FRIENDLY_NAME: DevPropKey = DevPropKey {
        fmtid: FMTID_DEVICE,
        pid: 14,
    };
    const DEVPKEY_PCI_CURRENT_LINK_SPEED: DevPropKey = DevPropKey {
        fmtid: FMTID_PCI_DEVICE,
        pid: 9,
    };
    const DEVPKEY_PCI_CURRENT_LINK_WIDTH: DevPropKey = DevPropKey {
        fmtid: FMTID_PCI_DEVICE,
        pid: 10,
    };
    const DEVPKEY_PCI_MAX_LINK_SPEED: DevPropKey = DevPropKey {
        fmtid: FMTID_PCI_DEVICE,
        pid: 11,
    };
    const DEVPKEY_PCI_MAX_LINK_WIDTH: DevPropKey = DevPropKey {
        fmtid: FMTID_PCI_DEVICE,
        pid: 12,
    };

    type SetupDiGetClassDevsWFn =
        unsafe extern "system" fn(*const Guid, *const u16, isize, u32) -> isize;
    type SetupDiEnumDeviceInfoFn =
        unsafe extern "system" fn(isize, u32, *mut SpDevinfoData) -> i32;
    type SetupDiGetDevicePropertyWFn = unsafe extern "system" fn(
        isize,
        *const SpDevinfoData,
        *const DevPropKey,
        *mut u32,
        *mut u8,
        u32,
        *mut u32,
        u32,
    ) -> i32;
    type SetupDiDestroyDeviceInfoListFn = unsafe extern "system" fn(isize) -> i32;

    type CmGetFirstLogConfFn = unsafe extern "system" fn(*mut usize, u32, u32) -> u32;
    type CmGetNextResDesFn =
        unsafe extern "system" fn(*mut usize, usize, u32, *mut u32, u32) -> u32;
    type CmGetResDesDataSizeFn = unsafe extern "system" fn(*mut u32, usize, u32) -> u32;
    type CmGetResDesDataFn = unsafe extern "system" fn(usize, *mut u8, u32, u32) -> u32;
    type CmFreeResDesHandleFn = unsafe extern "system" fn(usize) -> u32;
    type CmFreeLogConfHandleFn = unsafe extern "system" fn(usize) -> u32;

    struct ProbedGpu {
        name: String,
        vendor: GpuVendorKind,
        driver_key: String,
        current_link_width: Option<u32>,
        max_link_width: Option<u32>,
        current_link_speed: Option<u32>,
        max_link_speed: Option<u32>,
        vram_bytes: u64,
        max_bar_bytes: u64,
        score: i32,
    }

    unsafe fn query_devprop_u32(
        get_prop: SetupDiGetDevicePropertyWFn,
        h_dev_info: isize,
        dev_data: &SpDevinfoData,
        key: &DevPropKey,
    ) -> Option<u32> {
        let mut prop_type = 0u32;
        let mut buf = [0u8; 8];
        let mut req = 0u32;
        let ok = get_prop(
            h_dev_info,
            dev_data,
            key,
            &mut prop_type,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut req,
            0,
        );
        if ok == 0 {
            return None;
        }
        if req >= 4 {
            Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]))
        } else if req == 2 {
            Some(u16::from_le_bytes([buf[0], buf[1]]) as u32)
        } else if req == 1 {
            Some(buf[0] as u32)
        } else {
            None
        }
    }

    unsafe fn query_devprop_string(
        get_prop: SetupDiGetDevicePropertyWFn,
        h_dev_info: isize,
        dev_data: &SpDevinfoData,
        key: &DevPropKey,
    ) -> Option<String> {
        let mut prop_type = 0u32;
        let mut req = 0u32;
        let _ = get_prop(
            h_dev_info,
            dev_data,
            key,
            &mut prop_type,
            std::ptr::null_mut(),
            0,
            &mut req,
            0,
        );
        if req < 2 || req > 8192 {
            return None;
        }
        let mut buf = vec![0u16; (req as usize).div_ceil(2)];
        let ok = get_prop(
            h_dev_info,
            dev_data,
            key,
            &mut prop_type,
            buf.as_mut_ptr() as *mut u8,
            (buf.len() * 2) as u32,
            &mut req,
            0,
        );
        if ok == 0 {
            return None;
        }
        let s = wide_slice_to_string(&buf);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    unsafe fn query_max_gpu_bar_bytes(
        dev_inst: u32,
        cm_first: CmGetFirstLogConfFn,
        cm_next: CmGetNextResDesFn,
        cm_size: CmGetResDesDataSizeFn,
        cm_data: CmGetResDesDataFn,
        cm_free_rd: CmFreeResDesHandleFn,
        cm_free_lc: CmFreeLogConfHandleFn,
    ) -> u64 {
        let mut log_conf: usize = 0;
        if cm_first(&mut log_conf, dev_inst, ALLOC_LOG_CONF) != CR_SUCCESS || log_conf == 0 {
            return 0;
        }
        let mut max_aperture = 0u64;

        for res_type in [RES_TYPE_MEM, RES_TYPE_MEM_LARGE] {
            let mut cur_rd: usize = log_conf;
            let mut is_root = true;
            for _ in 0..128 {
                let mut next_rd: usize = 0;
                let mut out_type: u32 = 0;
                let cr = cm_next(&mut next_rd, cur_rd, res_type, &mut out_type, 0);
                if !is_root {
                    let _ = cm_free_rd(cur_rd);
                }
                if cr != CR_SUCCESS || next_rd == 0 {
                    break;
                }
                cur_rd = next_rd;
                is_root = false;

                let mut data_size = 0u32;
                if cm_size(&mut data_size, cur_rd, 0) == CR_SUCCESS
                    && (data_size as usize) >= std::mem::size_of::<MemDesHeader>()
                    && data_size <= 65536
                {
                    let mut raw = vec![0u8; data_size as usize];
                    if cm_data(cur_rd, raw.as_mut_ptr(), data_size, 0) == CR_SUCCESS {
                        let hdr = std::ptr::read_unaligned(raw.as_ptr() as *const MemDesHeader);
                        if hdr.md_alloc_end >= hdr.md_alloc_base
                            && (hdr.md_alloc_base != 0 || hdr.md_alloc_end != 0)
                        {
                            let len = hdr
                                .md_alloc_end
                                .saturating_sub(hdr.md_alloc_base)
                                .saturating_add(1);
                            if len > max_aperture {
                                max_aperture = len;
                            }
                        }
                    }
                }
            }
            if !is_root {
                let _ = cm_free_rd(cur_rd);
            }
        }

        let _ = cm_free_lc(log_conf);
        max_aperture
    }

    fn probe_primary_gpu() -> Option<ProbedGpu> {
        unsafe {
            let setupapi = ScopedDll::load_system32(b"setupapi.dll\0", "setupapi.dll")?;
            let p_get_devs = setupapi.proc(b"SetupDiGetClassDevsW\0");
            let p_enum = setupapi.proc(b"SetupDiEnumDeviceInfo\0");
            let p_prop = setupapi.proc(b"SetupDiGetDevicePropertyW\0");
            let p_destroy = setupapi.proc(b"SetupDiDestroyDeviceInfoList\0");
            if p_get_devs.is_null() || p_enum.is_null() || p_prop.is_null() || p_destroy.is_null() {
                return None;
            }
            let get_devs: SetupDiGetClassDevsWFn = std::mem::transmute(p_get_devs);
            let enum_info: SetupDiEnumDeviceInfoFn = std::mem::transmute(p_enum);
            let get_prop: SetupDiGetDevicePropertyWFn = std::mem::transmute(p_prop);
            let destroy_list: SetupDiDestroyDeviceInfoListFn = std::mem::transmute(p_destroy);

            let cfgmgr = ScopedDll::load_system32(b"cfgmgr32.dll\0", "cfgmgr32.dll");
            let cm_fns = cfgmgr.as_ref().and_then(|dll| {
                let f1 = dll.proc(b"CM_Get_First_Log_Conf\0");
                let f2 = dll.proc(b"CM_Get_Next_Res_Des\0");
                let f3 = dll.proc(b"CM_Get_Res_Des_Data_Size\0");
                let f4 = dll.proc(b"CM_Get_Res_Des_Data\0");
                let f5 = dll.proc(b"CM_Free_Res_Des_Handle\0");
                let f6 = dll.proc(b"CM_Free_Log_Conf_Handle\0");
                if f1.is_null()
                    || f2.is_null()
                    || f3.is_null()
                    || f4.is_null()
                    || f5.is_null()
                    || f6.is_null()
                {
                    None
                } else {
                    Some((
                        std::mem::transmute::<*mut c_void, CmGetFirstLogConfFn>(f1),
                        std::mem::transmute::<*mut c_void, CmGetNextResDesFn>(f2),
                        std::mem::transmute::<*mut c_void, CmGetResDesDataSizeFn>(f3),
                        std::mem::transmute::<*mut c_void, CmGetResDesDataFn>(f4),
                        std::mem::transmute::<*mut c_void, CmFreeResDesHandleFn>(f5),
                        std::mem::transmute::<*mut c_void, CmFreeLogConfHandleFn>(f6),
                    ))
                }
            });

            let h_dev_info = get_devs(&GUID_DEVCLASS_DISPLAY, std::ptr::null(), 0, DIGCF_PRESENT);
            if h_dev_info == 0 || h_dev_info == INVALID_HANDLE_VALUE {
                return None;
            }

            let mut best: Option<ProbedGpu> = None;
            for idx in 0u32..32 {
                let mut dev_data: SpDevinfoData = std::mem::zeroed();
                dev_data.cb_size = std::mem::size_of::<SpDevinfoData>() as u32;
                if enum_info(h_dev_info, idx, &mut dev_data) == 0 {
                    break;
                }

                let name = query_devprop_string(get_prop, h_dev_info, &dev_data, &DEVPKEY_DEVICE_FRIENDLY_NAME)
                    .or_else(|| query_devprop_string(get_prop, h_dev_info, &dev_data, &DEVPKEY_DEVICE_DESC))
                    .unwrap_or_default();
                let lower = name.to_ascii_lowercase();
                if lower.is_empty()
                    || lower.contains("basic display")
                    || lower.contains("virtual")
                    || lower.contains("remote")
                    || lower.contains("parsec")
                    || lower.contains("indirect")
                    || lower.contains("mirror")
                {
                    continue;
                }

                let hw_id = query_devprop_string(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_DEVICE_HARDWARE_IDS,
                )
                .unwrap_or_default()
                .to_ascii_uppercase();

                let vendor = if hw_id.contains("VEN_10DE") {
                    GpuVendorKind::Nvidia
                } else if hw_id.contains("VEN_1002") {
                    GpuVendorKind::Amd
                } else if hw_id.contains("VEN_8086") {
                    GpuVendorKind::Intel
                } else {
                    GpuVendorKind::from_label(&name)
                };

                let driver_key = query_devprop_string(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_DEVICE_DRIVER,
                )
                .unwrap_or_default();

                let vram_bytes = if !driver_key.is_empty() {
                    let class_sub = format!(
                        r"SYSTEM\CurrentControlSet\Control\Class\{}",
                        driver_key
                    );
                    read_hklm_u64_or_binary(&class_sub, "HardwareInformation.qwMemorySize")
                        .or_else(|| read_hklm_u64_or_binary(&class_sub, "HardwareInformation.MemorySize"))
                        .unwrap_or(0)
                } else {
                    0
                };

                let current_link_width = query_devprop_u32(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_PCI_CURRENT_LINK_WIDTH,
                );
                let max_link_width = query_devprop_u32(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_PCI_MAX_LINK_WIDTH,
                );
                let current_link_speed = query_devprop_u32(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_PCI_CURRENT_LINK_SPEED,
                );
                let max_link_speed = query_devprop_u32(
                    get_prop,
                    h_dev_info,
                    &dev_data,
                    &DEVPKEY_PCI_MAX_LINK_SPEED,
                );

                let max_bar_bytes = if let Some((f1, f2, f3, f4, f5, f6)) = cm_fns {
                    query_max_gpu_bar_bytes(dev_data.dev_inst, f1, f2, f3, f4, f5, f6)
                } else {
                    0
                };

                let is_igpu = lower == "amd radeon(tm) graphics"
                    || lower == "amd radeon graphics"
                    || lower.contains("uhd graphics")
                    || lower.contains("hd graphics")
                    || lower.contains("iris");

                let mut score = 0i32;
                if !is_igpu {
                    score += 50;
                }
                if max_link_width.unwrap_or(0) >= 8 {
                    score += 30;
                } else if max_link_width.is_some() {
                    score += 10;
                }
                if vram_bytes >= 4 * 1024 * 1024 * 1024 {
                    score += 25;
                } else if vram_bytes >= 2 * 1024 * 1024 * 1024 {
                    score += 10;
                }
                if matches!(vendor, GpuVendorKind::Nvidia | GpuVendorKind::Amd) {
                    score += 10;
                }

                let cand = ProbedGpu {
                    name,
                    vendor,
                    driver_key,
                    current_link_width,
                    max_link_width,
                    current_link_speed,
                    max_link_speed,
                    vram_bytes,
                    max_bar_bytes,
                    score,
                };
                if best.as_ref().map(|b| cand.score > b.score).unwrap_or(true) {
                    best = Some(cand);
                }
            }

            let _ = destroy_list(h_dev_info);
            best
        }
    }

    fn format_bytes_gib_or_mib(bytes: u64, lang: AppLanguage) -> String {
        const GIB: u64 = 1024 * 1024 * 1024;
        const MIB: u64 = 1024 * 1024;
        if bytes >= GIB {
            let gb = bytes as f64 / GIB as f64;
            match lang {
                AppLanguage::En => format!("{gb:.1} GB"),
                AppLanguage::Ru => format!("{gb:.1} ГБ"),
            }
        } else {
            let mb = bytes / MIB;
            match lang {
                AppLanguage::En => format!("{mb} MB"),
                AppLanguage::Ru => format!("{mb} МБ"),
            }
        }
    }

    fn build_pcie_and_rebar_findings(
        gpu: Option<&ProbedGpu>,
        lang: AppLanguage,
    ) -> (AdvisorFinding, AdvisorFinding) {
        let Some(g) = gpu else {
            let pcie = AdvisorFinding {
                id: "pcie_link".to_string(),
                category: "GPU / PCIe".to_string(),
                title: match lang {
                    AppLanguage::En => "GPU PCIe Bus Link".to_string(),
                    AppLanguage::Ru => "Шина PCIe видеокарты".to_string(),
                },
                value_text: match lang {
                    AppLanguage::En => "Not detected".to_string(),
                    AppLanguage::Ru => "Не обнаружено".to_string(),
                },
                detail: match lang {
                    AppLanguage::En => "No discrete PCIe GPU device was exposed by SetupAPI.".to_string(),
                    AppLanguage::Ru => "SetupAPI не обнаружил дискретный PCIe видеоадаптер.".to_string(),
                },
                severity: AdvisorSeverity::Info,
                action_id: String::new(),
                action_label: String::new(),
            };
            let rebar = AdvisorFinding {
                id: "rebar_sam".to_string(),
                category: "GPU / BIOS".to_string(),
                title: "Resizable BAR / AMD SAM".to_string(),
                value_text: match lang {
                    AppLanguage::En => "Unavailable".to_string(),
                    AppLanguage::Ru => "Не определено".to_string(),
                },
                detail: match lang {
                    AppLanguage::En => "Could not query GPU PCIe BAR memory aperture.".to_string(),
                    AppLanguage::Ru => "Не удалось прочитать окно памяти PCIe BAR видеокарты.".to_string(),
                },
                severity: AdvisorSeverity::Info,
                action_id: String::new(),
                action_label: String::new(),
            };
            return (pcie, rebar);
        };

        let verdict = evaluate_pcie_link(
            g.current_link_width,
            g.max_link_width,
            g.current_link_speed,
            g.max_link_speed,
        );

        let pcie_value = match (
            g.current_link_width,
            g.max_link_width,
            g.current_link_speed,
            g.max_link_speed,
        ) {
            (Some(cw), Some(mw), Some(cs), Some(ms)) => {
                if cw < mw {
                    match lang {
                        AppLanguage::En => format!("PCIe x{cw} / x{mw} max (Gen {cs} / Gen {ms})"),
                        AppLanguage::Ru => format!("PCIe x{cw} из x{mw} (Gen {cs} / макс. Gen {ms})"),
                    }
                } else if cs < ms {
                    match lang {
                        AppLanguage::En => format!("PCIe x{cw} (Max Gen {ms} · idle Gen {cs} ASPM)"),
                        AppLanguage::Ru => format!("PCIe x{cw} (макс. Gen {ms} · простой Gen {cs} ASPM)"),
                    }
                } else {
                    format!("PCIe Gen {ms} x{cw}")
                }
            }
            (Some(cw), Some(mw), _, _) => format!("PCIe x{cw} / x{mw}"),
            (_, _, Some(cs), Some(ms)) => format!("PCIe Gen {cs} / Gen {ms}"),
            _ => match lang {
                AppLanguage::En => "Integrated / Non-PCIe Link".to_string(),
                AppLanguage::Ru => "Встроенный / не-PCIe контроллер".to_string(),
            },
        };

        let pcie_detail = if verdict.width_degraded {
            let cw = g.current_link_width.unwrap_or(0);
            let mw = g.max_link_width.unwrap_or(0);
            match lang {
                AppLanguage::En => format!(
                    "{} is running at x{cw} instead of x{mw}. Check the top PCIe x16 slot, M.2 lane sharing, or reseat the GPU.",
                    g.name
                ),
                AppLanguage::Ru => format!(
                    "{} работает в режиме x{cw} вместо x{mw}. Проверьте верхний слот PCIe x16, разделение линий с M.2 или контакты карты.",
                    g.name
                ),
            }
        } else if verdict.gen_low_max {
            let ms = g.max_link_speed.unwrap_or(0);
            match lang {
                AppLanguage::En => format!(
                    "{} reports maximum PCIe Gen {ms}, which can bottleneck texture streaming and 1% Low FPS.",
                    g.name
                ),
                AppLanguage::Ru => format!(
                    "{} ограничена максимум PCIe Gen {ms}, что может снижать скорость подгрузки текстур и 1% Low FPS.",
                    g.name
                ),
            }
        } else if verdict.severity == AdvisorSeverity::Ok {
            if verdict.idle_aspm_downclocked {
                match lang {
                    AppLanguage::En => format!(
                        "{} uses full PCIe lane width. Lower Gen speed on desktop is normal ASPM power saving.",
                        g.name
                    ),
                    AppLanguage::Ru => format!(
                        "{} использует полную ширину линий PCIe. Снижение Gen на рабочем столе — нормальное энергосбережение ASPM.",
                        g.name
                    ),
                }
            } else {
                match lang {
                    AppLanguage::En => format!("{} is running at full PCIe link width and speed.", g.name),
                    AppLanguage::Ru => format!("{} работает на полной ширине и скорости шины PCIe.", g.name),
                }
            }
        } else {
            match lang {
                AppLanguage::En => format!("{} does not report discrete PCIe link width properties.", g.name),
                AppLanguage::Ru => format!("{} не отдаёт свойства дискретной шины PCIe.", g.name),
            }
        };

        let pcie_finding = AdvisorFinding {
            id: "pcie_link".to_string(),
            category: "GPU / PCIe".to_string(),
            title: match lang {
                AppLanguage::En => "GPU PCIe Bus Link".to_string(),
                AppLanguage::Ru => "Шина PCIe видеокарты".to_string(),
            },
            value_text: pcie_value,
            detail: pcie_detail,
            severity: verdict.severity,
            action_id: String::new(),
            action_label: String::new(),
        };

        let (rebar_sev, rebar_enabled) = evaluate_rebar_status(g.vram_bytes, g.max_bar_bytes);
        let bar_str = format_bytes_gib_or_mib(g.max_bar_bytes, lang);
        let vram_str = format_bytes_gib_or_mib(g.vram_bytes, lang);

        let (rebar_value, rebar_detail) = if rebar_enabled {
            match lang {
                AppLanguage::En => (
                    format!("Enabled ({bar_str} BAR)"),
                    format!(
                        "{} has an expanded PCIe BAR aperture, enabling direct CPU-to-VRAM access.",
                        g.name
                    ),
                ),
                AppLanguage::Ru => (
                    format!("Включён (BAR {bar_str})"),
                    format!(
                        "Для {} активно расширенное окно PCIe BAR — процессор работает с видеопамятью напрямую.",
                        g.name
                    ),
                ),
            }
        } else if rebar_sev == AdvisorSeverity::Warn {
            match lang {
                AppLanguage::En => (
                    format!("Disabled ({bar_str} BAR / {vram_str} VRAM)"),
                    "Legacy 256 MB BAR window detected on a modern GPU. Enable Above 4G Decoding and Resizable BAR (SAM) in BIOS for free FPS gains in DX12/Vulkan games.".to_string(),
                ),
                AppLanguage::Ru => (
                    format!("Выключен (BAR {bar_str} / VRAM {vram_str})"),
                    "Обнаружено устаревшее окно BAR 256 МБ на современной видеокарте. Включите Above 4G Decoding и Resizable BAR (SAM) в BIOS для прироста FPS в DX12/Vulkan.".to_string(),
                ),
            }
        } else if g.max_bar_bytes > 0 {
            match lang {
                AppLanguage::En => (
                    format!("Standard ({bar_str} BAR)"),
                    format!("{} uses standard PCIe BAR allocation.", g.name),
                ),
                AppLanguage::Ru => (
                    format!("Стандартный (BAR {bar_str})"),
                    format!("{} использует стандартное окно PCIe BAR.", g.name),
                ),
            }
        } else {
            match lang {
                AppLanguage::En => (
                    "Not exposed".to_string(),
                    "BAR memory range was not reported by CfgMgr32 for this graphics adapter.".to_string(),
                ),
                AppLanguage::Ru => (
                    "Не определено".to_string(),
                    "CfgMgr32 не вернул диапазон памяти PCIe BAR для этого адаптера.".to_string(),
                ),
            }
        };

        let rebar_finding = AdvisorFinding {
            id: "rebar_sam".to_string(),
            category: "GPU / BIOS".to_string(),
            title: "Resizable BAR / AMD SAM".to_string(),
            value_text: rebar_value,
            detail: rebar_detail,
            severity: rebar_sev,
            action_id: String::new(),
            action_label: String::new(),
        };

        (pcie_finding, rebar_finding)
    }

    // -----------------------------------------------------------------------
    // Check 4: Heavy Overlays, GPU Shader Cache & 32 GB Memory Compression
    // -----------------------------------------------------------------------

    fn build_overlays_finding(proc_names: &[String], lang: AppLanguage) -> AdvisorFinding {
        let scan = classify_running_overlays(proc_names);

        let (value_text, detail, action_id, action_label) = if !scan.heavy_overlays.is_empty() {
            let joined = scan.heavy_overlays.join(", ");
            let extra = if scan.moderate_overlays.is_empty() {
                String::new()
            } else {
                match lang {
                    AppLanguage::En => format!(" Also running: {}.", scan.moderate_overlays.join(", ")),
                    AppLanguage::Ru => format!(" Также активны: {}.", scan.moderate_overlays.join(", ")),
                }
            };
            match lang {
                AppLanguage::En => (
                    format!("Active: {joined}"),
                    format!(
                        "Heavy overlays hook DirectX/Vulkan presentation and degrade 1% Low FPS.{extra} Throttle them to EcoQoS background mode."
                    ),
                    "throttle_overlays".to_string(),
                    "Throttle Overlays".to_string(),
                ),
                AppLanguage::Ru => (
                    format!("Активны: {joined}"),
                    format!(
                        "Тяжёлые оверлеи перехватывают DirectX/Vulkan и ухудшают 1% Low FPS.{extra} Переведите их в фоновый EcoQoS."
                    ),
                    "throttle_overlays".to_string(),
                    "Приглушить оверлеи".to_string(),
                ),
            }
        } else if !scan.moderate_overlays.is_empty() {
            let joined = scan.moderate_overlays.join(", ");
            match lang {
                AppLanguage::En => (
                    format!("Light hooks: {joined}"),
                    "No heavy overlays found. If you notice micro-stutters, try disabling in-game overlay toggles inside Discord/Steam/NVIDIA.".to_string(),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    format!("Лёгкие: {joined}"),
                    "Тяжёлых оверлеев не найдено. При микрофризах можно отключить внутриигровой оверлей в настройках Discord/Steam/NVIDIA.".to_string(),
                    String::new(),
                    String::new(),
                ),
            }
        } else {
            match lang {
                AppLanguage::En => (
                    "Clean · none detected".to_string(),
                    "No heavy frame-pacing overlay processes are currently running.".to_string(),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    "Чисто · не обнаружены".to_string(),
                    "Тяжёлые процессы-оверлеи, влияющие на стабильность кадров, не запущены.".to_string(),
                    String::new(),
                    String::new(),
                ),
            }
        };

        AdvisorFinding {
            id: "heavy_overlays".to_string(),
            category: match lang {
                AppLanguage::En => "Overlays".to_string(),
                AppLanguage::Ru => "Оверлеи".to_string(),
            },
            title: match lang {
                AppLanguage::En => "Frame-Pacing Overlays".to_string(),
                AppLanguage::Ru => "Тяжёлые оверлеи и перехват кадров".to_string(),
            },
            value_text,
            detail,
            severity: scan.severity,
            action_id,
            action_label,
        }
    }

    fn measure_dir_files(dir: &PathBuf) -> Option<(usize, u64)> {
        let entries = std::fs::read_dir(dir).ok()?;
        let mut count = 0usize;
        let mut bytes = 0u64;
        for entry in entries.flatten().take(2048) {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    count += 1;
                    bytes = bytes.saturating_add(meta.len());
                }
            }
        }
        Some((count, bytes))
    }

    fn build_shader_cache_finding(gpu: Option<&ProbedGpu>, lang: AppLanguage) -> AdvisorFinding {
        let vendor = gpu.map(|g| g.vendor).unwrap_or_else(|| {
            win_hw::detect_gpu_name()
                .map(|n| GpuVendorKind::from_label(&n))
                .unwrap_or(GpuVendorKind::Unknown)
        });

        let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let user_profile = std::env::var_os("USERPROFILE").map(PathBuf::from);

        let (value_text, detail, severity) = match vendor {
            GpuVendorKind::Nvidia => {
                let mut candidates = Vec::new();
                if let Some(ref lad) = local_app_data {
                    candidates.push(lad.join(r"NVIDIA\DXCache"));
                }
                if let Some(ref up) = user_profile {
                    candidates.push(up.join(r"AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache"));
                }
                let mut found: Option<(usize, u64)> = None;
                for dir in &candidates {
                    if let Some((cnt, sz)) = measure_dir_files(dir) {
                        if cnt > 0 || found.is_none() {
                            found = Some((cnt, sz));
                        }
                        if cnt > 0 {
                            break;
                        }
                    }
                }
                match found {
                    Some((cnt, sz)) if sz >= 3_800_000_000 => (
                        match lang {
                            AppLanguage::En => format!(
                                "NVIDIA DXCache · {} ({cnt} files, near 4 GB cap)",
                                format_bytes_gib_or_mib(sz, lang)
                            ),
                            AppLanguage::Ru => format!(
                                "NVIDIA DXCache · {} ({cnt} файлов, близко к лимиту 4 ГБ)",
                                format_bytes_gib_or_mib(sz, lang)
                            ),
                        },
                        match lang {
                            AppLanguage::En => "DXCache is close to the default 4 GB eviction limit. Raise Shader Cache Size to 10 GB or Unlimited to avoid re-compilation stutters.".to_string(),
                            AppLanguage::Ru => "DXCache приблизился к стандартному лимиту 4 ГБ. Увеличьте Shader Cache до 10 ГБ, чтобы шейдеры не компилировались повторно.".to_string(),
                        },
                        AdvisorSeverity::Warn,
                    ),
                    Some((cnt, sz)) if cnt > 0 => (
                        match lang {
                            AppLanguage::En => format!(
                                "NVIDIA DXCache · {} ({cnt} files)",
                                format_bytes_gib_or_mib(sz, lang)
                            ),
                            AppLanguage::Ru => format!(
                                "NVIDIA DXCache · {} ({cnt} файлов)",
                                format_bytes_gib_or_mib(sz, lang)
                            ),
                        },
                        match lang {
                            AppLanguage::En => "NVIDIA DirectX shader cache is populated and healthy.".to_string(),
                            AppLanguage::Ru => "Шейдерный кэш NVIDIA DXCache активен и работает штатно.".to_string(),
                        },
                        AdvisorSeverity::Ok,
                    ),
                    _ => (
                        match lang {
                            AppLanguage::En => "NVIDIA DXCache · empty".to_string(),
                            AppLanguage::Ru => "NVIDIA DXCache · пуст".to_string(),
                        },
                        match lang {
                            AppLanguage::En => "Shader cache directory is empty or newly cleared; first game launches will warm it up.".to_string(),
                            AppLanguage::Ru => "Папка шейдерного кэша пуста или недавно очищена — заполнится при первых запусках игр.".to_string(),
                        },
                        AdvisorSeverity::Info,
                    ),
                }
            }
            GpuVendorKind::Amd => {
                let mut amd_mode: Option<u8> = None;
                if let Some(g) = gpu {
                    if !g.driver_key.is_empty() {
                        let umd = format!(
                            r"SYSTEM\CurrentControlSet\Control\Class\{}\UMD",
                            g.driver_key
                        );
                        if let Some((rtype, buf)) = read_hklm_raw(&umd, "ShaderCache") {
                            if rtype == REG_BINARY && !buf.is_empty() {
                                amd_mode = Some(buf[0]);
                            } else if rtype == REG_SZ && buf.len() >= 2 {
                                let ch = u16::from_le_bytes([buf[0], buf[1]]) as u8;
                                amd_mode = Some(ch);
                            }
                        }
                    }
                }
                let cache_stats = local_app_data
                    .as_ref()
                    .and_then(|lad| measure_dir_files(&lad.join(r"AMD\DxCache")));
                let size_suffix = cache_stats
                    .filter(|(c, _)| *c > 0)
                    .map(|(c, sz)| format!(" · {} ({c})", format_bytes_gib_or_mib(sz, lang)))
                    .unwrap_or_default();

                match amd_mode {
                    Some(0x30) => (
                        match lang {
                            AppLanguage::En => format!("AMD ShaderCache: Disabled{size_suffix}"),
                            AppLanguage::Ru => format!("AMD ShaderCache: Отключён{size_suffix}"),
                        },
                        match lang {
                            AppLanguage::En => "AMD ShaderCache registry key is set to Off (0x30), causing shader compilation stutters. Gaming Mode sets it to Always On (0x32).".to_string(),
                            AppLanguage::Ru => "В реестре AMD ShaderCache отключён (0x30), что вызывает фризы компиляции шейдеров. Игровой режим включает Always On (0x32).".to_string(),
                        },
                        AdvisorSeverity::Warn,
                    ),
                    Some(0x32) => (
                        match lang {
                            AppLanguage::En => format!("AMD ShaderCache: Always On{size_suffix}"),
                            AppLanguage::Ru => format!("AMD ShaderCache: Всегда вкл.{size_suffix}"),
                        },
                        match lang {
                            AppLanguage::En => "AMD shader caching is forced On (0x32) for minimal shader stutters.".to_string(),
                            AppLanguage::Ru => "Шейдерный кэш AMD принудительно включён (0x32) для плавного фреймтайма.".to_string(),
                        },
                        AdvisorSeverity::Ok,
                    ),
                    Some(0x31) => (
                        match lang {
                            AppLanguage::En => format!("AMD ShaderCache: AMD Optimized{size_suffix}"),
                            AppLanguage::Ru => format!("AMD ShaderCache: Оптимизировано AMD{size_suffix}"),
                        },
                        match lang {
                            AppLanguage::En => "Default AMD Optimized shader cache policy is active.".to_string(),
                            AppLanguage::Ru => "Активна стандартная политика кэша AMD Optimized.".to_string(),
                        },
                        AdvisorSeverity::Ok,
                    ),
                    _ => (
                        match lang {
                            AppLanguage::En => format!("AMD DxCache{size_suffix}"),
                            AppLanguage::Ru => format!("AMD DxCache{size_suffix}"),
                        },
                        match lang {
                            AppLanguage::En => "Standard AMD shader cache driver policy.".to_string(),
                            AppLanguage::Ru => "Штатная политика шейдерного кэша драйвера AMD.".to_string(),
                        },
                        AdvisorSeverity::Info,
                    ),
                }
            }
            _ => {
                let d3d = local_app_data
                    .as_ref()
                    .and_then(|lad| measure_dir_files(&lad.join("D3DSCache")));
                match d3d {
                    Some((c, sz)) if c > 0 => (
                        format!("D3DSCache · {} ({c})", format_bytes_gib_or_mib(sz, lang)),
                        match lang {
                            AppLanguage::En => "Windows Direct3D shader cache is active.".to_string(),
                            AppLanguage::Ru => "Системный шейдерный кэш Direct3D активен.".to_string(),
                        },
                        AdvisorSeverity::Ok,
                    ),
                    _ => (
                        match lang {
                            AppLanguage::En => "Standard OS cache".to_string(),
                            AppLanguage::Ru => "Штатный кэш ОС".to_string(),
                        },
                        match lang {
                            AppLanguage::En => "No vendor-specific shader cache issues detected.".to_string(),
                            AppLanguage::Ru => "Проблем с шейдерным кэшем не обнаружено.".to_string(),
                        },
                        AdvisorSeverity::Info,
                    ),
                }
            }
        };

        AdvisorFinding {
            id: "shader_cache".to_string(),
            category: match lang {
                AppLanguage::En => "GPU / Cache".to_string(),
                AppLanguage::Ru => "GPU / Кэш".to_string(),
            },
            title: match lang {
                AppLanguage::En => "GPU Shader Cache".to_string(),
                AppLanguage::Ru => "Шейдерный кэш видеокарты".to_string(),
            },
            value_text,
            detail,
            severity,
            action_id: String::new(),
            action_label: String::new(),
        }
    }

    fn build_memory_compression_finding(proc_names: &[String], lang: AppLanguage) -> AdvisorFinding {
        let total_ram = win_hw::total_ram_bytes().unwrap_or(0);
        let total_gb = (total_ram as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u64;
        let mem_comp_active = proc_names.iter().any(|name| {
            let norm = normalize_exe_stem(name);
            norm == "memcompression" || norm == "memory compression"
        });

        let (severity, suggest_disable) = evaluate_memory_compression(total_ram, mem_comp_active);

        let (value_text, detail, action_id, action_label) = if suggest_disable {
            match lang {
                AppLanguage::En => (
                    format!("Active on {total_gb} GB RAM"),
                    "With 32+ GB RAM, Windows Memory Compression adds background CPU latency without helping free RAM. Recommended to disable.".to_string(),
                    "toggle_mem_comp".to_string(),
                    "Disable Compression".to_string(),
                ),
                AppLanguage::Ru => (
                    format!("Активно при {total_gb} ГБ ОЗУ"),
                    "При объёме 32+ ГБ ОЗУ сжатие страниц памяти создаёт лишнюю нагрузку на CPU и микрофризы. Рекомендуется отключить.".to_string(),
                    "toggle_mem_comp".to_string(),
                    "Откл. сжатие ОЗУ".to_string(),
                ),
            }
        } else if total_ram >= RAM_32GB_THRESHOLD_BYTES {
            match lang {
                AppLanguage::En => (
                    format!("Inactive on {total_gb} GB RAM"),
                    "Memory Compression is not active — optimal for 32+ GB gaming rigs.".to_string(),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    format!("Неактивно при {total_gb} ГБ ОЗУ"),
                    "Сжатие памяти неактивно — оптимально для систем с 32+ ГБ ОЗУ.".to_string(),
                    String::new(),
                    String::new(),
                ),
            }
        } else if mem_comp_active {
            match lang {
                AppLanguage::En => (
                    format!("Active on {total_gb} GB RAM (recommended)"),
                    "Keeping Memory Compression enabled on < 32 GB systems prevents pagefile stutters.".to_string(),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    format!("Активно при {total_gb} ГБ ОЗУ (норма)"),
                    "На системах с < 32 ГБ ОЗУ сжатие памяти полезно и снижает обращения к файлу подкачки.".to_string(),
                    String::new(),
                    String::new(),
                ),
            }
        } else {
            match lang {
                AppLanguage::En => (
                    format!("Inactive ({total_gb} GB RAM)"),
                    "Kernel Memory Compression store process is not currently running.".to_string(),
                    String::new(),
                    String::new(),
                ),
                AppLanguage::Ru => (
                    format!("Неактивно ({total_gb} ГБ ОЗУ)"),
                    "Процесс сжатия памяти ядра в данный момент не запущен.".to_string(),
                    String::new(),
                    String::new(),
                ),
            }
        };

        AdvisorFinding {
            id: "memory_compression".to_string(),
            category: match lang {
                AppLanguage::En => "Memory / OS".to_string(),
                AppLanguage::Ru => "Память / ОС".to_string(),
            },
            title: match lang {
                AppLanguage::En => "Windows Memory Compression".to_string(),
                AppLanguage::Ru => "Сжатие памяти Windows".to_string(),
            },
            value_text,
            detail,
            severity,
            action_id,
            action_label,
        }
    }

    pub fn scan_fps_advisor_native(lang: AppLanguage) -> FpsAdvisorReport {
        let mut findings = Vec::with_capacity(7);

        // 1. Monitor Refresh Rate
        findings.push(build_display_hz_finding(lang));

        // 2. SMBIOS Type 17 RAM (XMP/EXPO + Channel count)
        findings.push(build_smbios_ram_finding(lang));

        // 3. GPU PCIe Link Width/Gen + Resizable BAR / SAM
        let gpu = probe_primary_gpu();
        let (pcie_finding, rebar_finding) = build_pcie_and_rebar_findings(gpu.as_ref(), lang);
        findings.push(pcie_finding);
        findings.push(rebar_finding);

        // 4. Heavy Overlays + Shader Cache + 32 GB Memory Compression
        let proc_names: Vec<String> = win_hw::enumerate_running_processes_raw()
            .into_iter()
            .map(|(_, name, _, _)| name)
            .collect();
        findings.push(build_overlays_finding(&proc_names, lang));
        findings.push(build_shader_cache_finding(gpu.as_ref(), lang));
        findings.push(build_memory_compression_finding(&proc_names, lang));

        FpsAdvisorReport::from_findings(findings, lang)
    }
}

#[cfg(target_os = "windows")]
pub fn scan_fps_advisor_native(lang: AppLanguage) -> FpsAdvisorReport {
    win_native::scan_fps_advisor_native(lang)
}

#[cfg(target_os = "windows")]
pub fn fix_primary_display_max_hz_native(lang: AppLanguage) -> ActionResult {
    win_native::fix_primary_display_max_hz_native(lang)
}

#[cfg(not(target_os = "windows"))]
pub fn scan_fps_advisor_native(lang: AppLanguage) -> FpsAdvisorReport {
    build_demo_fps_advisor_report(lang)
}

#[cfg(not(target_os = "windows"))]
pub fn fix_primary_display_max_hz_native(lang: AppLanguage) -> ActionResult {
    let msg = match lang {
        AppLanguage::En => "Display refresh rate control is only supported on Windows.".to_string(),
        AppLanguage::Ru => "Управление частотой обновления дисплея поддерживается только в Windows.".to_string(),
    };
    ActionResult {
        success: false,
        message: msg.clone(),
        log_entries: vec![("warn".to_string(), msg)],
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a synthetic `RawSMBIOSData` ('RSMB') buffer containing Type 17 Memory Device records.
    fn build_synthetic_rsmb(sticks: &[(u16, u8, u16, u16, &str, &str)]) -> Vec<u8> {
        let mut table: Vec<u8> = Vec::new();
        for (idx, &(size_mb, mem_type, speed, cfg_speed, dev_loc, bank_loc)) in
            sticks.iter().enumerate()
        {
            let formatted_len = 0x22usize;
            let mut rec = vec![0u8; formatted_len];
            rec[0] = 17; // Type 17 = Memory Device
            rec[1] = formatted_len as u8;
            let handle = (0x0010u16 + idx as u16).to_le_bytes();
            rec[2] = handle[0];
            rec[3] = handle[1];
            let sz = size_mb.to_le_bytes();
            rec[0x0C] = sz[0];
            rec[0x0D] = sz[1];
            rec[0x10] = 1; // Device Locator = string #1
            rec[0x11] = 2; // Bank Locator = string #2
            rec[0x12] = mem_type;
            let spd = speed.to_le_bytes();
            rec[0x15] = spd[0];
            rec[0x16] = spd[1];
            let cfg = cfg_speed.to_le_bytes();
            rec[0x20] = cfg[0];
            rec[0x21] = cfg[1];
            table.extend_from_slice(&rec);
            table.extend_from_slice(dev_loc.as_bytes());
            table.push(0);
            table.extend_from_slice(bank_loc.as_bytes());
            table.push(0);
            table.push(0); // double-NUL terminator
        }
        // Append Type 127 End-of-Table structure
        table.extend_from_slice(&[127, 4, 0xFE, 0xFF, 0, 0]);

        let mut rsmb = Vec::with_capacity(8 + table.len());
        rsmb.extend_from_slice(&[0, 3, 4, 0]); // Used20, Major=3, Minor=4, DmiRev
        rsmb.extend_from_slice(&(table.len() as u32).to_le_bytes());
        rsmb.extend_from_slice(&table);
        rsmb
    }

    #[test]
    fn test_smbios_type17_single_channel_ddr4_jedec_vs_dual_xmp_and_ddr5() {
        // 1x16GB DDR4-2133 JEDEC -> Single-Channel + JEDEC warning
        let single_jedec = build_synthetic_rsmb(&[
            (16384, 0x1A, 3200, 2133, "DIMM_A2", "BANK 0"),
            (0, 0x1A, 0, 0, "DIMM_B2", "BANK 2"), // empty slot ignored
        ]);
        let s1 = parse_smbios_memory_devices(&single_jedec);
        assert_eq!(s1.populated_count, 1);
        assert_eq!(s1.total_mb, 16384);
        assert!(s1.is_single_channel);
        assert_eq!(s1.memory_type_label, "DDR4");
        assert_eq!(s1.effective_speed_mts, 2133);
        assert!(s1.jedec_stock_warning);

        // 2x16GB DDR4-3200 Dual-Channel -> OK (no single-channel, no JEDEC warning)
        let dual_ddr4 = build_synthetic_rsmb(&[
            (16384, 0x1A, 3200, 3200, "DIMM_A2", "P0 CHANNEL A"),
            (16384, 0x1A, 3200, 3200, "DIMM_B2", "P0 CHANNEL B"),
        ]);
        let s2 = parse_smbios_memory_devices(&dual_ddr4);
        assert_eq!(s2.populated_count, 2);
        assert_eq!(s2.total_mb, 32768);
        assert!(!s2.is_single_channel);
        assert_eq!(s2.channel_count, 2);
        assert_eq!(s2.effective_speed_mts, 3200);
        assert!(!s2.jedec_stock_warning);

        // 2x16GB DDR5-4800 -> Dual-Channel OK, but JEDEC stock warning (EXPO/XMP disabled)
        let dual_ddr5_jedec = build_synthetic_rsmb(&[
            (16384, 0x22, 6000, 4800, "DIMM_A2", "CHANNEL A"),
            (16384, 0x22, 6000, 4800, "DIMM_B2", "CHANNEL B"),
        ]);
        let s3 = parse_smbios_memory_devices(&dual_ddr5_jedec);
        assert_eq!(s3.populated_count, 2);
        assert!(!s3.is_single_channel);
        assert_eq!(s3.memory_type_label, "DDR5");
        assert_eq!(s3.effective_speed_mts, 4800);
        assert!(s3.jedec_stock_warning);

        // 2x16GB DDR5-6000 -> Dual-Channel OK + EXPO/XMP active
        let dual_ddr5_expo = build_synthetic_rsmb(&[
            (16384, 0x22, 6000, 6000, "DIMM_A2", "CHANNEL A"),
            (16384, 0x22, 6000, 6000, "DIMM_B2", "CHANNEL B"),
        ]);
        let s4 = parse_smbios_memory_devices(&dual_ddr5_expo);
        assert!(!s4.is_single_channel);
        assert!(!s4.jedec_stock_warning);

        // Bounds safety on truncated/corrupt payloads
        assert_eq!(parse_smbios_memory_devices(&[]).populated_count, 0);
        assert_eq!(parse_smbios_memory_devices(&[0, 3, 4, 0, 99, 0, 0, 0, 17, 2]).populated_count, 0);
    }

    #[test]
    fn test_evaluate_refresh_rate_detects_60hz_reset() {
        assert_eq!(evaluate_refresh_rate(60, 144), (AdvisorSeverity::Warn, true));
        assert_eq!(evaluate_refresh_rate(60, 165), (AdvisorSeverity::Warn, true));
        assert_eq!(evaluate_refresh_rate(60, 240), (AdvisorSeverity::Warn, true));
        assert_eq!(evaluate_refresh_rate(144, 144), (AdvisorSeverity::Ok, false));
        assert_eq!(evaluate_refresh_rate(165, 165), (AdvisorSeverity::Ok, false));
        // 59/60 Hz on a 60 Hz office panel should not warn
        assert_eq!(evaluate_refresh_rate(59, 60), (AdvisorSeverity::Ok, false));
        assert_eq!(evaluate_refresh_rate(60, 75), (AdvisorSeverity::Ok, false));
        // 143 Hz reported on 144 Hz panel within 5 Hz tolerance -> OK
        assert_eq!(evaluate_refresh_rate(143, 144), (AdvisorSeverity::Ok, false));
        assert_eq!(evaluate_refresh_rate(0, 0), (AdvisorSeverity::Info, false));
    }

    #[test]
    fn test_pcie_width_degradation_vs_idle_aspm_and_rebar() {
        // Normal GPU at desktop idle: x16/x16, Gen 1 current vs Gen 4 max -> OK (no false warn!)
        let idle = evaluate_pcie_link(Some(16), Some(16), Some(1), Some(4));
        assert_eq!(idle.severity, AdvisorSeverity::Ok);
        assert!(!idle.width_degraded);
        assert!(idle.idle_aspm_downclocked);

        // Degraded lane width: x16 GPU running at x4 or x8 -> Warn!
        let degraded = evaluate_pcie_link(Some(4), Some(16), Some(4), Some(4));
        assert_eq!(degraded.severity, AdvisorSeverity::Warn);
        assert!(degraded.width_degraded);

        let degraded_x8 = evaluate_pcie_link(Some(8), Some(16), Some(3), Some(4));
        assert_eq!(degraded_x8.severity, AdvisorSeverity::Warn);
        assert!(degraded_x8.width_degraded);

        // ReBAR enabled (8 GB VRAM, 8 GB BAR) -> Ok
        let gib = 1024 * 1024 * 1024u64;
        let mib = 1024 * 1024u64;
        assert_eq!(evaluate_rebar_status(8 * gib, 8 * gib), (AdvisorSeverity::Ok, true));
        // ReBAR disabled (8 GB VRAM, 256 MB BAR) -> Warn
        assert_eq!(evaluate_rebar_status(8 * gib, 256 * mib), (AdvisorSeverity::Warn, false));
        // Legacy 4 GB card with 256 MB BAR -> Info (no Warn)
        assert_eq!(evaluate_rebar_status(4 * gib, 256 * mib), (AdvisorSeverity::Info, false));
    }

    #[test]
    fn test_overlay_classification_and_memory_compression_guard() {
        let clean = classify_running_overlays(["cs2.exe", "explorer.exe", "audiodg.exe"]);
        assert_eq!(clean.severity, AdvisorSeverity::Ok);
        assert!(!clean.can_throttle);
        assert!(clean.heavy_overlays.is_empty());

        let light = classify_running_overlays(["Discord.exe", "gameoverlayui.exe", "NVIDIA Overlay.exe"]);
        assert_eq!(light.severity, AdvisorSeverity::Info);
        assert!(!light.can_throttle);
        assert_eq!(light.moderate_overlays.len(), 3);

        let heavy = classify_running_overlays([
            "Overwolf.exe",
            "OverwolfBrowser.exe",
            "wallpaper64.exe",
            "GameBar.exe",
            "Medal.exe",
            "Discord",
        ]);
        assert_eq!(heavy.severity, AdvisorSeverity::Warn);
        assert!(heavy.can_throttle);
        assert_eq!(
            heavy.heavy_overlays,
            vec!["Overwolf", "Wallpaper Engine", "Xbox Game Bar", "Medal"]
        );
        assert_eq!(heavy.moderate_overlays, vec!["Discord"]);

        let gib = 1024 * 1024 * 1024u64;
        assert_eq!(evaluate_memory_compression(32 * gib, true), (AdvisorSeverity::Warn, true));
        assert_eq!(evaluate_memory_compression(32 * gib, false), (AdvisorSeverity::Ok, false));
        assert_eq!(evaluate_memory_compression(16 * gib, true), (AdvisorSeverity::Ok, false));
    }

    #[test]
    fn test_demo_report_and_win32_struct_sizes() {
        for lang in [AppLanguage::Ru, AppLanguage::En] {
            let demo = build_demo_fps_advisor_report(lang);
            assert!(demo.findings.len() >= 6);
            assert_eq!(demo.warn_count, 3);
            assert!(!demo.summary_badge.is_empty());
            assert!(demo.findings.iter().any(|f| f.action_id == "fix_hz"));
            assert!(demo.findings.iter().any(|f| f.action_id == "throttle_overlays"));
            assert!(demo.findings.iter().any(|f| f.action_id == "toggle_mem_comp"));
        }
        assert_eq!(AdvisorSeverity::Ok.as_str(), "ok");
        assert_eq!(AdvisorSeverity::Warn.as_str(), "warn");
        assert_eq!(AdvisorSeverity::Info.as_str(), "info");

        #[cfg(target_os = "windows")]
        {
            assert_eq!(std::mem::size_of::<win_native::DisplayDeviceW>(), 840);
            assert_eq!(std::mem::size_of::<win_native::DevModeW>(), 220);
            assert_eq!(std::mem::size_of::<win_native::MemDesHeader>(), 32);
            // Live read-only scan smoke check
            let live = scan_fps_advisor_native(AppLanguage::En);
            assert_eq!(live.findings.len(), 7);
            assert!(!live.summary_badge.is_empty());
        }
    }
}
