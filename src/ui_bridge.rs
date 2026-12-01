use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

static REBOOT_DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::backend::{
    self, AutostartStatus, InstalledServiceItem, LiveProcessesSnapshot, ServiceFeaturePack,
    ServicesLists, SystemStatus, TuningConfig, ALLOW_APP_EXIT, APP_VERSION,
    AUTO_PURGE_RAM_POLL_SECS, MODE_ACTION_BUSY, PENDING_RESTORE_TRIGGERED, START_IN_TRAY,
    TIMER_LOCKED,
};
use crate::dwm::{
    apply_dwm_dark_mode, apply_dwm_window_chrome_with_options,
    apply_window_icon_from_exe_resource,
};
use crate::themes::{
    all_themes, get_theme_by_id, RgbaColor, ThemeDefinition, ThemeId, ThemePreferences,
};
use crate::tray::{TrayCommand, TrayController, TrayStateSnapshot};

slint::slint! {
    #[edition = "1.19"]
    export {
        MainWindow,
        ThemeTokens,
        ThemeCardItem,
        ProcessRowItem,
        ServiceRowItem,
        FeaturePackItem,
        LogRowItem
    } from "../slint/main.slint";
}

pub fn rgba_to_slint_color(c: RgbaColor) -> slint::Color {
    let (r, g, b, a) = c.to_rgba_u8();
    slint::Color::from_argb_u8(a, r, g, b)
}

pub const fn theme_polarity_to_dwm_flag(theme: &ThemeDefinition) -> bool {
    theme.is_dark
}

pub fn build_theme_card_items(active_id: ThemeId) -> [ThemeCardItem; 8] {
    let themes = all_themes();
    std::array::from_fn(|idx| {
        let t = &themes[idx];
        ThemeCardItem {
            id: SharedString::from(t.id_str),
            name_ru: SharedString::from(t.name_ru),
            is_dark: t.is_dark,
            is_active: t.id == active_id,
            preview_bg: rgba_to_slint_color(t.preview_bg),
            preview_surface: rgba_to_slint_color(t.preview_surface),
            preview_elevated: rgba_to_slint_color(t.preview_elevated),
            preview_border: rgba_to_slint_color(t.preview_border),
            preview_accent: rgba_to_slint_color(t.preview_accent),
            preview_accent_text: rgba_to_slint_color(t.preview_accent_text),
            preview_text: rgba_to_slint_color(t.preview_text),
        }
    })
}

pub fn extract_window_hwnd(window: &MainWindow) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let win_handle = window.window().window_handle();
    let handle = HasWindowHandle::window_handle(&win_handle).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as isize),
        _ => None,
    }
}

pub fn detect_preferred_fonts_in(fonts_dir: &std::path::Path) -> (&'static str, &'static str) {
    let sans = if fonts_dir.join("SegUIVar.ttf").exists() {
        "Segoe UI Variable Text"
    } else {
        "Segoe UI"
    };

    let mono = if fonts_dir.join("CascadiaCode.ttf").exists() {
        "Cascadia Code"
    } else if fonts_dir.join("CascadiaMono.ttf").exists() {
        "Cascadia Mono"
    } else {
        "Consolas"
    };

    (sans, mono)
}

pub fn detect_preferred_fonts() -> (&'static str, &'static str) {
    #[cfg(target_os = "windows")]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .or_else(|| std::env::var_os("SystemRoot"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");

        detect_preferred_fonts_in(&fonts_dir)
    }
    #[cfg(not(target_os = "windows"))]
    {
        ("Segoe UI Variable Text", "Cascadia Code")
    }
}

pub fn apply_fonts_to_window(window: &MainWindow) {
    let (sans, mono) = detect_preferred_fonts();
    let tokens = window.global::<ThemeTokens>();
    tokens.set_font_sans(SharedString::from(sans));
    tokens.set_font_mono(SharedString::from(mono));
}

pub fn sync_window_dwm_theme(window: &MainWindow, is_dark: bool) {
    if let Some(hwnd) = extract_window_hwnd(window) {
        let _ = apply_dwm_dark_mode(hwnd, is_dark);
    }
}

pub fn sync_window_dwm_chrome_with_options(
    window: &MainWindow,
    theme: &ThemeDefinition,
    hud_mode: bool,
) {
    if let Some(hwnd) = extract_window_hwnd(window) {
        let _ = apply_window_icon_from_exe_resource(hwnd);
        let (_, dwm_border_active) = apply_dwm_window_chrome_with_options(
            hwnd,
            theme_polarity_to_dwm_flag(theme),
            (
                theme.border_subtle.r,
                theme.border_subtle.g,
                theme.border_subtle.b,
            ),
            hud_mode,
        );
        window.set_dwm_border_active(dwm_border_active);
    }
}

pub fn sync_window_dwm_chrome(window: &MainWindow, theme: &ThemeDefinition) {
    sync_window_dwm_chrome_with_options(window, theme, window.get_hud_mode() || window.get_mini_hud());
}

pub const fn should_poll_live_ram(
    window_visible: bool,
    is_minimized: bool,
    mini_hud: bool,
    active_tab: i32,
) -> bool {
    window_visible && !is_minimized && (mini_hud || active_tab == 0)
}

pub fn apply_ram_breakdown_to_window(window: &MainWindow, bd: &backend::RamBreakdown) {
    window.set_ram_in_use_ratio(bd.in_use_ratio);
    window.set_ram_standby_ratio(bd.standby_ratio);
    window.set_ram_in_use_label(SharedString::from(backend::format_gb_short_ru(bd.in_use_mb)));
    window.set_ram_standby_label(SharedString::from(backend::format_gb_short_ru(
        bd.standby_mb,
    )));
    window.set_ram_free_label(SharedString::from(backend::format_gb_short_ru(bd.free_mb)));
    window.set_ram_total_label(SharedString::from(backend::format_gb_short_ru(bd.total_mb)));
}

#[cfg(target_os = "windows")]
fn start_native_window_drag(window: &MainWindow) {
    if let Some(hwnd) = extract_window_hwnd(window) {
        #[link(name = "user32")]
        extern "system" {
            fn ReleaseCapture() -> i32;
            fn SendMessageW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> isize;
        }
        const WM_NCLBUTTONDOWN: u32 = 0x00A1;
        const HTCAPTION: usize = 2;
        unsafe {
            let _ = ReleaseCapture();
            let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn start_native_window_drag(_window: &MainWindow) {}

pub fn apply_theme_to_window(window: &MainWindow, theme_id: ThemeId) {
    let t = get_theme_by_id(theme_id);
    let tokens = window.global::<ThemeTokens>();

    tokens.set_active_theme_id(SharedString::from(t.id_str));
    tokens.set_active_theme_name(SharedString::from(t.name_ru));
    tokens.set_is_dark(t.is_dark);

    tokens.set_bg_app(rgba_to_slint_color(t.bg_app));
    tokens.set_bg_surface(rgba_to_slint_color(t.bg_surface));
    tokens.set_bg_elevated(rgba_to_slint_color(t.bg_elevated));
    tokens.set_bg_hover(rgba_to_slint_color(t.bg_hover));
    tokens.set_bg_active(rgba_to_slint_color(t.bg_active));
    tokens.set_bg_titlebar(rgba_to_slint_color(t.bg_titlebar));
    tokens.set_border_subtle(rgba_to_slint_color(t.border_subtle));
    tokens.set_border_strong(rgba_to_slint_color(t.border_strong));
    tokens.set_border_input(rgba_to_slint_color(t.border_input));
    tokens.set_text_primary(rgba_to_slint_color(t.text_primary));
    tokens.set_text_secondary(rgba_to_slint_color(t.text_secondary));
    tokens.set_text_muted(rgba_to_slint_color(t.text_muted));
    tokens.set_accent_solid(rgba_to_slint_color(t.accent_solid));
    tokens.set_accent_solid_hover(rgba_to_slint_color(t.accent_solid_hover));
    tokens.set_accent_solid_active(rgba_to_slint_color(t.accent_solid_active));
    tokens.set_accent_text(rgba_to_slint_color(t.accent_text));
    tokens.set_accent_card_tint(rgba_to_slint_color(t.accent_card_tint));
    tokens.set_accent_soft(rgba_to_slint_color(t.accent_soft));
    tokens.set_accent_border(rgba_to_slint_color(t.accent_border));
    tokens.set_status_active_text(rgba_to_slint_color(t.status_active_text));
    tokens.set_status_active_soft(rgba_to_slint_color(t.status_active_soft));
    tokens.set_status_active_border(rgba_to_slint_color(t.status_active_border));
    tokens.set_status_warn_text(rgba_to_slint_color(t.status_warn_text));
    tokens.set_status_warn_soft(rgba_to_slint_color(t.status_warn_soft));
    tokens.set_status_warn_border(rgba_to_slint_color(t.status_warn_border));
    tokens.set_status_danger_solid(rgba_to_slint_color(t.status_danger_solid));
    tokens.set_status_danger_solid_hover(rgba_to_slint_color(t.status_danger_solid_hover));
    tokens.set_status_danger_text(rgba_to_slint_color(t.status_danger_text));
    tokens.set_status_danger_soft(rgba_to_slint_color(t.status_danger_soft));
    tokens.set_status_danger_border(rgba_to_slint_color(t.status_danger_border));
    tokens.set_focus_ring(rgba_to_slint_color(t.focus_ring));
    tokens.set_switch_off_bg(rgba_to_slint_color(t.switch_off_bg));
    tokens.set_switch_off_border(rgba_to_slint_color(t.switch_off_border));
    tokens.set_switch_off_thumb(rgba_to_slint_color(t.switch_off_thumb));
    tokens.set_text_on_solid(rgba_to_slint_color(t.text_on_solid));
    tokens.set_close_hover_bg(rgba_to_slint_color(t.close_hover_bg));
    tokens.set_close_active_bg(rgba_to_slint_color(t.close_active_bg));
    tokens.set_backdrop_overlay(rgba_to_slint_color(t.backdrop_overlay));

    let sc = t.shadow_card.primary();
    tokens.set_shadow_card_offset_y(sc.offset_y);
    tokens.set_shadow_card_blur(sc.blur);
    tokens.set_shadow_card_color(rgba_to_slint_color(sc.color));

    let sch = t.shadow_card_hover.primary();
    tokens.set_shadow_card_hover_offset_y(sch.offset_y);
    tokens.set_shadow_card_hover_blur(sch.blur);
    tokens.set_shadow_card_hover_color(rgba_to_slint_color(sch.color));

    let sd = t.shadow_dialog.primary();
    tokens.set_shadow_dialog_offset_y(sd.offset_y);
    tokens.set_shadow_dialog_blur(sd.blur);
    tokens.set_shadow_dialog_color(rgba_to_slint_color(sd.color));

    tokens.set_scrollbar_thumb(rgba_to_slint_color(t.scrollbar_thumb));
    tokens.set_scrollbar_thumb_hover(rgba_to_slint_color(t.scrollbar_thumb_hover));

    if let Some(glow) = t.bg_app_glow {
        tokens.set_has_bg_app_glow(true);
        tokens.set_bg_app_glow_color(rgba_to_slint_color(glow.color));
        tokens.set_bg_app_glow_cx(glow.cx_pct / 100.0);
    } else {
        tokens.set_has_bg_app_glow(false);
        tokens.set_bg_app_glow_color(slint::Color::from_argb_u8(0, 0, 0, 0));
        tokens.set_bg_app_glow_cx(0.5);
    }

    if let Some(hl) = t.surface_top_highlight {
        tokens.set_has_surface_top_highlight(true);
        tokens.set_surface_top_highlight(rgba_to_slint_color(hl));
    } else {
        tokens.set_has_surface_top_highlight(false);
        tokens.set_surface_top_highlight(slint::Color::from_argb_u8(0, 0, 0, 0));
    }

    let cards = build_theme_card_items(theme_id);
    window.set_theme_card_0(cards[0].clone());
    window.set_theme_card_1(cards[1].clone());
    window.set_theme_card_2(cards[2].clone());
    window.set_theme_card_3(cards[3].clone());
    window.set_theme_card_4(cards[4].clone());
    window.set_theme_card_5(cards[5].clone());
    window.set_theme_card_6(cards[6].clone());
    window.set_theme_card_7(cards[7].clone());

    sync_window_dwm_chrome(window, t);
}

pub fn apply_ui_prefs_to_window(window: &MainWindow, prefs: &ThemePreferences) {
    window.global::<ThemeTokens>().set_hud_mode(prefs.hud_mode);
    window.set_hud_mode(prefs.hud_mode);
    apply_theme_to_window(window, prefs.theme);
}

fn now_hms_string() -> String {
    backend::format_local_hms()
}

struct UiAppState {
    runtime_root: PathBuf,
    theme_prefs: ThemePreferences,
    saved_full_size: Option<slint::PhysicalSize>,
    tuning: TuningConfig,
    latest_update_info: Option<backend::UpdateInfo>,
    processes_snap: Option<LiveProcessesSnapshot>,
    services_lists: Option<ServicesLists>,
    loading_processes: bool,
    loading_services: bool,
    toggling_autostart: bool,
    cleaning_ram: bool,
    process_filter: String,
    process_search: String,
    process_show_os_core: bool,
    service_filter: String,
    service_search: String,
    logs: Vec<LogRowItem>,
}

impl UiAppState {
    fn push_log(&mut self, window: &MainWindow, level: &str, message: impl Into<String>) {
        self.logs.push(LogRowItem {
            timestamp: SharedString::from(now_hms_string()),
            level: SharedString::from(level),
            message: SharedString::from(message.into()),
        });
        if self.logs.len() > 200 {
            let drain = self.logs.len() - 200;
            self.logs.drain(0..drain);
        }
        window.set_log_count(self.logs.len() as i32);
        window.set_logs(ModelRc::new(VecModel::from(self.logs.clone())));
    }
}

fn protection_label_ru(kind: Option<&str>) -> &'static str {
    match kind {
        Some("os_core") => "Ядро Windows",
        Some("self_app") => "Это приложение",
        Some("anticheat") => "Античит",
        Some("game_client") => "Игровой клиент",
        Some("network_bypass") => "Zapret / Сеть",
        _ => "Защищено",
    }
}

fn format_mem_ru(mb: f64, count: usize) -> String {
    let mem_part = if mb >= 1024.0 {
        format!("{:.1} ГБ", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{:.0} МБ", mb.round())
    } else {
        format!("{:.1} МБ", mb)
    };
    if count > 1 {
        format!("{} ×{}", mem_part, count)
    } else {
        mem_part
    }
}

fn refresh_processes_model(state: &mut UiAppState, window: &MainWindow) {
    let Some(ref snap) = state.processes_snap else {
        return;
    };

    let bl_set: std::collections::HashSet<String> = snap
        .blacklist_processes
        .iter()
        .map(|s| backend::strip_exe_suffix(s).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let prot_set: std::collections::HashSet<String> = snap
        .protected_startup_names
        .iter()
        .map(|s| backend::strip_exe_suffix(s).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let startup_set: std::collections::HashSet<String> = snap
        .startup_process_names
        .iter()
        .map(|s| backend::strip_exe_suffix(s).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    struct AggProc {
        key: String,
        name: String,
        display_name: String,
        is_running: bool,
        total_mb: f64,
        count: usize,
        is_protected: bool,
        prot_kind: Option<String>,
        disable_in_gaming: bool,
        in_startup: bool,
        summary_ru: String,
        can_disable_hint: String,
        safety_level: String,
    }

    let mut map: std::collections::HashMap<String, AggProc> = std::collections::HashMap::new();

    for p in &snap.processes {
        let clean = backend::strip_exe_suffix(&p.name).to_string();
        let key = clean.to_lowercase();
        if key.is_empty() {
            continue;
        }
        let is_prot = p.is_protected || p.protection_kind.is_some();
        let disable = !is_prot && bl_set.contains(&key) && !prot_set.contains(&key);
        let in_st = p.in_startup || startup_set.contains(&key);

        if let Some(existing) = map.get_mut(&key) {
            existing.total_mb += p.memory_mb;
            existing.count += 1;
            existing.is_protected = existing.is_protected || is_prot;
            existing.in_startup = existing.in_startup || in_st;
            existing.disable_in_gaming =
                !existing.is_protected && bl_set.contains(&key) && !prot_set.contains(&key);
        } else {
            map.insert(
                key.clone(),
                AggProc {
                    key,
                    name: clean.clone(),
                    display_name: if p.display_name.trim().is_empty() {
                        clean
                    } else {
                        p.display_name.clone()
                    },
                    is_running: true,
                    total_mb: p.memory_mb,
                    count: 1,
                    is_protected: is_prot,
                    prot_kind: p.protection_kind.clone(),
                    disable_in_gaming: disable,
                    in_startup: in_st,
                    summary_ru: p.summary_ru.clone(),
                    can_disable_hint: p.can_disable_hint.clone(),
                    safety_level: p.safety_level.clone(),
                },
            );
        }
    }

    for raw_rule in snap
        .blacklist_processes
        .iter()
        .chain(snap.protected_startup_names.iter())
    {
        let clean = backend::strip_exe_suffix(raw_rule).to_string();
        let key = clean.to_lowercase();
        if key.is_empty() || map.contains_key(&key) {
            continue;
        }
        let desc = snap.process_descriptions.get(&key);
        let prot_kind = desc.and_then(|d| d.protection_kind.clone());
        let is_prot = prot_kind.is_some();
        let disable = !is_prot && bl_set.contains(&key) && !prot_set.contains(&key);
        let in_st = startup_set.contains(&key);
        map.insert(
            key.clone(),
            AggProc {
                key,
                name: clean.clone(),
                display_name: desc
                    .map(|d| d.display_name_ru.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(clean),
                is_running: false,
                total_mb: 0.0,
                count: 0,
                is_protected: is_prot,
                prot_kind,
                disable_in_gaming: disable,
                in_startup: in_st,
                summary_ru: desc.map(|d| d.summary_ru.clone()).unwrap_or_default(),
                can_disable_hint: desc.map(|d| d.can_disable_ru.clone()).unwrap_or_default(),
                safety_level: desc
                    .map(|d| d.safety_level.clone())
                    .unwrap_or_else(|| "optional".to_string()),
            },
        );
    }

    let mut all_items: Vec<AggProc> = map.into_values().collect();
    all_items.sort_by(|a, b| {
        b.is_running
            .cmp(&a.is_running)
            .then_with(|| {
                b.total_mb
                    .partial_cmp(&a.total_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    let os_core_count = all_items
        .iter()
        .filter(|i| i.prot_kind.as_deref() == Some("os_core"))
        .count();
    let q = state.process_search.trim().to_lowercase();

    let scope: Vec<&AggProc> = all_items
        .iter()
        .filter(|i| {
            state.process_show_os_core || !q.is_empty() || i.prot_kind.as_deref() != Some("os_core")
        })
        .collect();

    let total_count = scope.len();
    let disabled_count = scope.iter().filter(|i| i.disable_in_gaming).count();
    let normal_count = total_count.saturating_sub(disabled_count);
    let running_count = scope.iter().filter(|i| i.is_running).count();

    let rows: Vec<ProcessRowItem> = scope
        .into_iter()
        .filter(|i| {
            if state.process_filter == "disable" && !i.disable_in_gaming {
                return false;
            }
            if state.process_filter == "normal" && i.disable_in_gaming {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            i.name.to_lowercase().contains(&q)
                || i.display_name.to_lowercase().contains(&q)
                || i.summary_ru.to_lowercase().contains(&q)
        })
        .map(|i| ProcessRowItem {
            key: SharedString::from(&i.key),
            name: SharedString::from(&i.name),
            display_name: SharedString::from(&i.display_name),
            is_running: i.is_running,
            memory_label: SharedString::from(format_mem_ru(i.total_mb, i.count)),
            is_protected: i.is_protected,
            protection_label: SharedString::from(protection_label_ru(i.prot_kind.as_deref())),
            disable_in_gaming: i.disable_in_gaming,
            in_startup: i.in_startup,
            summary_ru: SharedString::from(&i.summary_ru),
            can_disable_hint: SharedString::from(&i.can_disable_hint),
            safety_level: SharedString::from(&i.safety_level),
        })
        .collect();

    window.set_process_os_core_count(os_core_count as i32);
    window.set_process_total_count(total_count as i32);
    window.set_process_disabled_count(disabled_count as i32);
    window.set_process_normal_count(normal_count as i32);
    window.set_process_running_count(running_count as i32);
    window.set_disabled_processes_count(disabled_count as i32);
    window.set_process_items(ModelRc::new(VecModel::from(rows)));
}

fn short_pack_title(id: &str, fallback: &str) -> String {
    match id {
        "wifi" => "Wi-Fi".to_string(),
        "bluetooth" => "Bluetooth".to_string(),
        "faceit" => "FACEIT AC".to_string(),
        "camera" => "Камера".to_string(),
        "xbox" => "Xbox / Store".to_string(),
        "vpn" => "VPN / PPPoE".to_string(),
        "printer" => "Принтер".to_string(),
        _ => fallback.to_string(),
    }
}

fn service_status_label_ru(st: &str) -> &'static str {
    match st {
        "Running" => "Работает",
        "Stopped" => "Остановлена",
        "StartPending" => "Запуск…",
        "StopPending" => "Остановка…",
        "Paused" => "Пауза",
        _ => "",
    }
}

fn refresh_services_model(state: &mut UiAppState, window: &MainWindow) {
    let Some(ref lists) = state.services_lists else {
        return;
    };

    let all: &[InstalledServiceItem] = &lists.all_installed_services;
    let total_count = all.len();
    let disabled_count = all
        .iter()
        .filter(|s| !s.is_core_locked && s.disable_in_gaming)
        .count();
    let normal_count = total_count.saturating_sub(disabled_count);
    let running_count = all.iter().filter(|s| s.status == "Running").count();

    let wlan_disabled = all
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case("WlanSvc"))
        .map(|s| !s.is_core_locked && s.disable_in_gaming)
        .unwrap_or(false);
    window.set_show_wifi_warning(lists.wifi_active && wlan_disabled);

    let packs: Vec<FeaturePackItem> = lists
        .feature_packs
        .iter()
        .map(|p: &ServiceFeaturePack| FeaturePackItem {
            id: SharedString::from(&p.id),
            title: SharedString::from(&p.title),
            short_title: SharedString::from(short_pack_title(&p.id, &p.title)),
            description: SharedString::from(&p.description),
            keep_enabled_in_game: p.keep_enabled_in_game,
        })
        .collect();
    window.set_feature_packs(ModelRc::new(VecModel::from(packs)));

    let q = state.service_search.trim().to_lowercase();
    let rows: Vec<ServiceRowItem> = all
        .iter()
        .filter(|s| {
            let dis = !s.is_core_locked && s.disable_in_gaming;
            if state.service_filter == "disable" && !dis {
                return false;
            }
            if state.service_filter == "normal" && dis {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            s.name.to_lowercase().contains(&q)
                || s.display_name.to_lowercase().contains(&q)
                || s.summary_ru.to_lowercase().contains(&q)
        })
        .map(|s| ServiceRowItem {
            name: SharedString::from(&s.name),
            display_name: SharedString::from(&s.display_name),
            status_label: SharedString::from(service_status_label_ru(&s.status)),
            is_running: s.status == "Running",
            is_core_locked: s.is_core_locked,
            disable_in_gaming: !s.is_core_locked && s.disable_in_gaming,
            summary_ru: SharedString::from(&s.summary_ru),
            can_disable_hint: SharedString::from(&s.can_disable_hint),
            safety_level: SharedString::from(&s.safety_level),
        })
        .collect();

    window.set_service_total_count(total_count as i32);
    window.set_service_disabled_count(disabled_count as i32);
    window.set_service_normal_count(normal_count as i32);
    window.set_service_running_count(running_count as i32);
    window.set_disabled_services_count(if total_count > 0 {
        disabled_count as i32
    } else {
        lists.blacklist.len() as i32
    });
    window.set_service_items(ModelRc::new(VecModel::from(rows)));
}

fn apply_status_to_window(window: &MainWindow, status: &SystemStatus) {
    window.set_mode(SharedString::from(&status.mode));
    window.set_active_since(SharedString::from(
        status.active_since.as_deref().unwrap_or(""),
    ));
    window.set_cpu_name(SharedString::from(&status.hardware.cpu));
    window.set_gpu_name(SharedString::from(&status.hardware.gpu));
    window.set_ram_summary(SharedString::from(&status.hardware.ram));
    window.set_display_summary(SharedString::from(&status.hardware.display));
    window.set_dpc_latency(SharedString::from(&status.hardware.dpc_latency));
    window.set_mpo_status(SharedString::from(&status.hardware.mpo_status));
    let tr = status
        .hardware
        .timer_resolution
        .as_deref()
        .unwrap_or("1.000 мс (штатный)");
    window.set_timer_resolution(SharedString::from(tr));
    window.set_timer_locked(TIMER_LOCKED.load(Ordering::SeqCst) || tr.contains("зафиксировано"));
}

fn apply_tuning_to_window(window: &MainWindow, cfg: &TuningConfig) {
    window.set_auto_lock_timer_in_gaming(cfg.auto_lock_timer_in_gaming);
    window.set_auto_purge_ram_in_gaming(cfg.auto_purge_ram_in_gaming);
    window.set_auto_purge_ram_threshold_mb(cfg.auto_purge_ram_threshold_mb as i32);
}

fn apply_autostart_to_window(window: &MainWindow, st: &AutostartStatus) {
    window.set_autostart_enabled(st.enabled);
    window.set_autostart_start_in_tray(st.start_in_tray);
    window.set_autostart_path_mismatch(st.task_exists && !st.path_matches);
    window.set_autostart_warning(SharedString::from(st.warning.as_deref().unwrap_or("")));
}

pub fn run_native_app() {
    let start_in_tray = std::env::args()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--tray") || a.eq_ignore_ascii_case("--minimized"));
    START_IN_TRAY.store(start_in_tray, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    let _single_instance_guard = match backend::win_hw::acquire_single_instance_or_wake(!start_in_tray) {
        Some(h) => h,
        None => return,
    };

    let runtime_root = backend::get_workspace_root();
    let theme_prefs = ThemePreferences::load_from_runtime(&runtime_root);
    let initial_tuning = backend::load_tuning_from_disk(&runtime_root);
    let initial_mode = backend::read_current_mode_fast(&runtime_root);

    if initial_mode == "Gaming" && initial_tuning.auto_lock_timer_in_gaming {
        let _ = backend::timer::lock_timer_resolution_05ms();
    }

    let window = MainWindow::new().expect("Не удалось инициализировать нативное окно Slint");
    window.set_app_version(SharedString::from(APP_VERSION));
    window.set_latest_version(SharedString::from(APP_VERSION));
    window.set_update_status_text(SharedString::from(format!(
        "Установлена актуальная версия v{}.",
        APP_VERSION
    )));
    apply_fonts_to_window(&window);
    apply_ui_prefs_to_window(&window, &theme_prefs);
    apply_tuning_to_window(&window, &initial_tuning);
    let (init_disabled_services, init_disabled_processes) =
        backend::compute_initial_disabled_counts(&runtime_root);
    window.set_disabled_services_count(init_disabled_services as i32);
    window.set_disabled_processes_count(init_disabled_processes as i32);

    if let Ok(st) = backend::read_system_status_sync() {
        apply_status_to_window(&window, &st);
    }
    if !start_in_tray {
        if let Some(bd) = backend::query_ram_breakdown_sync() {
            apply_ram_breakdown_to_window(&window, &bd);
        }
    }

    let window_visible = Arc::new(AtomicBool::new(!start_in_tray));
    let ram_poll_timer = Rc::new(slint::Timer::default());
    let sync_ram_polling = {
        let ram_poll_timer = ram_poll_timer.clone();
        let window_visible = window_visible.clone();
        move |w: &MainWindow| {
            let vis = window_visible.load(Ordering::SeqCst);
            let is_min = w.window().is_minimized();
            if !should_poll_live_ram(vis, is_min, w.get_mini_hud(), w.get_active_tab()) {
                if ram_poll_timer.running() {
                    ram_poll_timer.stop();
                }
                return;
            }
            #[cfg(target_os = "windows")]
            let hw_vis = extract_window_hwnd(w)
                .map(backend::win_hw::is_window_visible_non_iconic)
                .unwrap_or(true);
            #[cfg(not(target_os = "windows"))]
            let hw_vis = true;
            if !hw_vis {
                if ram_poll_timer.running() {
                    ram_poll_timer.stop();
                }
                return;
            }
            if !ram_poll_timer.running() {
                if let Some(bd) = backend::query_ram_breakdown_sync() {
                    apply_ram_breakdown_to_window(w, &bd);
                }
                let weak_t = w.as_weak();
                let timer_inner = ram_poll_timer.clone();
                let vis_t = window_visible.clone();
                ram_poll_timer.start(
                    slint::TimerMode::Repeated,
                    std::time::Duration::from_millis(1500),
                    move || {
                        let Some(w_tick) = weak_t.upgrade() else {
                            timer_inner.stop();
                            return;
                        };
                        let vis_now = vis_t.load(Ordering::SeqCst);
                        let min_now = w_tick.window().is_minimized();
                        #[cfg(target_os = "windows")]
                        let hw_now = extract_window_hwnd(&w_tick)
                            .map(backend::win_hw::is_window_visible_non_iconic)
                            .unwrap_or(true);
                        #[cfg(not(target_os = "windows"))]
                        let hw_now = true;
                        if !should_poll_live_ram(
                            vis_now,
                            min_now,
                            w_tick.get_mini_hud(),
                            w_tick.get_active_tab(),
                        ) || !hw_now
                        {
                            timer_inner.stop();
                            return;
                        }
                        if let Some(bd) = backend::query_ram_breakdown_sync() {
                            apply_ram_breakdown_to_window(&w_tick, &bd);
                        }
                    },
                );
            }
        }
    };

    let state = Arc::new(Mutex::new(UiAppState {
        runtime_root: runtime_root.clone(),
        theme_prefs,
        saved_full_size: None,
        tuning: initial_tuning,
        latest_update_info: None,
        processes_snap: None,
        services_lists: None,
        loading_processes: false,
        loading_services: false,
        toggling_autostart: false,
        cleaning_ram: false,
        process_filter: "all".to_string(),
        process_search: String::new(),
        process_show_os_core: false,
        service_filter: "all".to_string(),
        service_search: String::new(),
        logs: Vec::new(),
    }));

    {
        let mut st = state.lock().unwrap();
        st.push_log(
            &window,
            "info",
            format!(
                "Нативный интерфейс Slint инициализирован (v{}, тема «{}», профиль AAA).",
                APP_VERSION,
                get_theme_by_id(theme_prefs.theme).name_ru
            ),
        );
        for (lvl, msg) in backend::take_startup_migration_logs() {
            st.push_log(&window, &lvl, msg);
        }
    }

    // Initialize native system tray on UI thread (with lazy retry if Explorer taskbar is not ready at logon)
    let (tray_tx, tray_rx) = mpsc::channel::<TrayCommand>();
    let tray_rx = Arc::new(Mutex::new(tray_rx));
    let (tray_tip_tx, tray_tip_rx) = mpsc::channel::<(String, String)>();
    let tray_tip_rx = Arc::new(Mutex::new(tray_tip_rx));
    let initial_tray_snap = TrayStateSnapshot {
        mode: initial_mode.clone(),
        timer_locked: TIMER_LOCKED.load(Ordering::SeqCst),
        mode_action_busy: MODE_ACTION_BUSY.load(Ordering::SeqCst),
    };
    let initial_tray = match TrayController::new(&initial_tray_snap, tray_tx.clone(), None) {
        Ok(ctrl) => Some(ctrl),
        Err(e) => {
            state.lock().unwrap().push_log(
                &window,
                "warn",
                format!(
                    "Системный трей пока недоступен ({}); повторная инициализация выполнится автоматически.",
                    e
                ),
            );
            None
        }
    };
    let tray_controller = Rc::new(RefCell::new(initial_tray));

    let sync_tray = {
        let tray_controller = tray_controller.clone();
        let tray_tx = tray_tx.clone();
        let runtime_root = runtime_root.clone();
        move || -> bool {
            let snap = TrayStateSnapshot {
                mode: backend::read_current_mode_fast(&runtime_root),
                timer_locked: TIMER_LOCKED.load(Ordering::SeqCst),
                mode_action_busy: MODE_ACTION_BUSY.load(Ordering::SeqCst),
            };
            let mut borrow = tray_controller.borrow_mut();
            if let Some(ref ctrl) = *borrow {
                ctrl.sync_state(&snap);
                true
            } else if let Ok(ctrl) = TrayController::new(&snap, tray_tx.clone(), None) {
                *borrow = Some(ctrl);
                true
            } else {
                false
            }
        }
    };

    // Intercept window close button -> hide to tray ONLY if tray icon exists; otherwise exit cleanly
    {
        let weak = window.as_weak();
        let sync_tray = sync_tray.clone();
        let window_visible = window_visible.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        window.window().on_close_requested(move || {
            if ALLOW_APP_EXIT.load(Ordering::SeqCst) {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                slint::CloseRequestResponse::HideWindow
            } else if sync_tray() {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                    sync_ram_polling(&w);
                }
                slint::CloseRequestResponse::KeepWindowShown
            } else {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                let _ = slint::quit_event_loop();
                slint::CloseRequestResponse::HideWindow
            }
        });
    }

    // Window header callbacks
    {
        let weak = window.as_weak();
        window.on_drag_window(move || {
            if let Some(w) = weak.upgrade() {
                start_native_window_drag(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        let sync_ram_polling = sync_ram_polling.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        window.on_minimize_window(move || {
            if let Some(w) = weak.upgrade() {
                w.window().set_minimized(true);
                ram_poll_timer.stop();
                sync_ram_polling(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toggle_maximize_window(move || {
            if let Some(w) = weak.upgrade() {
                if w.get_mini_hud() {
                    return;
                }
                let next = !w.window().is_maximized();
                w.window().set_maximized(next);
                w.set_is_maximized(next);
            }
        });
    }
    {
        let weak = window.as_weak();
        let sync_tray = sync_tray.clone();
        let window_visible = window_visible.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        window.on_close_to_tray(move || {
            if sync_tray() {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                    sync_ram_polling(&w);
                }
            } else {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                let _ = slint::quit_event_loop();
            }
        });
    }

    // Tactical HUD Style & Mini HUD Window Mode
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_hud_mode(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let enabled = st.theme_prefs.toggle_hud_mode();
                let save_res = st.theme_prefs.save_to_runtime(&st.runtime_root);
                w.global::<ThemeTokens>().set_hud_mode(enabled);
                w.set_hud_mode(enabled);
                let theme = get_theme_by_id(st.theme_prefs.theme);
                sync_window_dwm_chrome_with_options(&w, theme, enabled || w.get_mini_hud());
                st.push_log(
                    &w,
                    "info",
                    format!(
                        "Тактический стиль HUD: {}.",
                        if enabled { "Включён" } else { "Отключён" }
                    ),
                );
                if let Err(e) = save_res {
                    st.push_log(&w, "warn", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        window.on_toggle_mini_hud(move || {
            let Some(w) = weak.upgrade() else { return };
            if !w.get_mini_hud() {
                if w.window().is_maximized() {
                    w.window().set_maximized(false);
                    w.set_is_maximized(false);
                }
                let cur_size = w.window().size();
                let theme = {
                    let mut st = state.lock().unwrap();
                    if cur_size.width >= 800 && cur_size.height >= 500 {
                        st.saved_full_size = Some(cur_size);
                    }
                    get_theme_by_id(st.theme_prefs.theme)
                };
                w.set_mini_hud(true);
                w.window().set_size(slint::LogicalSize::new(388.0, 248.0));
                let weak_defer = weak.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    if let Some(w_def) = weak_defer.upgrade() {
                        if w_def.get_mini_hud() {
                            w_def
                                .window()
                                .set_size(slint::LogicalSize::new(388.0, 248.0));
                        }
                    }
                });
                sync_window_dwm_chrome_with_options(&w, theme, true);
                if let Some(bd) = backend::query_ram_breakdown_sync() {
                    apply_ram_breakdown_to_window(&w, &bd);
                }
                sync_ram_polling(&w);
                w.invoke_focus_root();
            } else {
                let (saved_size, theme, hud_enabled) = {
                    let st = state.lock().unwrap();
                    (
                        st.saved_full_size,
                        get_theme_by_id(st.theme_prefs.theme),
                        st.theme_prefs.hud_mode,
                    )
                };
                w.set_mini_hud(false);
                let scale = w.window().scale_factor().max(1.0);
                let min_phys_w = (860.0 * scale).round() as u32;
                let min_phys_h = (600.0 * scale).round() as u32;
                let restored_phys = saved_size.and_then(|s| {
                    if s.width >= 800 && s.height >= 500 {
                        Some(slint::PhysicalSize::new(
                            s.width.max(min_phys_w),
                            s.height.max(min_phys_h),
                        ))
                    } else {
                        None
                    }
                });
                if let Some(phys) = restored_phys {
                    w.window().set_size(phys);
                } else {
                    w.window().set_size(slint::LogicalSize::new(960.0, 680.0));
                }
                let weak_defer = weak.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    if let Some(w_def) = weak_defer.upgrade() {
                        if !w_def.get_mini_hud() {
                            if let Some(phys) = restored_phys {
                                w_def.window().set_size(phys);
                            } else {
                                w_def
                                    .window()
                                    .set_size(slint::LogicalSize::new(960.0, 680.0));
                            }
                        }
                    }
                });
                sync_window_dwm_chrome_with_options(&w, theme, hud_enabled);
                sync_ram_polling(&w);
                w.invoke_focus_root();
            }
        });
    }

    // Theme Polarity Smart Toggle & 4x2 Grid Theme Selection
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_theme_polarity(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let next_id = st.theme_prefs.toggle_polarity();
                let save_res = st.theme_prefs.save_to_runtime(&st.runtime_root);
                apply_ui_prefs_to_window(&w, &st.theme_prefs);
                let name = get_theme_by_id(next_id).name_ru;
                st.push_log(&w, "info", format!("Переключена тема оформления: «{}».", name));
                if let Err(e) = save_res {
                    st.push_log(&w, "warn", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_select_theme(move |raw_id| {
            if let Some(w) = weak.upgrade() {
                if let Some(id) = ThemeId::parse(raw_id.as_str()) {
                    let mut st = state.lock().unwrap();
                    st.theme_prefs.select_theme(id);
                    let save_res = st.theme_prefs.save_to_runtime(&st.runtime_root);
                    apply_ui_prefs_to_window(&w, &st.theme_prefs);
                    let name = get_theme_by_id(id).name_ru;
                    st.push_log(&w, "info", format!("Выбрана тема оформления: «{}».", name));
                    if let Err(e) = save_res {
                        st.push_log(&w, "warn", e);
                    }
                }
            }
        });
    }

    // Helper to refresh processes asynchronously without blocking UI thread
    let spawn_processes_refresh = {
        let weak = window.as_weak();
        let state = state.clone();
        move || {
            {
                let mut st = state.lock().unwrap();
                if st.loading_processes {
                    return;
                }
                st.loading_processes = true;
            }
            if let Some(w) = weak.upgrade() {
                w.set_loading_processes(true);
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::get_running_processes_sync();
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.loading_processes = false;
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_loading_processes(false);
                        match res {
                            Ok(snap) => {
                                st.processes_snap = Some(snap);
                                refresh_processes_model(&mut st, &w);
                            }
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                });
            });
        }
    };

    // Helper to refresh services asynchronously without blocking UI thread
    let spawn_services_refresh = {
        let weak = window.as_weak();
        let state = state.clone();
        move || {
            {
                let mut st = state.lock().unwrap();
                if st.loading_services {
                    return;
                }
                st.loading_services = true;
            }
            if let Some(w) = weak.upgrade() {
                w.set_loading_services(true);
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::read_services_lists_sync();
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.loading_services = false;
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_loading_services(false);
                        match res {
                            Ok(lists) => {
                                st.services_lists = Some(lists);
                                refresh_services_model(&mut st, &w);
                            }
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                });
            });
        }
    };

    // Lazy load processes & services when switching tabs (non-blocking) + sync RAM bar polling
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_processes_refresh = spawn_processes_refresh.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        window.on_tab_selected(move |tab_idx| {
            if let Some(w) = weak.upgrade() {
                sync_ram_polling(&w);
            }
            let (need_procs, need_svcs) = {
                let st = state.lock().unwrap();
                (
                    tab_idx == 1 && st.processes_snap.is_none() && !st.loading_processes,
                    tab_idx == 2 && st.services_lists.is_none() && !st.loading_services,
                )
            };
            if need_procs {
                spawn_processes_refresh();
            } else if need_svcs {
                spawn_services_refresh();
            } else if tab_idx == 3 {
                let weak_bg = weak.clone();
                std::thread::spawn(move || {
                    if let Ok(auto_st) = backend::get_autostart_status_sync() {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = weak_bg.upgrade() {
                                apply_autostart_to_window(&w, &auto_st);
                            }
                        });
                    }
                });
            }
        });
    }

    // Mode Toggle (Enable / Restore)
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        window.on_toggle_mode(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_is_busy() {
                return;
            }
            let cur_mode = w.get_mode().to_string();
            if cur_mode == "RestoringPending" {
                w.invoke_finish_pending_restore();
                return;
            }
            let action = if cur_mode == "Gaming" || cur_mode == "Armed" {
                "Restore"
            } else {
                "Enable"
            };
            w.set_is_busy(true);
            state.lock().unwrap().push_log(
                &w,
                "info",
                if action == "Enable" {
                    "Включение игрового режима AAA…"
                } else {
                    "Возврат штатного режима Windows…"
                },
            );
            let _ = sync_tray();

            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            std::thread::spawn(move || {
                let res = backend::run_execute_mode_action_sync(action);
                let status = backend::read_system_status_sync().ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_busy(false);
                        if let Some(st_now) = status {
                            apply_status_to_window(&w, &st_now);
                        }
                        let should_reload_svcs = {
                            let mut st = state_bg.lock().unwrap();
                            match res {
                                Ok(r) if r.success => st.push_log(&w, "success", r.message),
                                Ok(r) => st.push_log(&w, "error", r.message),
                                Err(e) => st.push_log(&w, "error", e),
                            }
                            st.services_lists.is_some()
                        };
                        if should_reload_svcs {
                            refresh_svcs_done();
                        }
                    }
                });
            });
        });
    }

    // Finish Pending Restore
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        window.on_finish_pending_restore(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_is_busy() {
                return;
            }
            w.set_is_busy(true);
            let _ = sync_tray();
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            std::thread::spawn(move || {
                let res = backend::run_finish_pending_restore_sync();
                let status = backend::read_system_status_sync().ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_busy(false);
                        if let Some(st_now) = status {
                            apply_status_to_window(&w, &st_now);
                        }
                        let should_reload_svcs = {
                            let mut st = state_bg.lock().unwrap();
                            match res {
                                Ok(r) if r.success => st.push_log(&w, "success", r.message),
                                Ok(r) => st.push_log(&w, "error", r.message),
                                Err(e) => st.push_log(&w, "error", e),
                            }
                            st.services_lists.is_some()
                        };
                        if should_reload_svcs {
                            refresh_svcs_done();
                        }
                    }
                });
            });
        });
    }

    // Timer Lock / Unlock
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        window.on_toggle_timer_lock(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                match backend::timer::lock_timer_resolution_05ms() {
                    Ok((cur_ms, _)) => {
                        w.set_timer_locked(true);
                        w.set_timer_resolution(SharedString::from(format!(
                            "{:.3} мс (зафиксировано)",
                            cur_ms
                        )));
                        st.push_log(
                            &w,
                            "success",
                            format!("Разрешение системного таймера зафиксировано: {:.3} мс.", cur_ms),
                        );
                    }
                    Err(e) => st.push_log(&w, "error", e),
                }
                sync_tray();
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        window.on_unlock_timer(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                match backend::timer::unlock_timer_resolution() {
                    Ok(cur_ms) => {
                        w.set_timer_locked(false);
                        w.set_timer_resolution(SharedString::from(format!("{:.3} мс", cur_ms)));
                        st.push_log(
                            &w,
                            "info",
                            format!("Фиксация системного таймера снята ({:.3} мс).", cur_ms),
                        );
                    }
                    Err(e) => st.push_log(&w, "error", e),
                }
                sync_tray();
            }
        });
    }

    // Shared Async Standby RAM Purge (Dashboard + Mini HUD + System Tray)
    let trigger_clean_ram = {
        let weak = window.as_weak();
        let state = state.clone();
        let tray_controller = tray_controller.clone();
        let tray_tip_tx = tray_tip_tx.clone();
        let runtime_root = runtime_root.clone();
        let window_visible = window_visible.clone();
        move || {
            {
                let mut st = state.lock().unwrap();
                if st.cleaning_ram {
                    return;
                }
                st.cleaning_ram = true;
            }
            if let Some(w) = weak.upgrade() {
                w.set_is_purging_ram(true);
            }
            if let Some(ref ctrl) = *tray_controller.borrow() {
                let cur_mode = backend::read_current_mode_fast(&runtime_root);
                ctrl.set_action_tooltip(&cur_mode, "Очистка кэша ОЗУ…");
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let tip_tx_bg = tray_tip_tx.clone();
            let runtime_root_bg = runtime_root.clone();
            let vis_bg = window_visible.clone();
            std::thread::spawn(move || {
                let res = backend::clean_memory_native_sync();
                let mode_now = backend::read_current_mode_fast(&runtime_root_bg);
                match &res {
                    Ok(ok_res) => {
                        let _ = tip_tx_bg.send((mode_now, ok_res.message.clone()));
                    }
                    Err(err_msg) => {
                        let _ = tip_tx_bg.send((mode_now, err_msg.clone()));
                    }
                }
                let updated_bd = if vis_bg.load(Ordering::SeqCst) {
                    backend::query_ram_breakdown_sync()
                } else {
                    None
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.cleaning_ram = false;
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_purging_ram(false);
                        if let Some(bd) = updated_bd.or_else(|| {
                            if vis_bg.load(Ordering::SeqCst) {
                                backend::query_ram_breakdown_sync()
                            } else {
                                None
                            }
                        }) {
                            apply_ram_breakdown_to_window(&w, &bd);
                        }
                        match res {
                            Ok(ok_res) => st.push_log(&w, "success", ok_res.message),
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                });
            });
        }
    };
    {
        let trigger_clean_ram = trigger_clean_ram.clone();
        window.on_clean_ram(move || {
            trigger_clean_ram();
        });
    }

    // Check Updates, Install Update In-App & Open Releases Page
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_check_updates(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_is_checking_updates() || w.get_is_installing_update() {
                return;
            }
            w.set_is_checking_updates(true);
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::check_for_updates_sync();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_checking_updates(false);
                        let mut st = state_bg.lock().unwrap();
                        match res {
                            Ok(info) => {
                                let preview = if info.has_update {
                                    backend::format_release_notes_preview(&info.release_notes)
                                } else {
                                    String::new()
                                };
                                w.set_latest_version(SharedString::from(&info.latest_version));
                                w.set_has_update(info.has_update);
                                w.set_update_release_notes(SharedString::from(preview));
                                w.set_update_is_error(false);
                                let msg = if info.has_update {
                                    format!(
                                        "Доступно обновление v{} (текущая v{}).",
                                        info.latest_version, info.current_version
                                    )
                                } else {
                                    format!(
                                        "Установлена актуальная версия v{} (последний релиз v{}).",
                                        info.current_version, info.latest_version
                                    )
                                };
                                st.latest_update_info = Some(info);
                                w.set_update_status_text(SharedString::from(&msg));
                                st.push_log(&w, "success", msg);
                            }
                            Err(e) => {
                                w.set_update_is_error(true);
                                w.set_update_release_notes(SharedString::default());
                                w.set_update_status_text(SharedString::from(&e));
                                st.push_log(&w, "warn", e);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        window.on_install_update(move || {
            let Some(w) = weak.upgrade() else { return };
            sync_ram_polling(&w);
            if w.get_is_installing_update()
                || w.get_is_checking_updates()
                || w.get_is_busy()
                || !w.get_running_repair().is_empty()
            {
                return;
            }
            let cached_info = state.lock().unwrap().latest_update_info.clone();
            w.set_is_installing_update(true);
            w.set_update_is_error(false);
            w.set_update_status_text(SharedString::from("Подготовка к загрузке обновления…"));

            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let weak_prog = weak_bg.clone();
                let res = backend::prepare_verified_update_sync(cached_info, move |stage_msg| {
                    let msg_owned = stage_msg.to_string();
                    let weak_ui = weak_prog.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = weak_ui.upgrade() {
                            w.set_update_status_text(SharedString::from(&msg_owned));
                        }
                    });
                });

                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak_bg.upgrade() else { return };
                    match res {
                        Ok(prepared) => {
                            if MODE_ACTION_BUSY.load(Ordering::SeqCst)
                                || !w.get_running_repair().is_empty()
                            {
                                w.set_is_installing_update(false);
                                w.set_update_is_error(true);
                                let _ = std::fs::remove_dir_all(&prepared.stage_dir);
                                let warn_msg = "Дождитесь завершения текущей системной операции перед перезапуском для обновления.";
                                w.set_update_status_text(SharedString::from(warn_msg));
                                state_bg.lock().unwrap().push_log(&w, "warn", warn_msg);
                                return;
                            }
                            match backend::spawn_detached_update_applier(&prepared) {
                                Ok(()) => {
                                    let msg = format!(
                                        "Пакет v{} проверен по SHA-256. Установка обновления и перезапуск…",
                                        prepared.latest_version
                                    );
                                    w.set_update_status_text(SharedString::from(&msg));
                                    state_bg.lock().unwrap().push_log(&w, "success", msg);
                                    ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                                    let _ = slint::quit_event_loop();
                                }
                                Err(e) => {
                                    let _ = std::fs::remove_dir_all(&prepared.stage_dir);
                                    w.set_is_installing_update(false);
                                    w.set_update_is_error(true);
                                    w.set_update_status_text(SharedString::from(&e));
                                    state_bg.lock().unwrap().push_log(&w, "error", e);
                                }
                            }
                        }
                        Err(e) => {
                            w.set_is_installing_update(false);
                            w.set_update_is_error(true);
                            w.set_update_status_text(SharedString::from(&e));
                            state_bg.lock().unwrap().push_log(&w, "error", e);
                        }
                    }
                });
            });
        });
    }
    if !start_in_tray {
        let weak_auto = window.as_weak();
        let state_auto = state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if let Ok(info) = backend::check_for_updates_sync() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_auto.upgrade() {
                        if w.get_is_installing_update() || w.get_is_checking_updates() {
                            return;
                        }
                        let mut st = state_auto.lock().unwrap();
                        let preview = if info.has_update {
                            backend::format_release_notes_preview(&info.release_notes)
                        } else {
                            String::new()
                        };
                        w.set_latest_version(SharedString::from(&info.latest_version));
                        w.set_has_update(info.has_update);
                        w.set_update_release_notes(SharedString::from(preview));
                        if info.has_update {
                            w.set_update_is_error(false);
                            let msg = format!(
                                "Доступно обновление v{} (текущая v{}).",
                                info.latest_version, info.current_version
                            );
                            w.set_update_status_text(SharedString::from(&msg));
                            st.push_log(&w, "info", msg);
                        }
                        st.latest_update_info = Some(info);
                    }
                });
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_open_releases_page(move || {
            let url = format!("https://github.com/{}/releases", backend::GITHUB_REPO);
            if let Err(e) = backend::open_release_url_sync(&url) {
                if let Some(w) = weak.upgrade() {
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }

    // Processes Callbacks
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_process_filter_changed(move |mode| {
            if let Some(w) = weak.upgrade() {
                w.set_process_filter_mode(mode.clone());
                let mut st = state.lock().unwrap();
                st.process_filter = mode.to_string();
                refresh_processes_model(&mut st, &w);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_process_search_changed(move |q| {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                st.process_search = q.to_string();
                refresh_processes_model(&mut st, &w);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_process_toggle_os_core(move |show| {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                st.process_show_os_core = show;
                refresh_processes_model(&mut st, &w);
            }
        });
    }
    {
        let spawn_processes_refresh = spawn_processes_refresh.clone();
        window.on_refresh_processes(move || {
            spawn_processes_refresh();
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_processes_refresh = spawn_processes_refresh.clone();
        window.on_set_process_mode(move |name, disable| {
            if let Some(w) = weak.upgrade() {
                let mut need_bg_load = false;
                {
                    let mut st = state.lock().unwrap();
                    let root = st.runtime_root.clone();
                    match backend::set_process_gaming_mode_in_root(&root, name.as_str(), disable) {
                        Ok(lists) => {
                            if let Some(ref mut snap) = st.processes_snap {
                                snap.blacklist_processes = lists.blacklist_processes;
                                snap.protected_startup_names = lists.protected_startup_names;
                                refresh_processes_model(&mut st, &w);
                            } else {
                                need_bg_load = true;
                            }
                            st.push_log(
                                &w,
                                "success",
                                format!(
                                    "Процесс {}: {}.",
                                    name,
                                    if disable {
                                        "Выкл. в Gaming Mode"
                                    } else {
                                        "Без утилки"
                                    }
                                ),
                            );
                        }
                        Err(e) => st.push_log(&w, "error", e),
                    }
                }
                if need_bg_load {
                    spawn_processes_refresh();
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_processes_refresh = spawn_processes_refresh.clone();
        window.on_add_process(move |raw_name| {
            if let Some(w) = weak.upgrade() {
                let clean = backend::strip_exe_suffix(raw_name.as_str()).trim().to_string();
                if clean.is_empty() {
                    return;
                }
                let mut need_bg_load = false;
                {
                    let mut st = state.lock().unwrap();
                    let root = st.runtime_root.clone();
                    match backend::set_process_gaming_mode_in_root(&root, &clean, true) {
                        Ok(lists) => {
                            w.set_new_process_name(SharedString::default());
                            if let Some(ref mut snap) = st.processes_snap {
                                snap.blacklist_processes = lists.blacklist_processes;
                                snap.protected_startup_names = lists.protected_startup_names;
                                refresh_processes_model(&mut st, &w);
                            } else {
                                need_bg_load = true;
                            }
                            st.push_log(
                                &w,
                                "success",
                                format!("Процесс '{}' добавлен для выключения в Gaming Mode.", clean),
                            );
                        }
                        Err(e) => st.push_log(&w, "error", e),
                    }
                }
                if need_bg_load {
                    spawn_processes_refresh();
                }
            }
        });
    }

    // Services Callbacks
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_service_filter_changed(move |mode| {
            if let Some(w) = weak.upgrade() {
                w.set_service_filter_mode(mode.clone());
                let mut st = state.lock().unwrap();
                st.service_filter = mode.to_string();
                refresh_services_model(&mut st, &w);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_service_search_changed(move |q| {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                st.service_search = q.to_string();
                refresh_services_model(&mut st, &w);
            }
        });
    }
    {
        let spawn_services_refresh = spawn_services_refresh.clone();
        window.on_refresh_services(move || {
            spawn_services_refresh();
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        window.on_toggle_feature_pack(move |pack_id, keep| {
            if let Some(w) = weak.upgrade() {
                let root = {
                    let st = state.lock().unwrap();
                    st.runtime_root.clone()
                };
                match backend::apply_service_feature_pack_in_root(&root, pack_id.as_str(), keep, false) {
                    Ok(offline_lists) => {
                        {
                            let mut st = state.lock().unwrap();
                            if let Some(ref prev) = st.services_lists {
                                let status_map: std::collections::HashMap<String, String> = prev
                                    .all_installed_services
                                    .iter()
                                    .map(|s| (s.name.to_lowercase(), s.status.clone()))
                                    .collect();
                                let mut merged = offline_lists;
                                for item in &mut merged.all_installed_services {
                                    if let Some(st_str) = status_map.get(&item.name.to_lowercase()) {
                                        item.status = st_str.clone();
                                    }
                                }
                                st.services_lists = Some(merged);
                                refresh_services_model(&mut st, &w);
                            } else {
                                st.services_lists = Some(offline_lists);
                                refresh_services_model(&mut st, &w);
                            }
                            st.push_log(
                                &w,
                                "success",
                                format!(
                                    "Пресет служб '{}': {}.",
                                    pack_id,
                                    if keep {
                                        "Без утилки"
                                    } else {
                                        "Выкл. в Gaming Mode"
                                    }
                                ),
                            );
                        }
                        if cfg!(target_os = "windows") {
                            spawn_services_refresh();
                        }
                    }
                    Err(e) => state.lock().unwrap().push_log(&w, "error", e),
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        window.on_set_service_mode(move |name, disable| {
            if let Some(w) = weak.upgrade() {
                let root = {
                    let st = state.lock().unwrap();
                    st.runtime_root.clone()
                };
                match backend::set_service_gaming_mode_in_root(&root, name.as_str(), disable, false) {
                    Ok(offline_lists) => {
                        {
                            let mut st = state.lock().unwrap();
                            if let Some(ref prev) = st.services_lists {
                                let status_map: std::collections::HashMap<String, String> = prev
                                    .all_installed_services
                                    .iter()
                                    .map(|s| (s.name.to_lowercase(), s.status.clone()))
                                    .collect();
                                let mut merged = offline_lists;
                                for item in &mut merged.all_installed_services {
                                    if let Some(st_str) = status_map.get(&item.name.to_lowercase()) {
                                        item.status = st_str.clone();
                                    }
                                }
                                st.services_lists = Some(merged);
                                refresh_services_model(&mut st, &w);
                            } else {
                                st.services_lists = Some(offline_lists);
                                refresh_services_model(&mut st, &w);
                            }
                            st.push_log(
                                &w,
                                "success",
                                format!(
                                    "Служба {}: {}.",
                                    name,
                                    if disable {
                                        "Выкл. в Gaming Mode"
                                    } else {
                                        "Без утилки"
                                    }
                                ),
                            );
                        }
                        if cfg!(target_os = "windows") {
                            spawn_services_refresh();
                        }
                    }
                    Err(e) => state.lock().unwrap().push_log(&w, "error", e),
                }
            }
        });
    }

    // Settings Callbacks (Autostart + AAA Automation)
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_autostart(move |enabled, start_in_tray| {
            {
                let mut st = state.lock().unwrap();
                if st.toggling_autostart {
                    return;
                }
                st.toggling_autostart = true;
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::set_autostart_sync(enabled, start_in_tray);
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.toggling_autostart = false;
                    if let Some(w) = weak_bg.upgrade() {
                        match res {
                            Ok(auto_st) => {
                                apply_autostart_to_window(&w, &auto_st);
                                st.push_log(
                                    &w,
                                    "success",
                                    if auto_st.enabled {
                                        "Повышенный автозапуск вместе с Windows включён."
                                    } else {
                                        "Автозапуск вместе с Windows отключён."
                                    },
                                );
                            }
                            Err(e) => {
                                w.set_autostart_warning(SharedString::from(&e));
                                st.push_log(&w, "error", e);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_auto_lock_timer(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let mut candidate = st.tuning.clone();
                candidate.auto_lock_timer_in_gaming = !candidate.auto_lock_timer_in_gaming;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let enabled = st.tuning.auto_lock_timer_in_gaming;
                        st.push_log(
                            &w,
                            "info",
                            format!(
                                "Автофиксация таймера 0.500 мс: {}.",
                                if enabled { "Вкл" } else { "Выкл" }
                            ),
                        );
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(&w, "error", e);
                    }
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_auto_purge_ram(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let mut candidate = st.tuning.clone();
                candidate.auto_purge_ram_in_gaming = !candidate.auto_purge_ram_in_gaming;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let enabled = st.tuning.auto_purge_ram_in_gaming;
                        st.push_log(
                            &w,
                            "info",
                            format!(
                                "Автоочистка Standby-кэша ОЗУ: {}.",
                                if enabled { "Вкл" } else { "Выкл" }
                            ),
                        );
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(&w, "error", e);
                    }
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_set_ram_threshold(move |mb| {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let mut candidate = st.tuning.clone();
                candidate.auto_purge_ram_threshold_mb = mb as u32;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let threshold = st.tuning.auto_purge_ram_threshold_mb;
                        st.push_log(
                            &w,
                            "info",
                            format!("Порог автоочистки ОЗУ установлен: {} МБ.", threshold),
                        );
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(&w, "error", e);
                    }
                }
            }
        });
    }

    // Maintenance & Confirm Dialog Actions
    let run_repair_action = {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        move |kind: String| {
            let Some(w) = weak.upgrade() else { return };
            if !w.get_running_repair().is_empty() {
                return;
            }
            w.set_running_repair(SharedString::from(&kind));
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            let kind_clone = kind.clone();
            std::thread::spawn(move || {
                let res = backend::execute_emergency_repair_sync(&kind_clone);
                let status = backend::read_system_status_sync().ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_running_repair(SharedString::default());
                        if let Some(st_now) = status {
                            apply_status_to_window(&w, &st_now);
                        }
                        let should_reload_svcs = {
                            let mut st = state_bg.lock().unwrap();
                            if kind_clone == "verify" {
                                st.tuning = backend::load_tuning_from_disk(&st.runtime_root);
                                apply_tuning_to_window(&w, &st.tuning);
                            }
                            match res {
                                Ok(r) => {
                                    w.set_repair_status_text(SharedString::from(&r.message));
                                    w.set_repair_status_is_error(!r.success);
                                    if r.log_entries.is_empty() {
                                        st.push_log(
                                            &w,
                                            if r.success { "success" } else { "error" },
                                            r.message,
                                        );
                                    } else {
                                        for (lvl, msg) in r.log_entries {
                                            st.push_log(&w, &lvl, msg);
                                        }
                                    }
                                }
                                Err(e) => {
                                    w.set_repair_status_text(SharedString::from(&e));
                                    w.set_repair_status_is_error(true);
                                    st.push_log(&w, "error", e);
                                }
                            }
                            (kind_clone == "services" || kind_clone == "verify")
                                && st.services_lists.is_some()
                        };
                        if should_reload_svcs {
                            refresh_svcs_done();
                        }
                    }
                });
            });
        }
    };

    {
        let run_repair_action = run_repair_action.clone();
        window.on_run_repair(move |kind| {
            run_repair_action(kind.to_string());
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let run_repair_action = run_repair_action.clone();
        window.on_confirm_action(move |action| {
            let act = action.to_string();
            if act == "reboot" {
                if let Some(w) = weak.upgrade() {
                    let mut st = state.lock().unwrap();
                    match backend::reboot_pc_sync() {
                        Ok(r) => st.push_log(&w, "warn", r.message),
                        Err(e) => st.push_log(&w, "error", e),
                    }
                }
            } else if !act.is_empty() {
                run_repair_action(act);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_open_backups_folder(move || {
            let Some(w) = weak.upgrade() else { return };
            match backend::open_backups_folder_sync() {
                Ok(()) => state.lock().unwrap().push_log(
                    &w,
                    "info",
                    "Открыта папка логов и резервных копий (Backups).",
                ),
                Err(e) => state.lock().unwrap().push_log(&w, "error", e),
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_copy_logs(move || {
            let Some(w) = weak.upgrade() else { return };
            let formatted = {
                let st = state.lock().unwrap();
                if st.logs.is_empty() {
                    return;
                }
                st.logs
                    .iter()
                    .map(|l| {
                        format!(
                            "[{}] [{}] {}",
                            l.timestamp,
                            l.level.as_str().to_ascii_uppercase(),
                            l.message
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\r\n")
            };
            match backend::copy_text_to_clipboard_sync(&formatted) {
                Ok(()) => state
                    .lock()
                    .unwrap()
                    .push_log(&w, "info", "Журнал событий скопирован в буфер обмена."),
                Err(e) => state.lock().unwrap().push_log(&w, "error", e),
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_clear_logs(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                st.logs.clear();
                w.set_log_count(0);
                w.set_logs(ModelRc::new(VecModel::from(Vec::<LogRowItem>::new())));
            }
        });
    }

    // Periodic timer on UI thread to process tray commands and refresh status
    let poll_timer = slint::Timer::default();
    {
        let weak = window.as_weak();
        let state = state.clone();
        let tray_controller = tray_controller.clone();
        let sync_tray = sync_tray.clone();
        let tray_rx = tray_rx.clone();
        let tray_tip_rx = tray_tip_rx.clone();
        let trigger_clean_ram = trigger_clean_ram.clone();
        let window_visible = window_visible.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        poll_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                let _ = sync_tray();
                if let Ok(tip_rx) = tray_tip_rx.lock() {
                    for (mode_str, detail) in tip_rx.try_iter() {
                        if let Some(ref ctrl) = *tray_controller.borrow() {
                            ctrl.set_action_tooltip(&mode_str, &detail);
                        }
                    }
                }
                if let Some(w) = weak.upgrade() {
                    let os_max = w.window().is_maximized();
                    if os_max != w.get_is_maximized() {
                        w.set_is_maximized(os_max);
                    }
                    if window_visible.load(Ordering::SeqCst)
                        && !ram_poll_timer.running()
                        && should_poll_live_ram(
                            true,
                            w.window().is_minimized(),
                            w.get_mini_hud(),
                            w.get_active_tab(),
                        )
                    {
                        sync_ram_polling(&w);
                    }
                }
                let cmds: Vec<TrayCommand> = tray_rx
                    .lock()
                    .map(|rx| rx.try_iter().collect())
                    .unwrap_or_default();

                for cmd in cmds {
                    match cmd {
                        TrayCommand::OpenWindow => {
                            if let Some(w) = weak.upgrade() {
                                window_visible.store(true, Ordering::SeqCst);
                                let _ = w.show();
                                w.window().set_minimized(false);
                                w.invoke_focus_root();
                                let theme_id = w.global::<ThemeTokens>().get_active_theme_id();
                                let theme = crate::themes::get_theme(theme_id.as_str());
                                sync_window_dwm_chrome(&w, theme);
                                sync_ram_polling(&w);
                            }
                        }
                        TrayCommand::ToggleMode => {
                            if let Some(w) = weak.upgrade() {
                                if w.get_mode() == "RestoringPending" {
                                    w.invoke_finish_pending_restore();
                                } else {
                                    w.invoke_toggle_mode();
                                }
                            }
                        }
                        TrayCommand::CleanRam => {
                            trigger_clean_ram();
                        }
                        TrayCommand::ToggleTimer => {
                            let timer_res = if TIMER_LOCKED.load(Ordering::SeqCst) {
                                backend::timer::unlock_timer_resolution().map(|ms| (false, ms))
                            } else {
                                backend::timer::lock_timer_resolution_05ms()
                                    .map(|(ms, _)| (true, ms))
                            };
                            if let Some(w) = weak.upgrade() {
                                if let Ok(st) = backend::read_system_status_sync() {
                                    apply_status_to_window(&w, &st);
                                }
                                let mut st = state.lock().unwrap();
                                match timer_res {
                                    Ok((true, ms)) => st.push_log(
                                        &w,
                                        "success",
                                        format!("Таймер из трея зафиксирован: {:.3} мс.", ms),
                                    ),
                                    Ok((false, ms)) => st.push_log(
                                        &w,
                                        "info",
                                        format!("Фиксация таймера из трея снята ({:.3} мс).", ms),
                                    ),
                                    Err(e) => st.push_log(&w, "error", e),
                                }
                            }
                            let _ = sync_tray();
                        }
                        TrayCommand::RebootPc => {
                            if REBOOT_DIALOG_OPEN
                                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                .is_ok()
                            {
                                let weak_bg = weak.clone();
                                let state_bg = state.clone();
                                std::thread::spawn(move || {
                                    struct ResetGuard;
                                    impl Drop for ResetGuard {
                                        fn drop(&mut self) {
                                            REBOOT_DIALOG_OPEN.store(false, Ordering::SeqCst);
                                        }
                                    }
                                    let _guard = ResetGuard;
                                    #[cfg(target_os = "windows")]
                                    if backend::win_hw::confirm_reboot_dialog_win32() {
                                        let rb_res = backend::reboot_pc_sync();
                                        let _ = slint::invoke_from_event_loop(move || {
                                            if let Some(w) = weak_bg.upgrade() {
                                                let mut st = state_bg.lock().unwrap();
                                                match rb_res {
                                                    Ok(r) => st.push_log(&w, "warn", r.message),
                                                    Err(e) => st.push_log(&w, "error", e),
                                                }
                                            }
                                        });
                                    }
                                    #[cfg(not(target_os = "windows"))]
                                    {
                                        let _ = (weak_bg, state_bg);
                                    }
                                });
                            }
                        }
                        TrayCommand::ExitApp => {
                            window_visible.store(false, Ordering::SeqCst);
                            ram_poll_timer.stop();
                            ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                            let _ = slint::quit_event_loop();
                            return;
                        }
                    }
                }
            },
        );
    }

    // Background watcher thread: Single-instance wake event, active_state.json changes, 60s Standby RAM auto-purge
    {
        let weak_watcher = window.as_weak();
        let state_watcher = state.clone();
        let tray_tx_watcher = tray_tx.clone();
        let runtime_root_watcher = runtime_root.clone();
        std::thread::spawn(move || {
            #[cfg(target_os = "windows")]
            let wake_event = backend::win_hw::create_wake_event();
            #[cfg(not(target_os = "windows"))]
            let wake_event: isize = 0;

            let active_state_path = runtime_root_watcher.join("Backups").join("active_state.json");
            let mut last_sig: Option<(Option<std::time::SystemTime>, u64)> =
                std::fs::metadata(&active_state_path)
                    .ok()
                    .map(|m| (m.modified().ok(), m.len()));
            let mut last_ram_check = std::time::Instant::now();
            let mut last_auto_ram_purge: Option<std::time::Instant> = None;

            if START_IN_TRAY.load(Ordering::SeqCst)
                && backend::read_current_mode_fast(&runtime_root_watcher) == "RestoringPending"
                && PENDING_RESTORE_TRIGGERED
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                let restore_res = backend::run_finish_pending_restore_sync();
                let st_after = backend::read_system_status_sync().ok();
                let weak_ui = weak_watcher.clone();
                let state_ui = state_watcher.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_ui.upgrade() {
                        if let Some(st_now) = st_after {
                            apply_status_to_window(&w, &st_now);
                        }
                        let mut st = state_ui.lock().unwrap();
                        match restore_res {
                            Ok(r) if r.success => st.push_log(&w, "success", r.message),
                            Ok(r) => st.push_log(&w, "error", r.message),
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                });
            }

            loop {
                #[cfg(target_os = "windows")]
                let woken = backend::win_hw::wait_wake_event_ms(wake_event, 2000);
                #[cfg(not(target_os = "windows"))]
                let woken = {
                    let _ = wake_event;
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    false
                };

                if ALLOW_APP_EXIT.load(Ordering::SeqCst) {
                    break;
                }

                if woken {
                    let _ = tray_tx_watcher.send(TrayCommand::OpenWindow);
                }

                let sig = std::fs::metadata(&active_state_path)
                    .ok()
                    .map(|m| (m.modified().ok(), m.len()));
                if sig != last_sig {
                    last_sig = sig;
                    backend::invalidate_active_state_cache();
                    let weak_ui = weak_watcher.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = weak_ui.upgrade() {
                            if let Ok(st) = backend::read_system_status_sync() {
                                apply_status_to_window(&w, &st);
                            }
                        }
                    });
                }

                if last_ram_check.elapsed()
                    >= std::time::Duration::from_secs(AUTO_PURGE_RAM_POLL_SECS)
                {
                    last_ram_check = std::time::Instant::now();
                    let mode_now = backend::read_current_mode_fast(&runtime_root_watcher);
                    let tuning_now = backend::load_tuning_from_disk(&runtime_root_watcher);
                    let elapsed_since_purge = last_auto_ram_purge.map(|t| t.elapsed().as_secs());
                    #[cfg(target_os = "windows")]
                    if let Some(avail_mb) = backend::win_hw::query_available_ram_mb() {
                        if backend::should_auto_purge_ram(
                            &mode_now,
                            &tuning_now,
                            avail_mb,
                            elapsed_since_purge,
                        ) {
                            let acquired = {
                                let mut st = state_watcher.lock().unwrap();
                                if st.cleaning_ram {
                                    false
                                } else {
                                    st.cleaning_ram = true;
                                    true
                                }
                            };
                            if acquired {
                                let ok = backend::clean_memory_native_sync().is_ok();
                                state_watcher.lock().unwrap().cleaning_ram = false;
                                if ok {
                                    last_auto_ram_purge = Some(std::time::Instant::now());
                                }
                            }
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = (
                            mode_now,
                            tuning_now,
                            elapsed_since_purge,
                            &mut last_auto_ram_purge,
                        );
                    }
                }
            }
        });
    }

    if !start_in_tray {
        window_visible.store(true, Ordering::SeqCst);
        let _ = window.show();
        window.invoke_focus_root();
        sync_window_dwm_chrome(&window, get_theme_by_id(theme_prefs.theme));
        sync_ram_polling(&window);
    }

    let _ = slint::run_event_loop_until_quit();
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::Platform;
    use slint::Rgb8Pixel;

    thread_local! {
        static LAST_SW_WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    }

    struct TestSoftwarePlatform;

    impl Platform for TestSoftwarePlatform {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            LAST_SW_WINDOW.with(|slot| {
                *slot.borrow_mut() = Some(win.clone());
            });
            Ok(win)
        }
    }

    fn init_headless_window(width: u32, height: u32) -> (MainWindow, Rc<MinimalSoftwareWindow>) {
        let _ = slint::platform::set_platform(Box::new(TestSoftwarePlatform));
        let window = MainWindow::new().expect("MainWindow should instantiate");
        let sw_window = LAST_SW_WINDOW
            .with(|slot| slot.borrow().clone())
            .expect("MinimalSoftwareWindow should be captured");
        sw_window.set_size(slint::PhysicalSize::new(width, height));
        (window, sw_window)
    }

    fn crc32_png(chunks: &[&[u8]]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for slice in chunks {
            for &b in *slice {
                crc ^= b as u32;
                for _ in 0..8 {
                    if (crc & 1) != 0 {
                        crc = (crc >> 1) ^ 0xEDB8_8320;
                    } else {
                        crc >>= 1;
                    }
                }
            }
        }
        !crc
    }

    fn adler32_bytes(data: &[u8]) -> u32 {
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for chunk in data.chunks(5552) {
            for &b in chunk {
                s1 += b as u32;
                s2 += s1;
            }
            s1 %= 65521;
            s2 %= 65521;
        }
        (s2 << 16) | s1
    }

    fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32_png(&[tag.as_slice(), data]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    fn encode_rgb8_png(width: u32, height: u32, pixels: &[Rgb8Pixel]) -> Vec<u8> {
        assert_eq!(pixels.len(), (width as usize) * (height as usize));
        let row_bytes = 1 + (width as usize) * 3;
        let mut raw = Vec::with_capacity(row_bytes * (height as usize));
        for y in 0..(height as usize) {
            raw.push(0u8);
            let row = &pixels[y * (width as usize)..(y + 1) * (width as usize)];
            for px in row {
                raw.push(px.r);
                raw.push(px.g);
                raw.push(px.b);
            }
        }

        let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 2) * 5 + 6);
        zlib.extend_from_slice(&[0x78, 0x01]);
        let chunks: Vec<&[u8]> = if raw.is_empty() {
            vec![&[]]
        } else {
            raw.chunks(65535).collect()
        };
        for (i, blk) in chunks.iter().enumerate() {
            let is_last = i + 1 == chunks.len();
            zlib.push(if is_last { 0x01 } else { 0x00 });
            let len = blk.len() as u16;
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(blk);
        }
        zlib.extend_from_slice(&adler32_bytes(&raw).to_be_bytes());

        let mut out = Vec::with_capacity(zlib.len() + 64);
        out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&width.to_be_bytes());
        ihdr[4..8].copy_from_slice(&height.to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 2;
        write_png_chunk(&mut out, b"IHDR", &ihdr);
        write_png_chunk(&mut out, b"IDAT", &zlib);
        write_png_chunk(&mut out, b"IEND", &[]);
        out
    }

    fn render_software_frame(
        window: &MainWindow,
        sw_window: &Rc<MinimalSoftwareWindow>,
        width: u32,
        height: u32,
    ) -> (Vec<Rgb8Pixel>, Vec<u8>) {
        sw_window.set_size(slint::PhysicalSize::new(width, height));
        let _ = window.show();
        slint::platform::update_timers_and_animations();
        window.window().request_redraw();
        let mut pixels = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; (width as usize) * (height as usize)];
        let drew = sw_window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        assert!(drew, "software renderer should draw requested frame");
        let png = encode_rgb8_png(width, height, &pixels);
        assert!(png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
        let first = pixels[0];
        assert!(
            pixels.iter().any(|p| p.r != first.r || p.g != first.g || p.b != first.b),
            "rendered frame must contain visible UI contrast"
        );
        (pixels, png)
    }

    #[test]
    fn test_should_poll_live_ram_strict_zero_background() {
        for tab in 0..=4 {
            assert!(!should_poll_live_ram(false, false, false, tab));
            assert!(!should_poll_live_ram(false, false, true, tab));
            assert!(!should_poll_live_ram(true, true, false, tab));
            assert!(!should_poll_live_ram(true, true, true, tab));
        }

        assert!(should_poll_live_ram(true, false, false, 0));
        for tab in 1..=4 {
            assert!(!should_poll_live_ram(true, false, false, tab));
            assert!(should_poll_live_ram(true, false, true, tab));
        }
        assert!(should_poll_live_ram(true, false, true, 0));
    }

    #[test]
    fn test_window_instantiates_and_binds_themes() {
        let (window, _sw_window) = init_headless_window(960, 680);
        for t in all_themes() {
            apply_theme_to_window(&window, t.id);
        }
    }

    #[test]
    fn test_hud_mini_hud_and_ram_breakdown_across_all_themes() {
        let (window, sw_window) = init_headless_window(960, 680);
        apply_fonts_to_window(&window);
        let bd = backend::RamBreakdown::from_mb(32768, 8397, 12698);
        apply_ram_breakdown_to_window(&window, &bd);
        assert_eq!(window.get_ram_total_label().as_str(), "32.0 ГБ");
        assert_eq!(window.get_ram_in_use_label().as_str(), "11.4 ГБ");
        assert_eq!(window.get_ram_standby_label().as_str(), "8.2 ГБ");
        assert_eq!(window.get_ram_free_label().as_str(), "12.4 ГБ");
        assert!(window.get_ram_in_use_ratio() > 0.30);
        assert!(window.get_ram_standby_ratio() > 0.20);
        assert!(window.get_ram_in_use_ratio() + window.get_ram_standby_ratio() <= 1.0);

        for t in all_themes() {
            let mut prefs = ThemePreferences::default();
            prefs.select_theme(t.id);
            prefs.set_hud_mode(true);
            apply_ui_prefs_to_window(&window, &prefs);
            assert!(window.get_hud_mode());
            assert!(window.global::<ThemeTokens>().get_hud_mode());

            window.set_mini_hud(true);
            let _ = render_software_frame(&window, &sw_window, 388, 248);

            window.set_mini_hud(false);
            prefs.set_hud_mode(false);
            apply_ui_prefs_to_window(&window, &prefs);
            assert!(!window.get_hud_mode());
            assert!(!window.global::<ThemeTokens>().get_hud_mode());
        }

        // Render full Dashboard in Tactical HUD mode (960x680) + Mini HUD (388x248)
        let mut hud_prefs = ThemePreferences::default();
        hud_prefs.select_theme(ThemeId::EmeraldOps);
        hud_prefs.set_hud_mode(true);
        apply_ui_prefs_to_window(&window, &hud_prefs);
        window.set_app_version(SharedString::from(APP_VERSION));
        window.set_latest_version(SharedString::from(APP_VERSION));
        window.set_mode(SharedString::from("Gaming"));
        window.set_active_since(SharedString::from("16:40:00"));
        window.set_timer_locked(true);
        window.set_timer_resolution(SharedString::from("0.500 мс (зафиксировано)"));
        window.set_cpu_name(SharedString::from("AMD Ryzen 7 7800X3D"));
        window.set_gpu_name(SharedString::from("NVIDIA GeForce RTX 4080 SUPER"));
        window.set_ram_summary(SharedString::from("32.0 ГБ DDR5-6000"));
        window.set_mini_hud(false);
        window.set_active_tab(0);
        let (_, dash_png) = render_software_frame(&window, &sw_window, 960, 680);

        window.set_mini_hud(true);
        let (_, mini_png) = render_software_frame(&window, &sw_window, 388, 248);

        if let Some(out_dir) = std::env::var_os("UGM_RENDER_SCREENSHOT_DIR") {
            let dir = PathBuf::from(out_dir);
            let _ = std::fs::create_dir_all(&dir);
            std::fs::write(dir.join("hud_dashboard_960x680.png"), &dash_png)
                .expect("write hud_dashboard_960x680.png");
            std::fs::write(dir.join("mini_hud_388x248.png"), &mini_png)
                .expect("write mini_hud_388x248.png");
        }
    }
}