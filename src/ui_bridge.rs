use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

static REBOOT_DIALOG_OPEN: AtomicBool = AtomicBool::new(false);
static ICON_APPLIED_HWND: AtomicIsize = AtomicIsize::new(0);

struct UiTrayHooks {
    drain: Rc<dyn Fn()>,
    sync: Rc<dyn Fn() -> bool>,
    sync_ram: Rc<dyn Fn()>,
}

thread_local! {
    static UI_TRAY_HOOKS: RefCell<Option<UiTrayHooks>> = const { RefCell::new(None) };
    static UI_TOAST_HOOK: RefCell<Option<Rc<dyn Fn(&str, bool)>>> = const { RefCell::new(None) };
}

fn show_toast_on_ui(msg: &str, is_error: bool) {
    let hook = UI_TOAST_HOOK.with(|slot| slot.borrow().clone());
    if let Some(f) = hook {
        f(msg, is_error);
    }
}

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::backend::{
    self, AutostartStatus, InstalledServiceItem, LiveProcessesSnapshot, ServiceFeaturePack,
    ServicesLists, SystemStatus, TuningConfig, ALLOW_APP_EXIT, APP_VERSION,
    AUTO_PURGE_RAM_POLL_SECS, DEMO_MODE, MODE_ACTION_BUSY, PENDING_RESTORE_TRIGGERED,
    START_IN_TRAY, TIMER_LOCKED,
};
use crate::dwm::{
    apply_dwm_window_chrome_with_options, apply_window_icon_from_exe_resource, bring_window_to_front,
};
use crate::themes::{
    all_themes, detect_system_language, get_theme_by_id, AppLanguage, RgbaColor, ThemeDefinition,
    ThemeId, ThemePreferences,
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
        LogRowItem,
        AdvisorCheckItem,
        AppCompatRuleItem
    } from "../slint/main.slint";
}

pub fn lang_from_window(window: &MainWindow) -> AppLanguage {
    if window.get_is_en() {
        AppLanguage::En
    } else {
        AppLanguage::Ru
    }
}

pub fn lang_from_flag(flag: &AtomicBool) -> AppLanguage {
    if flag.load(Ordering::SeqCst) {
        AppLanguage::En
    } else {
        AppLanguage::Ru
    }
}

pub fn rgba_to_slint_color(c: RgbaColor) -> slint::Color {
    let (r, g, b, a) = c.to_rgba_u8();
    slint::Color::from_argb_u8(a, r, g, b)
}

pub const fn theme_polarity_to_dwm_flag(theme: &ThemeDefinition) -> bool {
    theme.is_dark
}

pub fn build_theme_card_items_lang(active_id: ThemeId, lang: AppLanguage) -> [ThemeCardItem; 8] {
    let themes = all_themes();
    std::array::from_fn(|idx| {
        let t = &themes[idx];
        ThemeCardItem {
            id: SharedString::from(t.id_str),
            name_ru: SharedString::from(t.display_name(lang)),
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

pub fn sync_window_dwm_chrome_with_options(
    window: &MainWindow,
    theme: &ThemeDefinition,
    hud_mode: bool,
) {
    if let Some(hwnd) = extract_window_hwnd(window) {
        if hwnd != 0 && ICON_APPLIED_HWND.swap(hwnd, Ordering::Relaxed) != hwnd {
            let _ = apply_window_icon_from_exe_resource(hwnd);
        }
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

pub const fn should_poll_live_ram_with_mode(
    window_visible: bool,
    is_minimized: bool,
    mini_hud: bool,
    active_tab: i32,
    demo_mode: bool,
) -> bool {
    !demo_mode && should_poll_live_ram(window_visible, is_minimized, mini_hud, active_tab)
}

pub fn apply_ram_breakdown_to_window_lang(
    window: &MainWindow,
    bd: &backend::RamBreakdown,
    lang: AppLanguage,
) {
    window.set_ram_in_use_ratio(bd.in_use_ratio);
    window.set_ram_standby_ratio(bd.standby_ratio);
    window.set_ram_in_use_label(SharedString::from(backend::format_gb_short(
        bd.in_use_mb,
        lang,
    )));
    window.set_ram_standby_label(SharedString::from(backend::format_gb_short(
        bd.standby_mb,
        lang,
    )));
    window.set_ram_free_label(SharedString::from(backend::format_gb_short(
        bd.free_mb,
        lang,
    )));
    window.set_ram_total_label(SharedString::from(backend::format_gb_short(
        bd.total_mb,
        lang,
    )));
}

pub fn apply_ram_breakdown_to_window(window: &MainWindow, bd: &backend::RamBreakdown) {
    apply_ram_breakdown_to_window_lang(window, bd, lang_from_window(window));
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

pub fn apply_theme_to_window_lang(
    window: &MainWindow,
    theme_id: ThemeId,
    lang: AppLanguage,
) {
    let t = get_theme_by_id(theme_id);
    let tokens = window.global::<ThemeTokens>();

    tokens.set_active_theme_id(SharedString::from(t.id_str));
    tokens.set_active_theme_name(SharedString::from(t.display_name(lang)));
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

    let cards = build_theme_card_items_lang(theme_id, lang);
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

pub fn apply_theme_to_window(window: &MainWindow, theme_id: ThemeId) {
    apply_theme_to_window_lang(window, theme_id, lang_from_window(window));
}

pub fn apply_language_to_window(window: &MainWindow, lang: AppLanguage) {
    window.global::<ThemeTokens>().set_is_en(lang.is_en());
    window.set_is_en(lang.is_en());
    let active_theme_id = {
        let raw = window.global::<ThemeTokens>().get_active_theme_id();
        ThemeId::parse(raw.as_str()).unwrap_or(ThemeId::Dark)
    };
    apply_theme_to_window_lang(window, active_theme_id, lang);
}

pub fn apply_ui_prefs_to_window(window: &MainWindow, prefs: &ThemePreferences) {
    window.global::<ThemeTokens>().set_hud_mode(prefs.hud_mode);
    window.set_hud_mode(prefs.hud_mode);
    window.global::<ThemeTokens>().set_is_en(prefs.language.is_en());
    window.set_is_en(prefs.language.is_en());
    apply_theme_to_window_lang(window, prefs.theme, prefs.language);
}

fn now_hms_string() -> String {
    backend::format_local_hms()
}

struct UiAppState {
    runtime_root: PathBuf,
    demo_mode: bool,
    demo_read_root: Option<PathBuf>,
    theme_prefs: ThemePreferences,
    saved_full_size: Option<slint::PhysicalSize>,
    tuning: TuningConfig,
    latest_update_info: Option<backend::UpdateInfo>,
    processes_snap: Option<LiveProcessesSnapshot>,
    services_lists: Option<ServicesLists>,
    session_started_at: Option<std::time::Instant>,
    last_session_duration_secs: Option<u64>,
    clean_rollback_done: bool,
    loading_processes: bool,
    loading_services: bool,
    toggling_autostart: bool,
    cleaning_ram: bool,
    process_filter: String,
    process_search: String,
    process_show_os_core: bool,
    service_filter: String,
    service_search: String,
    services_search_cache: Vec<String>,
    logs: Vec<LogRowItem>,
    advisor_scanned_once: bool,
    last_advisor_report: Option<backend::FpsAdvisorReport>,
    last_quick_boost_status: Option<backend::QuickBoostLiveStatus>,
    last_jitter_probe: Option<backend::TimerDpcProbeResult>,
    bench_duration_secs: u32,
    bench_slot_a: Option<backend::FrameBenchStats>,
    bench_slot_b: Option<backend::FrameBenchStats>,
    bench_cancel_flag: Arc<AtomicBool>,
}

impl UiAppState {
    fn lang(&self) -> AppLanguage {
        self.theme_prefs.language
    }

    fn push_log(&mut self, window: &MainWindow, level: &str, message: impl Into<String>) {
        let entry = LogRowItem {
            timestamp: SharedString::from(now_hms_string()),
            level: SharedString::from(level),
            message: SharedString::from(message.into()),
        };
        if self.logs.len() >= 200 {
            let drain = self.logs.len() - 199;
            self.logs.drain(0..drain);
        }
        self.logs.push(entry.clone());
        window.set_log_count(self.logs.len() as i32);
        let current = window.get_logs();
        if let Some(vm) = current.as_any().downcast_ref::<VecModel<LogRowItem>>() {
            vm.push(entry);
            while vm.row_count() > 200 {
                vm.remove(0);
            }
        } else {
            window.set_logs(ModelRc::new(VecModel::from(self.logs.clone())));
        }
    }
}

fn protection_label_lang(kind: Option<&str>, lang: AppLanguage) -> &'static str {
    match (kind, lang) {
        (Some("os_core"), AppLanguage::En) => "Windows Core",
        (Some("os_core"), AppLanguage::Ru) => "Ядро Windows",
        (Some("self_app"), AppLanguage::En) => "This App",
        (Some("self_app"), AppLanguage::Ru) => "Это приложение",
        (Some("anticheat"), AppLanguage::En) => "Anti-Cheat",
        (Some("anticheat"), AppLanguage::Ru) => "Античит",
        (Some("game_client"), AppLanguage::En) => "Game Client",
        (Some("game_client"), AppLanguage::Ru) => "Игровой клиент",
        (Some("network_bypass"), AppLanguage::En) => "Zapret / Network",
        (Some("network_bypass"), AppLanguage::Ru) => "Zapret / Сеть",
        (_, AppLanguage::En) => "Protected",
        (_, AppLanguage::Ru) => "Защищено",
    }
}

fn format_mem_lang(mb: f64, count: usize, lang: AppLanguage) -> String {
    let mem_part = match lang {
        AppLanguage::En => {
            if mb >= 1024.0 {
                format!("{:.1} GB", mb / 1024.0)
            } else if mb >= 10.0 {
                format!("{:.0} MB", mb.round())
            } else {
                format!("{:.1} MB", mb)
            }
        }
        AppLanguage::Ru => {
            if mb >= 1024.0 {
                format!("{:.1} ГБ", mb / 1024.0)
            } else if mb >= 10.0 {
                format!("{:.0} МБ", mb.round())
            } else {
                format!("{:.1} МБ", mb)
            }
        }
    };
    if count > 1 {
        format!("{} ×{}", mem_part, count)
    } else {
        mem_part
    }
}

fn pick_lang_str<'a>(lang: AppLanguage, en: &'a str, ru: &'a str, fallback: &'a str) -> String {
    let primary = match lang {
        AppLanguage::En => en.trim(),
        AppLanguage::Ru => ru.trim(),
    };
    if !primary.is_empty() {
        return primary.to_string();
    }
    let secondary = match lang {
        AppLanguage::En => ru.trim(),
        AppLanguage::Ru => en.trim(),
    };
    if !secondary.is_empty() {
        secondary.to_string()
    } else {
        fallback.to_string()
    }
}

/// Обновляет существующий `VecModel` по ключам без замены `ModelRc`,
/// чтобы `Flickable` / `ThemedScrollView` не сбрасывал прокрутку в начало списка.
fn sync_keyed_vec_model<T, F>(current: &ModelRc<T>, next: Vec<T>, key_of: F) -> Result<(), Vec<T>>
where
    T: Clone + PartialEq + 'static,
    F: Fn(&T) -> &str,
{
    let Some(vec_model) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return Err(next);
    };
    let next_len = next.len();
    let mut cur_keys: Vec<String> = (0..vec_model.row_count())
        .filter_map(|i| vec_model.row_data(i).map(|r| key_of(&r).to_string()))
        .collect();
    {
        let next_keys: std::collections::HashSet<&str> = next.iter().map(|r| key_of(r)).collect();
        for i in (0..cur_keys.len()).rev() {
            if !next_keys.contains(cur_keys[i].as_str()) {
                vec_model.remove(i);
                cur_keys.remove(i);
            }
        }
    }
    for (idx, item) in next.into_iter().enumerate() {
        if idx < cur_keys.len() {
            if cur_keys[idx] == key_of(&item) {
                if vec_model.row_data(idx).as_ref() != Some(&item) {
                    vec_model.set_row_data(idx, item);
                }
                continue;
            }
            let found = {
                let target = key_of(&item);
                cur_keys[(idx + 1)..]
                    .iter()
                    .position(|k| k == target)
                    .map(|off| idx + 1 + off)
            };
            if let Some(j) = found {
                let k = cur_keys.remove(j);
                cur_keys.insert(idx, k);
                vec_model.remove(j);
                vec_model.insert(idx, item);
            } else {
                cur_keys.insert(idx, key_of(&item).to_string());
                vec_model.insert(idx, item);
            }
        } else {
            vec_model.push(item);
        }
    }
    while vec_model.row_count() > next_len {
        vec_model.remove(vec_model.row_count() - 1);
    }
    Ok(())
}

fn fold_exe_key(s: &str) -> std::borrow::Cow<'_, str> {
    let stripped = backend::strip_exe_suffix(s);
    if stripped
        .bytes()
        .any(|b| b.is_ascii_uppercase() || !b.is_ascii())
    {
        std::borrow::Cow::Owned(stripped.to_lowercase())
    } else {
        std::borrow::Cow::Borrowed(stripped)
    }
}

fn refresh_processes_model(state: &mut UiAppState, window: &MainWindow) {
    let lang = state.lang();
    let Some(ref snap) = state.processes_snap else {
        return;
    };

    let bl_set: std::collections::HashSet<std::borrow::Cow<'_, str>> = snap
        .blacklist_processes
        .iter()
        .map(|s| fold_exe_key(s))
        .filter(|s| !s.is_empty())
        .collect();
    let prot_set: std::collections::HashSet<std::borrow::Cow<'_, str>> = snap
        .protected_startup_names
        .iter()
        .map(|s| fold_exe_key(s))
        .filter(|s| !s.is_empty())
        .collect();
    let startup_set: std::collections::HashSet<&str> = snap
        .startup_process_names
        .iter()
        .map(|s| backend::strip_exe_suffix(s))
        .filter(|s| !s.is_empty())
        .collect();
    let q = state.process_search.trim().to_lowercase();
    let has_query = !q.is_empty();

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
        summary: String,
        can_disable_hint: String,
        safety_level: String,
        search_blob: String,
    }

    let mut map: std::collections::HashMap<String, AggProc> = std::collections::HashMap::new();

    for p in &snap.processes {
        let clean = backend::strip_exe_suffix(&p.name).to_string();
        let key = clean.to_lowercase();
        if key.is_empty() {
            continue;
        }
        let is_prot = p.is_protected || p.protection_kind.is_some();

        if let Some(existing) = map.get_mut(&key) {
            existing.total_mb += p.memory_mb;
            existing.count += 1;
            existing.is_protected = existing.is_protected || is_prot;
            existing.in_startup =
                existing.in_startup || p.in_startup || startup_set.contains(key.as_str());
            existing.disable_in_gaming &= !is_prot;
        } else {
            let disable =
                !is_prot && bl_set.contains(key.as_str()) && !prot_set.contains(key.as_str());
            let in_st = p.in_startup || startup_set.contains(key.as_str());
            let disp = pick_lang_str(lang, &p.display_name_en, &p.display_name, &clean);
            let sum = pick_lang_str(lang, &p.summary_en, &p.summary_ru, "");
            let hint = pick_lang_str(lang, &p.can_disable_hint_en, &p.can_disable_hint, "");
            let search_blob = if has_query {
                format!(
                    "{} {} {} {} {} {}",
                    clean, disp, p.display_name, p.display_name_en, p.summary_ru, p.summary_en
                )
                .to_lowercase()
            } else {
                String::new()
            };
            map.insert(
                key.clone(),
                AggProc {
                    key,
                    name: clean,
                    display_name: disp,
                    is_running: true,
                    total_mb: p.memory_mb,
                    count: 1,
                    is_protected: is_prot,
                    prot_kind: p.protection_kind.clone(),
                    disable_in_gaming: disable,
                    in_startup: in_st,
                    summary: sum,
                    can_disable_hint: hint,
                    safety_level: p.safety_level.clone(),
                    search_blob,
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
        let disable = !is_prot && bl_set.contains(key.as_str()) && !prot_set.contains(key.as_str());
        let in_st = startup_set.contains(key.as_str());
        let disp = desc
            .map(|d| pick_lang_str(lang, &d.display_name_en, &d.display_name_ru, &clean))
            .unwrap_or_else(|| clean.clone());
        let sum = desc
            .map(|d| pick_lang_str(lang, &d.summary_en, &d.summary_ru, ""))
            .unwrap_or_default();
        let hint = desc
            .map(|d| pick_lang_str(lang, &d.can_disable_en, &d.can_disable_ru, ""))
            .unwrap_or_default();
        let search_blob = if has_query {
            match desc {
                Some(d) => format!(
                    "{} {} {} {} {} {}",
                    clean, disp, d.display_name_ru, d.display_name_en, d.summary_ru, d.summary_en
                )
                .to_lowercase(),
                None => format!("{} {}", clean, disp).to_lowercase(),
            }
        } else {
            String::new()
        };
        map.insert(
            key.clone(),
            AggProc {
                key,
                name: clean,
                display_name: disp,
                is_running: false,
                total_mb: 0.0,
                count: 0,
                is_protected: is_prot,
                prot_kind,
                disable_in_gaming: disable,
                in_startup: in_st,
                summary: sum,
                can_disable_hint: hint,
                safety_level: desc
                    .map(|d| d.safety_level.clone())
                    .unwrap_or_else(|| "optional".to_string()),
                search_blob,
            },
        );
    }

    let mut all_items: Vec<AggProc> = map.into_values().collect();
    all_items.sort_by_cached_key(|a| {
        let mb_bits = if a.total_mb.is_finite() && a.total_mb > 0.0 {
            a.total_mb.to_bits()
        } else {
            0
        };
        (
            !a.is_running,
            std::cmp::Reverse(mb_bits),
            a.display_name.to_lowercase(),
        )
    });

    let os_core_count = all_items
        .iter()
        .filter(|i| i.prot_kind.as_deref() == Some("os_core"))
        .count();

    let scope: Vec<&AggProc> = all_items
        .iter()
        .filter(|i| {
            state.process_show_os_core || has_query || i.prot_kind.as_deref() != Some("os_core")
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
            if !has_query {
                return true;
            }
            i.search_blob.contains(&q)
        })
        .map(|i| ProcessRowItem {
            key: SharedString::from(&i.key),
            name: SharedString::from(&i.name),
            display_name: SharedString::from(&i.display_name),
            is_running: i.is_running,
            memory_label: SharedString::from(format_mem_lang(i.total_mb, i.count, lang)),
            is_protected: i.is_protected,
            protection_label: SharedString::from(protection_label_lang(
                i.prot_kind.as_deref(),
                lang,
            )),
            disable_in_gaming: i.disable_in_gaming,
            in_startup: i.in_startup,
            summary_ru: SharedString::from(&i.summary),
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
    let current = window.get_process_items();
    if let Err(rows) = sync_keyed_vec_model(&current, rows, |r| r.key.as_str()) {
        window.set_process_items(ModelRc::new(VecModel::from(rows)));
    }
}

fn short_pack_title_lang(id: &str, fallback: &str, lang: AppLanguage) -> String {
    match (id, lang) {
        ("wifi", _) => "Wi-Fi".to_string(),
        ("bluetooth", _) => "Bluetooth".to_string(),
        ("faceit", _) => "FACEIT AC".to_string(),
        ("camera", AppLanguage::En) => "Webcam".to_string(),
        ("camera", AppLanguage::Ru) => "Камера".to_string(),
        ("xbox", _) => "Xbox / Store".to_string(),
        ("vpn", _) => "VPN / PPPoE".to_string(),
        ("printer", AppLanguage::En) => "Printer".to_string(),
        ("printer", AppLanguage::Ru) => "Принтер".to_string(),
        _ => fallback.to_string(),
    }
}

fn service_status_label_lang(st: &str, lang: AppLanguage) -> &'static str {
    match (st, lang) {
        ("Running", AppLanguage::En) => "Running",
        ("Running", AppLanguage::Ru) => "Работает",
        ("Stopped", AppLanguage::En) => "Stopped",
        ("Stopped", AppLanguage::Ru) => "Остановлена",
        ("StartPending", AppLanguage::En) => "Starting…",
        ("StartPending", AppLanguage::Ru) => "Запуск…",
        ("StopPending", AppLanguage::En) => "Stopping…",
        ("StopPending", AppLanguage::Ru) => "Остановка…",
        ("Paused", AppLanguage::En) => "Paused",
        ("Paused", AppLanguage::Ru) => "Пауза",
        _ => "",
    }
}

/// Сохраняет живой список служб при офлайн-переключении (`include_live_status = false`),
/// обновляя `membership` и `disable_in_gaming` из свежих `whitelist`/`blacklist`,
/// чтобы список не обнулялся и `ThemedScrollView` не сбрасывал скролл в начало.
fn merge_offline_services_lists(prev: &ServicesLists, mut offline: ServicesLists) -> ServicesLists {
    if offline.all_installed_services.is_empty() && !prev.all_installed_services.is_empty() {
        let wl_canon: std::collections::HashSet<String> = offline
            .whitelist
            .iter()
            .map(|w| backend::canonical_service_name(w.trim()).to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let bl_canon: std::collections::HashSet<String> = offline
            .blacklist
            .iter()
            .map(|b| backend::canonical_service_name(b.name.trim()).to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut items = prev.all_installed_services.clone();
        for item in &mut items {
            let trimmed = item.name.trim();
            let (wl_hit, bl_hit) = if trimmed.is_empty() {
                (false, false)
            } else {
                let canon = backend::canonical_service_name(trimmed).to_ascii_lowercase();
                (wl_canon.contains(&canon), bl_canon.contains(&canon))
            };
            item.membership = if item.is_core_locked {
                "core"
            } else if wl_hit {
                "whitelist"
            } else if bl_hit {
                "blacklist"
            } else {
                "none"
            }
            .to_string();
            item.disable_in_gaming = !item.is_core_locked && !wl_hit && bl_hit;
        }
        offline.all_installed_services = items;
        offline.wifi_active = prev.wifi_active;
    }
    offline
}

fn refresh_services_model(state: &mut UiAppState, window: &MainWindow) {
    let lang = state.lang();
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
        .map(|p: &ServiceFeaturePack| {
            let title = pick_lang_str(lang, &p.title_en, &p.title, &p.id);
            let description = pick_lang_str(lang, &p.description_en, &p.description, "");
            let short = short_pack_title_lang(&p.id, &title, lang);
            FeaturePackItem {
                id: SharedString::from(&p.id),
                title: SharedString::from(&title),
                short_title: SharedString::from(short),
                description: SharedString::from(&description),
                keep_enabled_in_game: p.keep_enabled_in_game,
            }
        })
        .collect();
    let current_packs = window.get_feature_packs();
    if let Err(packs) = sync_keyed_vec_model(&current_packs, packs, |p| p.id.as_str()) {
        window.set_feature_packs(ModelRc::new(VecModel::from(packs)));
    }

    let q = state.service_search.trim().to_lowercase();
    if !q.is_empty() && state.services_search_cache.len() != all.len() {
        state.services_search_cache = all
            .iter()
            .map(|s| {
                format!(
                    "{}\n{}\n{}\n{}",
                    s.name, s.display_name, s.summary_ru, s.summary_en
                )
                .to_lowercase()
            })
            .collect();
    }
    let rows: Vec<ServiceRowItem> = all
        .iter()
        .enumerate()
        .filter(|(idx, s)| {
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
            state.services_search_cache[*idx].contains(&q)
        })
        .map(|(_, s)| {
            let sum = pick_lang_str(lang, &s.summary_en, &s.summary_ru, "");
            let hint = pick_lang_str(lang, &s.can_disable_hint_en, &s.can_disable_hint, "");
            ServiceRowItem {
                name: SharedString::from(&s.name),
                display_name: SharedString::from(&s.display_name),
                status_label: SharedString::from(service_status_label_lang(&s.status, lang)),
                is_running: s.status == "Running",
                is_core_locked: s.is_core_locked,
                disable_in_gaming: !s.is_core_locked && s.disable_in_gaming,
                summary_ru: SharedString::from(&sum),
                can_disable_hint: SharedString::from(&hint),
                safety_level: SharedString::from(&s.safety_level),
            }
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
    let current = window.get_service_items();
    if let Err(rows) = sync_keyed_vec_model(&current, rows, |r| r.name.as_str()) {
        window.set_service_items(ModelRc::new(VecModel::from(rows)));
    }
}

fn default_update_status_text(lang: AppLanguage) -> String {
    match lang {
        AppLanguage::En => format!("Up to date: v{}.", APP_VERSION),
        AppLanguage::Ru => format!("Установлена актуальная версия v{}.", APP_VERSION),
    }
}

fn refresh_update_status_text(state: &UiAppState, window: &MainWindow) {
    let lang = state.lang();
    if let Some(ref info) = state.latest_update_info {
        let preview = if info.has_update {
            backend::format_release_notes_preview_lang(&info.release_notes, lang)
        } else {
            String::new()
        };
        window.set_update_release_notes(SharedString::from(preview));
    }
    if window.get_is_checking_updates() || window.get_is_installing_update() {
        return;
    }
    if let Some(ref info) = state.latest_update_info {
        if !window.get_update_is_error() {
            let msg = if info.has_update {
                match lang {
                    AppLanguage::En => format!(
                        "Update available: v{} (current v{}).",
                        info.latest_version, info.current_version
                    ),
                    AppLanguage::Ru => format!(
                        "Доступно обновление v{} (текущая v{}).",
                        info.latest_version, info.current_version
                    ),
                }
            } else {
                match lang {
                    AppLanguage::En => format!(
                        "Up to date: v{} (latest release v{}).",
                        info.current_version, info.latest_version
                    ),
                    AppLanguage::Ru => format!(
                        "Установлена актуальная версия v{} (последний релиз v{}).",
                        info.current_version, info.latest_version
                    ),
                }
            };
            window.set_update_status_text(SharedString::from(msg));
        }
    } else if !window.get_update_is_error() {
        window.set_update_status_text(SharedString::from(default_update_status_text(lang)));
    }
}

fn apply_status_to_window_lang(window: &MainWindow, status: &SystemStatus, lang: AppLanguage) {
    window.set_mode(SharedString::from(&status.mode));
    let since_display = status
        .active_since
        .as_deref()
        .map(|s| {
            let b = s.as_bytes();
            if b.len() >= 19
                && b[4] == b'-'
                && b[7] == b'-'
                && (b[10] == b'T' || b[10] == b' ')
                && b[13] == b':'
                && b[16] == b':'
            {
                &s[11..19]
            } else {
                s
            }
        })
        .unwrap_or("");
    window.set_active_since(SharedString::from(since_display));
    window.set_cpu_name(SharedString::from(&status.hardware.cpu));
    window.set_gpu_name(SharedString::from(&status.hardware.gpu));
    window.set_ram_summary(SharedString::from(&status.hardware.ram));
    window.set_display_summary(SharedString::from(&status.hardware.display));
    window.set_dpc_latency(SharedString::from(&status.hardware.dpc_latency));
    window.set_mpo_status(SharedString::from(&status.hardware.mpo_status));
    let fallback_tr = backend::tr(lang, "1.000 ms (Default)", "1.000 мс (штатный)");
    let tr = status
        .hardware
        .timer_resolution
        .as_deref()
        .unwrap_or(fallback_tr);
    window.set_timer_resolution(SharedString::from(tr));
    let tr_low = tr.to_ascii_lowercase();
    window.set_timer_locked(
        TIMER_LOCKED.load(Ordering::SeqCst)
            || tr.contains("зафиксировано")
            || tr_low.contains("locked"),
    );
}

fn fallback_status_from_window(window: &MainWindow) -> SystemStatus {
    SystemStatus {
        mode: window.get_mode().to_string(),
        profile: "aaa".to_string(),
        hardware: backend::HardwareInfo {
            cpu: window.get_cpu_name().to_string(),
            gpu: window.get_gpu_name().to_string(),
            ram: window.get_ram_summary().to_string(),
            display: window.get_display_summary().to_string(),
            dpc_latency: window.get_dpc_latency().to_string(),
            mpo_status: window.get_mpo_status().to_string(),
            timer_resolution: Some(window.get_timer_resolution().to_string()),
        },
        active_since: {
            let s = window.get_active_since().to_string();
            if s.trim().is_empty() { None } else { Some(s) }
        },
    }
}

fn normalize_log_level(level: &str) -> &'static str {
    match level {
        "success" => "success",
        "warn" => "warn",
        "error" => "error",
        _ => "info",
    }
}

fn push_action_logs(
    state: &mut UiAppState,
    window: &MainWindow,
    res: &backend::ActionResult,
) {
    if res.log_entries.is_empty() {
        state.push_log(
            window,
            if res.success { "success" } else { "error" },
            &res.message,
        );
    } else {
        for (lvl, msg) in &res.log_entries {
            state.push_log(window, normalize_log_level(lvl), msg);
        }
    }
}

fn quick_boost_options_from_tuning(cfg: &TuningConfig) -> backend::QuickBoostOptions {
    backend::QuickBoostOptions {
        enable_eco_qos_throttle: cfg.eco_qos_throttle_enabled,
        auto_watch_games: cfg.quick_boost_auto_watch,
        purge_ram_below_free_pct: 15,
        custom_games: cfg.custom_games.clone(),
    }
}

fn apply_quick_boost_status_to_window(
    window: &MainWindow,
    qb: &backend::QuickBoostLiveStatus,
) {
    window.set_quick_boost_active(qb.active);
    window.set_cpu_topology_label(SharedString::from(&qb.topology_label));
    window.set_quick_boost_status_text(SharedString::from(&qb.status_text));
    window.set_active_game_label(SharedString::from(&qb.active_game_label));
    window.set_throttled_apps_count(qb.throttled_apps_count as i32);
}

fn apply_advisor_report_to_window(window: &MainWindow, report: &backend::FpsAdvisorReport) {
    let items: Vec<AdvisorCheckItem> = report
        .findings
        .iter()
        .map(|f| AdvisorCheckItem {
            id: SharedString::from(&f.id),
            category: SharedString::from(&f.category),
            title: SharedString::from(&f.title),
            value_text: SharedString::from(&f.value_text),
            detail: SharedString::from(&f.detail),
            severity: SharedString::from(f.severity.as_str()),
            action_id: SharedString::from(&f.action_id),
            action_label: SharedString::from(&f.action_label),
        })
        .collect();
    let current = window.get_advisor_items();
    if let Err(items) = sync_keyed_vec_model(&current, items, |i| i.id.as_str()) {
        window.set_advisor_items(ModelRc::new(VecModel::from(items)));
    }
    window.set_advisor_warn_count(report.warn_count as i32);
    window.set_advisor_summary_badge(SharedString::from(&report.summary_badge));
}

fn apply_appcompat_rules_to_window(
    window: &MainWindow,
    rules: &[backend::storage_input::AppCompatGameRule],
) {
    let items: Vec<AppCompatRuleItem> = rules
        .iter()
        .map(|r| AppCompatRuleItem {
            exe_path: SharedString::from(&r.exe_path),
            exe_name: SharedString::from(&r.exe_name),
            disable_fse: r.disable_fse,
            high_dpi: r.high_dpi,
        })
        .collect();
    let current = window.get_appcompat_rules();
    if let Err(items) = sync_keyed_vec_model(&current, items, |r| r.exe_path.as_str()) {
        window.set_appcompat_rules(ModelRc::new(VecModel::from(items)));
    }
}

fn apply_jitter_probe_to_window(
    window: &MainWindow,
    probe: &backend::TimerDpcProbeResult,
    lang: AppLanguage,
) {
    window.set_jitter_timer_res_text(SharedString::from(probe.format_timer_res(lang)));
    window.set_jitter_overshoot_text(SharedString::from(probe.format_overshoot(lang)));
    window.set_jitter_p99_text(SharedString::from(probe.format_p99_jitter(lang)));
    window.set_jitter_dpc_pct_text(SharedString::from(probe.format_dpc_pct()));
}

fn apply_bench_slots_to_window(
    window: &MainWindow,
    slot_a: Option<&backend::FrameBenchStats>,
    slot_b: Option<&backend::FrameBenchStats>,
    lang: AppLanguage,
) {
    if let Some(a) = slot_a {
        window.set_bench_a_avg_fps(SharedString::from(a.format_avg_fps()));
        window.set_bench_a_low1_fps(SharedString::from(a.format_low_1_fps()));
        window.set_bench_a_low01_fps(SharedString::from(a.format_low_0_1_fps()));
        window.set_bench_a_p99_ms(SharedString::from(a.format_p99_ms(lang)));
    } else {
        window.set_bench_a_avg_fps(SharedString::from("—"));
        window.set_bench_a_low1_fps(SharedString::from("—"));
        window.set_bench_a_low01_fps(SharedString::from("—"));
        window.set_bench_a_p99_ms(SharedString::from("—"));
    }
    if let Some(b) = slot_b {
        window.set_bench_b_avg_fps(SharedString::from(b.format_avg_fps()));
        window.set_bench_b_low1_fps(SharedString::from(b.format_low_1_fps()));
        window.set_bench_b_low01_fps(SharedString::from(b.format_low_0_1_fps()));
        window.set_bench_b_p99_ms(SharedString::from(b.format_p99_ms(lang)));
    } else {
        window.set_bench_b_avg_fps(SharedString::from("—"));
        window.set_bench_b_low1_fps(SharedString::from("—"));
        window.set_bench_b_low01_fps(SharedString::from("—"));
        window.set_bench_b_p99_ms(SharedString::from("—"));
    }
    if let (Some(a), Some(b)) = (slot_a, slot_b) {
        let cmp = backend::compare_ab_runs(a, b, lang);
        window.set_bench_delta_summary(SharedString::from(cmp.summary));
        window.set_bench_delta_positive(cmp.is_positive);
    } else {
        window.set_bench_delta_summary(SharedString::default());
        window.set_bench_delta_positive(true);
    }
}

fn populate_demo_fps_lab(state: &mut UiAppState, window: &MainWindow, lang: AppLanguage) {
    let qb = backend::build_demo_quick_boost_status(lang);
    apply_quick_boost_status_to_window(window, &qb);
    state.last_quick_boost_status = Some(qb);

    let report = backend::build_demo_fps_advisor_report(lang);
    apply_advisor_report_to_window(window, &report);
    state.last_advisor_report = Some(report);
    state.advisor_scanned_once = true;

    window.set_irq_layout_summary(SharedString::from(backend::build_demo_irq_layout_summary(
        lang,
    )));
    if window.get_custom_games_summary().is_empty() {
        window.set_custom_games_summary(SharedString::from("cs2, valorant, apex"));
    }
    window.set_raw_mouse_1to1(true);
    apply_appcompat_rules_to_window(window, &backend::storage_input::build_demo_appcompat_rules());

    let probe = backend::build_demo_timer_dpc_probe(true);
    apply_jitter_probe_to_window(window, &probe, lang);
    state.last_jitter_probe = Some(probe);

    let slot_a = backend::build_demo_frame_bench_stats(false);
    let slot_b = backend::build_demo_frame_bench_stats(true);
    apply_bench_slots_to_window(window, Some(&slot_a), Some(&slot_b), lang);
    state.bench_slot_a = Some(slot_a);
    state.bench_slot_b = Some(slot_b);
    window.set_bench_duration_secs(state.bench_duration_secs as i32);
    window.set_bench_status_text(SharedString::from(backend::tr(
        lang,
        "Demo A/B benchmark loaded (DXGI · CS2)",
        "Демо A/B бенчмарк загружен (DXGI · CS2)",
    )));
}

fn apply_tuning_to_window(window: &MainWindow, cfg: &TuningConfig) {
    window.set_auto_lock_timer_in_gaming(cfg.auto_lock_timer_in_gaming);
    window.set_auto_purge_ram_in_gaming(cfg.auto_purge_ram_in_gaming);
    window.set_auto_purge_ram_threshold_mb(cfg.auto_purge_ram_threshold_mb as i32);
    window.set_quick_boost_auto_watch(cfg.quick_boost_auto_watch);
    window.set_eco_qos_throttle_enabled(cfg.eco_qos_throttle_enabled);
    window.set_custom_games_summary(SharedString::from(cfg.custom_games.join(", ")));
    window.set_irq_affinity_enabled(cfg.irq_affinity_enabled);
    window.set_usb_selective_suspend_off(cfg.usb_selective_suspend_off);
    window.set_nvme_latency_off(cfg.nvme_latency_off);
    window.set_memory_compression_off_32gb(cfg.memory_compression_off_32gb);
    window.set_nvidia_shader_cache_10gb(cfg.nvidia_shader_cache_10gb);
}

fn apply_autostart_to_window(window: &MainWindow, st: &AutostartStatus) {
    window.set_autostart_enabled(st.enabled);
    window.set_autostart_start_in_tray(st.start_in_tray);
    window.set_autostart_path_mismatch(st.task_exists && !st.path_matches);
    window.set_autostart_warning(SharedString::from(st.warning.as_deref().unwrap_or("")));
}

fn apply_language_change(
    state: &mut UiAppState,
    window: &MainWindow,
    lang_flag: &AtomicBool,
    new_lang: AppLanguage,
) {
    if state.theme_prefs.language == new_lang {
        return;
    }
    state.theme_prefs.set_language(new_lang);
    lang_flag.store(new_lang.is_en(), Ordering::SeqCst);
    let save_res = if state.demo_mode {
        Ok(PathBuf::new())
    } else {
        state.theme_prefs.save_to_runtime(&state.runtime_root)
    };
    apply_language_to_window(window, new_lang);
    refresh_update_status_text(state, window);
    refresh_processes_model(state, window);
    refresh_services_model(state, window);
    if state.demo_mode {
        let demo_st = backend::build_demo_system_status(new_lang);
        apply_status_to_window_lang(window, &demo_st, new_lang);
        window.set_timer_locked(true);
        apply_ram_breakdown_to_window_lang(window, &backend::build_demo_ram_breakdown(), new_lang);
        populate_demo_fps_lab(state, window, new_lang);
    } else {
        if let Ok(st_now) = backend::read_system_status_sync_lang(new_lang) {
            apply_status_to_window_lang(window, &st_now, new_lang);
        }
        window.set_irq_layout_summary(SharedString::from(backend::preview_irq_layout_summary(
            new_lang,
        )));
        let qb = backend::query_quick_boost_status(&state.runtime_root, new_lang);
        apply_quick_boost_status_to_window(window, &qb);
        state.last_quick_boost_status = Some(qb);
        if let Some(ref probe) = state.last_jitter_probe {
            apply_jitter_probe_to_window(window, probe, new_lang);
        }
        apply_bench_slots_to_window(
            window,
            state.bench_slot_a.as_ref(),
            state.bench_slot_b.as_ref(),
            new_lang,
        );
        if should_poll_live_ram(
            true,
            window.window().is_minimized(),
            window.get_mini_hud(),
            window.get_active_tab(),
        ) {
            if let Some(bd) = backend::query_ram_breakdown_sync() {
                apply_ram_breakdown_to_window_lang(window, &bd, new_lang);
            }
        }
    }
    state.push_log(
        window,
        "info",
        backend::tr(
            new_lang,
            "Interface language switched to English (EN).",
            "Язык интерфейса переключён на русский (RU).",
        ),
    );
    if let Err(e) = save_res {
        state.push_log(window, "warn", e);
    }
}

pub fn run_native_app() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let launch_opts = backend::parse_launch_args(&raw_args);
    let start_in_tray = launch_opts.start_in_tray;
    let demo_mode = launch_opts.demo_mode;
    START_IN_TRAY.store(start_in_tray, Ordering::SeqCst);
    DEMO_MODE.store(demo_mode, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    if !demo_mode && !backend::win_hw::is_current_process_elevated() {
        let elev_lang = launch_opts
            .lang_override
            .unwrap_or_else(detect_system_language);
        match backend::win_hw::relaunch_self_elevated(&raw_args, start_in_tray, elev_lang) {
            Ok(()) | Err(backend::win_hw::SelfElevationError::Cancelled) => return,
            Err(backend::win_hw::SelfElevationError::Failed(msg)) => {
                let title = backend::tr(
                    elev_lang,
                    "Ultra Gaming Mode — Administrator Required",
                    "Ultra Gaming Mode — Требуются права администратора",
                );
                backend::win_hw::show_error_message_box(title, &msg);
                return;
            }
        }
    }

    #[cfg(target_os = "windows")]
    let _single_instance_guard = match backend::win_hw::acquire_single_instance_or_wake_for_mode(
        !start_in_tray,
        demo_mode,
    ) {
        Some(h) => h,
        None => return,
    };

    let (runtime_root, demo_read_root, mut theme_prefs, initial_tuning, initial_mode) = if demo_mode {
        let ro_root = backend::resolve_demo_read_only_root();
        let prefs = ThemePreferences::load_readonly(ro_root.as_deref());
        let tuning = ro_root
            .as_deref()
            .map(backend::load_tuning_from_disk)
            .unwrap_or_default();
        (
            ro_root.clone().unwrap_or_default(),
            ro_root,
            prefs,
            tuning,
            "Gaming".to_string(),
        )
    } else {
        let root = backend::get_workspace_root();
        let prefs = ThemePreferences::load_from_runtime(&root);
        #[cfg(target_os = "windows")]
        if backend::win_hw::is_current_process_elevated() {
            let wl = backend::read_gaming_whitelist_svcs(&root);
            let gpu_v = backend::detect_gaming_gpu_vendor();
            let (bl_p, prot_p) = backend::read_process_lists_from_root(&root)
                .map(|p| (p.blacklist_processes, p.protected_startup_names))
                .unwrap_or_default();
            let _ = backend::state_engine::handle_watchdog_boot_native(
                &root,
                gpu_v,
                &wl,
                &bl_p,
                &prot_p,
                false,
                prefs.language,
            );
            backend::invalidate_active_state_cache();
        }
        let tuning = backend::load_tuning_from_disk(&root);
        let mode = backend::read_current_mode_fast(&root);
        if mode == "Gaming" && tuning.auto_lock_timer_in_gaming {
            let _ = backend::timer::lock_timer_resolution_05ms();
        }
        (root, None, prefs, tuning, mode)
    };

    if let Some(lang) = launch_opts.lang_override {
        theme_prefs.set_language(lang);
    }
    if let Some(ref raw_theme) = launch_opts.theme_override {
        if let Some(id) = ThemeId::parse(raw_theme) {
            theme_prefs.select_theme(id);
        }
    }
    if let Some(hud) = launch_opts.hud_override {
        theme_prefs.set_hud_mode(hud);
    }

    let active_lang = theme_prefs.language;
    let current_lang = Arc::new(AtomicBool::new(active_lang.is_en()));

    let window = MainWindow::new().expect("Не удалось инициализировать нативное окно Slint");
    window.set_logs(ModelRc::new(VecModel::from(Vec::<LogRowItem>::new())));
    window.set_demo_mode(demo_mode);
    window.set_show_star_banner(theme_prefs.should_show_star_banner(demo_mode));
    window.set_app_version(SharedString::from(APP_VERSION));
    window.set_latest_version(SharedString::from(APP_VERSION));
    window.set_update_status_text(SharedString::from(default_update_status_text(active_lang)));
    apply_fonts_to_window(&window);
    apply_ui_prefs_to_window(&window, &theme_prefs);
    apply_tuning_to_window(&window, &initial_tuning);

    let (init_procs_snap, init_svcs_lists) = if demo_mode {
        let demo_status = backend::build_demo_system_status(active_lang);
        apply_status_to_window_lang(&window, &demo_status, active_lang);
        window.set_timer_locked(true);
        apply_ram_breakdown_to_window_lang(
            &window,
            &backend::build_demo_ram_breakdown(),
            active_lang,
        );
        apply_autostart_to_window(
            &window,
            &AutostartStatus {
                enabled: true,
                start_in_tray: true,
                task_exists: true,
                path_matches: true,
                is_elevated_task: true,
                current_exe_path: String::new(),
                registered_command: None,
                is_admin_session: true,
                warning: None,
            },
        );
        (
            Some(backend::build_demo_processes_snapshot(demo_read_root.as_deref())),
            Some(backend::build_demo_services_lists(demo_read_root.as_deref())),
        )
    } else {
        let (init_disabled_services, init_disabled_processes) =
            backend::compute_initial_disabled_counts(&runtime_root);
        window.set_disabled_services_count(init_disabled_services as i32);
        window.set_disabled_processes_count(init_disabled_processes as i32);
        if let Ok(st) = backend::read_system_status_sync_lang(active_lang) {
            apply_status_to_window_lang(&window, &st, active_lang);
        }
        (None, None)
    };

    if let Some(tab_idx) = launch_opts.tab_override {
        window.set_active_tab(tab_idx);
    }

    let window_visible = Arc::new(AtomicBool::new(!start_in_tray));
    let ram_poll_running = Arc::new(AtomicBool::new(false));
    let was_iconic_hint = Arc::new(AtomicBool::new(false));
    let ram_poll_timer = Rc::new(slint::Timer::default());
    let sync_ram_polling = {
        let ram_poll_timer = ram_poll_timer.clone();
        let window_visible = window_visible.clone();
        let ram_poll_running = ram_poll_running.clone();
        let was_iconic_hint = was_iconic_hint.clone();
        let lang_flag = current_lang.clone();
        move |w: &MainWindow| {
            let vis = window_visible.load(Ordering::SeqCst);
            let is_min = w.window().is_minimized();
            if !should_poll_live_ram_with_mode(
                vis,
                is_min,
                w.get_mini_hud(),
                w.get_active_tab(),
                demo_mode,
            ) {
                if ram_poll_timer.running() {
                    ram_poll_timer.stop();
                }
                ram_poll_running.store(false, Ordering::SeqCst);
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
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(true, Ordering::SeqCst);
                return;
            }
            if !ram_poll_timer.running() {
                if let Some(bd) = backend::query_ram_breakdown_sync() {
                    apply_ram_breakdown_to_window_lang(w, &bd, lang_from_flag(&lang_flag));
                }
                let weak_t = w.as_weak();
                let timer_inner = ram_poll_timer.clone();
                let vis_t = window_visible.clone();
                let running_t = ram_poll_running.clone();
                let iconic_t = was_iconic_hint.clone();
                let lang_t = lang_flag.clone();
                running_t.store(true, Ordering::SeqCst);
                ram_poll_timer.start(
                    slint::TimerMode::Repeated,
                    std::time::Duration::from_millis(1500),
                    move || {
                        let Some(w_tick) = weak_t.upgrade() else {
                            timer_inner.stop();
                            running_t.store(false, Ordering::SeqCst);
                            return;
                        };
                        let os_max = w_tick.window().is_maximized();
                        if os_max != w_tick.get_is_maximized() {
                            w_tick.set_is_maximized(os_max);
                        }
                        let vis_now = vis_t.load(Ordering::SeqCst);
                        let min_now = w_tick.window().is_minimized();
                        #[cfg(target_os = "windows")]
                        let hw_now = extract_window_hwnd(&w_tick)
                            .map(backend::win_hw::is_window_visible_non_iconic)
                            .unwrap_or(true);
                        #[cfg(not(target_os = "windows"))]
                        let hw_now = true;
                        if !should_poll_live_ram_with_mode(
                            vis_now,
                            min_now,
                            w_tick.get_mini_hud(),
                            w_tick.get_active_tab(),
                            demo_mode,
                        ) || !hw_now
                        {
                            timer_inner.stop();
                            running_t.store(false, Ordering::SeqCst);
                            if vis_now && (min_now || !hw_now) {
                                iconic_t.store(true, Ordering::SeqCst);
                            }
                            return;
                        }
                        if let Some(bd) = backend::query_ram_breakdown_sync() {
                            apply_ram_breakdown_to_window_lang(
                                &w_tick,
                                &bd,
                                lang_from_flag(&lang_t),
                            );
                        }
                    },
                );
            }
        }
    };

    let session_started_at = if !demo_mode && (initial_mode == "Gaming" || initial_mode == "Armed") {
        Some(std::time::Instant::now())
    } else {
        None
    };

    let state = Arc::new(Mutex::new(UiAppState {
        runtime_root: runtime_root.clone(),
        demo_mode,
        demo_read_root: demo_read_root.clone(),
        theme_prefs,
        saved_full_size: None,
        tuning: initial_tuning,
        latest_update_info: None,
        processes_snap: init_procs_snap,
        services_lists: init_svcs_lists,
        session_started_at,
        last_session_duration_secs: None,
        clean_rollback_done: false,
        loading_processes: false,
        loading_services: false,
        toggling_autostart: false,
        cleaning_ram: false,
        process_filter: "all".to_string(),
        process_search: String::new(),
        process_show_os_core: false,
        service_filter: "all".to_string(),
        service_search: String::new(),
        services_search_cache: Vec::new(),
        logs: Vec::new(),
        advisor_scanned_once: false,
        last_advisor_report: None,
        last_quick_boost_status: None,
        last_jitter_probe: None,
        bench_duration_secs: 15,
        bench_slot_a: None,
        bench_slot_b: None,
        bench_cancel_flag: Arc::new(AtomicBool::new(false)),
    }));

    {
        let mut st = state.lock().unwrap();
        let theme_name = get_theme_by_id(theme_prefs.theme).display_name(active_lang);
        let init_msg = match (demo_mode, active_lang) {
            (true, AppLanguage::En) => format!(
                "Native Slint UI initialized in DEMO mode (v{}, theme \"{}\", system changes disabled).",
                APP_VERSION, theme_name
            ),
            (true, AppLanguage::Ru) => format!(
                "Нативный интерфейс Slint инициализирован в ДЕМО-РЕЖИМЕ (v{}, тема «{}», системные изменения отключены).",
                APP_VERSION, theme_name
            ),
            (false, AppLanguage::En) => format!(
                "Native Slint UI initialized (v{}, theme \"{}\", AAA pipeline).",
                APP_VERSION, theme_name
            ),
            (false, AppLanguage::Ru) => format!(
                "Нативный интерфейс Slint инициализирован (v{}, тема «{}», профиль AAA).",
                APP_VERSION, theme_name
            ),
        };
        st.push_log(&window, "info", init_msg);
        if demo_mode {
            refresh_processes_model(&mut st, &window);
            refresh_services_model(&mut st, &window);
            populate_demo_fps_lab(&mut st, &window, active_lang);
        } else {
            window.set_bench_duration_secs(st.bench_duration_secs as i32);
            for (lvl, msg) in backend::take_startup_migration_logs() {
                st.push_log(&window, &lvl, msg);
            }
        }
    }

    let toast_timer = Rc::new(slint::Timer::default());
    let show_toast = {
        let weak = window.as_weak();
        let toast_timer = toast_timer.clone();
        move |msg: &str, is_error: bool| {
            if let Some(w) = weak.upgrade() {
                w.set_toast_is_error(is_error);
                w.set_toast_text(SharedString::from(msg));
            }
            toast_timer.stop();
            let weak_clear = weak.clone();
            toast_timer.start(
                slint::TimerMode::SingleShot,
                std::time::Duration::from_millis(3500),
                move || {
                    if let Some(w) = weak_clear.upgrade() {
                        w.set_toast_text(SharedString::default());
                        w.set_toast_is_error(false);
                    }
                },
            );
        }
    };
    UI_TOAST_HOOK.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(show_toast.clone()));
    });

    let reject_if_demo = {
        let state = state.clone();
        let show_toast = show_toast.clone();
        move |w: &MainWindow| -> bool {
            if !demo_mode {
                return false;
            }
            let mut st = state.lock().unwrap();
            let msg = backend::tr(
                st.lang(),
                "Demo mode: system changes are disabled",
                "Демо-режим: системные изменения отключены",
            );
            show_toast(msg, false);
            st.push_log(w, "info", msg);
            true
        }
    };

    // Initialize event-driven native system tray on UI thread (with slow backoff only if Explorer taskbar is not ready at logon)
    let (tray_tx, tray_rx) = mpsc::channel::<TrayCommand>();
    let tray_rx = Arc::new(Mutex::new(tray_rx));
    let (tray_tip_tx, tray_tip_rx) = mpsc::channel::<(String, String)>();
    let tray_tip_rx = Arc::new(Mutex::new(tray_tip_rx));
    let ui_mode_busy = Arc::new(AtomicBool::new(false));
    let wake_pending = Arc::new(AtomicBool::new(false));
    let wake_tray_ui: Arc<dyn Fn() + Send + Sync> = {
        let wake_pending = wake_pending.clone();
        Arc::new(move || {
            if wake_pending
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let wp = wake_pending.clone();
                let res = slint::invoke_from_event_loop(move || {
                    wp.store(false, Ordering::SeqCst);
                    let drain =
                        UI_TRAY_HOOKS.with(|slot| slot.borrow().as_ref().map(|h| h.drain.clone()));
                    if let Some(drain_fn) = drain {
                        drain_fn();
                    }
                });
                if res.is_err() {
                    wake_pending.store(false, Ordering::SeqCst);
                }
            }
        })
    };
    let initial_tray_snap = TrayStateSnapshot {
        mode: initial_mode.clone(),
        timer_locked: if demo_mode {
            true
        } else {
            TIMER_LOCKED.load(Ordering::SeqCst)
        },
        mode_action_busy: ui_mode_busy.load(Ordering::SeqCst)
            || MODE_ACTION_BUSY.load(Ordering::SeqCst),
        lang: active_lang,
    };
    let initial_tray = match TrayController::new(
        &initial_tray_snap,
        tray_tx.clone(),
        Some(wake_tray_ui.clone()),
    ) {
        Ok(ctrl) => Some(ctrl),
        Err(e) => {
            let warn_msg = match active_lang {
                AppLanguage::En => format!(
                    "System tray is currently unavailable ({}); retrying automatically.",
                    e
                ),
                AppLanguage::Ru => format!(
                    "Системный трей пока недоступен ({}); повторная инициализация выполнится автоматически.",
                    e
                ),
            };
            state.lock().unwrap().push_log(&window, "warn", warn_msg);
            None
        }
    };
    let tray_controller = Rc::new(RefCell::new(initial_tray));

    let sync_tray: Rc<dyn Fn() -> bool> = {
        let tray_controller = tray_controller.clone();
        let tray_tx = tray_tx.clone();
        let wake_tray_ui = wake_tray_ui.clone();
        let runtime_root = runtime_root.clone();
        let lang_flag = current_lang.clone();
        let ui_mode_busy = ui_mode_busy.clone();
        Rc::new(move || -> bool {
            let mode = if demo_mode {
                "Gaming".to_string()
            } else {
                backend::read_current_mode_fast(&runtime_root)
            };
            let snap = TrayStateSnapshot {
                mode,
                timer_locked: if demo_mode {
                    true
                } else {
                    TIMER_LOCKED.load(Ordering::SeqCst)
                },
                mode_action_busy: ui_mode_busy.load(Ordering::SeqCst)
                    || MODE_ACTION_BUSY.load(Ordering::SeqCst),
                lang: lang_from_flag(&lang_flag),
            };
            let mut borrow = tray_controller.borrow_mut();
            if let Some(ref ctrl) = *borrow {
                ctrl.sync_state(&snap);
                true
            } else if let Ok(ctrl) =
                TrayController::new(&snap, tray_tx.clone(), Some(wake_tray_ui.clone()))
            {
                *borrow = Some(ctrl);
                true
            } else {
                false
            }
        })
    };

    let tray_tip_reset_timer = Rc::new(slint::Timer::default());
    let schedule_tray_tip_reset = {
        let tray_tip_reset_timer = tray_tip_reset_timer.clone();
        let sync_tray = sync_tray.clone();
        move || {
            tray_tip_reset_timer.stop();
            let sync_inner = sync_tray.clone();
            tray_tip_reset_timer.start(
                slint::TimerMode::SingleShot,
                std::time::Duration::from_millis(6050),
                move || {
                    let _ = sync_inner();
                },
            );
        }
    };

    let tray_retry_timer = Rc::new(slint::Timer::default());
    if tray_controller.borrow().is_none() {
        let retry_timer = tray_retry_timer.clone();
        let sync_retry = sync_tray.clone();
        tray_retry_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(5),
            move || {
                if sync_retry() {
                    retry_timer.stop();
                }
            },
        );
    }

    // Intercept window close button -> hide to tray ONLY if tray icon exists; otherwise exit cleanly
    {
        let weak = window.as_weak();
        let sync_tray = sync_tray.clone();
        let window_visible = window_visible.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        let ram_poll_running = ram_poll_running.clone();
        let was_iconic_hint = was_iconic_hint.clone();
        window.window().on_close_requested(move || {
            if ALLOW_APP_EXIT.load(Ordering::SeqCst) {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(false, Ordering::SeqCst);
                slint::CloseRequestResponse::HideWindow
            } else if sync_tray() {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(false, Ordering::SeqCst);
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                    sync_ram_polling(&w);
                }
                slint::CloseRequestResponse::KeepWindowShown
            } else {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(false, Ordering::SeqCst);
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
        let ram_poll_running = ram_poll_running.clone();
        let was_iconic_hint = was_iconic_hint.clone();
        window.on_minimize_window(move || {
            if let Some(w) = weak.upgrade() {
                w.window().set_minimized(true);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(true, Ordering::SeqCst);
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
        let ram_poll_running = ram_poll_running.clone();
        let was_iconic_hint = was_iconic_hint.clone();
        window.on_close_to_tray(move || {
            if sync_tray() {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(false, Ordering::SeqCst);
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                    sync_ram_polling(&w);
                }
            } else {
                window_visible.store(false, Ordering::SeqCst);
                ram_poll_timer.stop();
                ram_poll_running.store(false, Ordering::SeqCst);
                was_iconic_hint.store(false, Ordering::SeqCst);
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
                let lang = st.lang();
                let enabled = st.theme_prefs.toggle_hud_mode();
                let save_res = if st.demo_mode {
                    Ok(PathBuf::new())
                } else {
                    st.theme_prefs.save_to_runtime(&st.runtime_root)
                };
                w.global::<ThemeTokens>().set_hud_mode(enabled);
                w.set_hud_mode(enabled);
                let theme = get_theme_by_id(st.theme_prefs.theme);
                sync_window_dwm_chrome_with_options(&w, theme, enabled || w.get_mini_hud());
                st.push_log(
                    &w,
                    "info",
                    match (enabled, lang) {
                        (true, AppLanguage::En) => "Tactical HUD style: Enabled.",
                        (false, AppLanguage::En) => "Tactical HUD style: Disabled.",
                        (true, AppLanguage::Ru) => "Тактический стиль HUD: Включён.",
                        (false, AppLanguage::Ru) => "Тактический стиль HUD: Отключён.",
                    },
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
                let (theme, lang) = {
                    let mut st = state.lock().unwrap();
                    if cur_size.width >= 800 && cur_size.height >= 500 {
                        st.saved_full_size = Some(cur_size);
                    }
                    (get_theme_by_id(st.theme_prefs.theme), st.lang())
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
                if demo_mode {
                    apply_ram_breakdown_to_window_lang(
                        &w,
                        &backend::build_demo_ram_breakdown(),
                        lang,
                    );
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

    // Theme Polarity Smart Toggle, 4x2 Grid Theme Selection & Bilingual RU/EN Switching
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_toggle_theme_polarity(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let next_id = st.theme_prefs.toggle_polarity();
                let save_res = if st.demo_mode {
                    Ok(PathBuf::new())
                } else {
                    st.theme_prefs.save_to_runtime(&st.runtime_root)
                };
                apply_ui_prefs_to_window(&w, &st.theme_prefs);
                let name = get_theme_by_id(next_id).display_name(lang);
                let msg = match lang {
                    AppLanguage::En => format!("Switched UI theme: \"{}\".", name),
                    AppLanguage::Ru => format!("Переключена тема оформления: «{}».", name),
                };
                st.push_log(&w, "info", msg);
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
                    if st.theme_prefs.theme == id {
                        return;
                    }
                    let lang = st.lang();
                    st.theme_prefs.select_theme(id);
                    let save_res = if st.demo_mode {
                        Ok(PathBuf::new())
                    } else {
                        st.theme_prefs.save_to_runtime(&st.runtime_root)
                    };
                    apply_ui_prefs_to_window(&w, &st.theme_prefs);
                    let name = get_theme_by_id(id).display_name(lang);
                    let msg = match lang {
                        AppLanguage::En => format!("Selected UI theme: \"{}\".", name),
                        AppLanguage::Ru => format!("Выбрана тема оформления: «{}».", name),
                    };
                    st.push_log(&w, "info", msg);
                    if let Err(e) = save_res {
                        st.push_log(&w, "warn", e);
                    }
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let lang_flag = current_lang.clone();
        let sync_tray = sync_tray.clone();
        window.on_toggle_language(move || {
            if let Some(w) = weak.upgrade() {
                let next_lang = {
                    let mut st = state.lock().unwrap();
                    let next = st.lang().toggle();
                    apply_language_change(&mut st, &w, &lang_flag, next);
                    next
                };
                let _ = sync_tray();
                if !demo_mode && w.get_active_tab() == 3 {
                    let weak_bg = weak.clone();
                    std::thread::spawn(move || {
                        if let Ok(auto_st) = backend::get_autostart_status_sync_lang(next_lang) {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w_ui) = weak_bg.upgrade() {
                                    apply_autostart_to_window(&w_ui, &auto_st);
                                }
                            });
                        }
                    });
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let lang_flag = current_lang.clone();
        let sync_tray = sync_tray.clone();
        window.on_select_language(move |raw_lang| {
            let Some(next_lang) = AppLanguage::parse(raw_lang.as_str()) else {
                return;
            };
            if let Some(w) = weak.upgrade() {
                {
                    let mut st = state.lock().unwrap();
                    apply_language_change(&mut st, &w, &lang_flag, next_lang);
                }
                let _ = sync_tray();
                if !demo_mode && w.get_active_tab() == 3 {
                    let weak_bg = weak.clone();
                    std::thread::spawn(move || {
                        if let Ok(auto_st) = backend::get_autostart_status_sync_lang(next_lang) {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w_ui) = weak_bg.upgrade() {
                                    apply_autostart_to_window(&w_ui, &auto_st);
                                }
                            });
                        }
                    });
                }
            }
        });
    }

    // Helper to refresh processes asynchronously without blocking UI thread
    let spawn_processes_refresh = {
        let weak = window.as_weak();
        let state = state.clone();
        move || {
            if demo_mode {
                if let Some(w) = weak.upgrade() {
                    let mut st = state.lock().unwrap();
                    let ro = st.demo_read_root.clone();
                    st.processes_snap = Some(backend::build_demo_processes_snapshot(ro.as_deref()));
                    refresh_processes_model(&mut st, &w);
                }
                return;
            }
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
            if demo_mode {
                if let Some(w) = weak.upgrade() {
                    let mut st = state.lock().unwrap();
                    let ro = st.demo_read_root.clone();
                    st.services_lists = Some(backend::build_demo_services_lists(ro.as_deref()));
                    st.services_search_cache.clear();
                    refresh_services_model(&mut st, &w);
                }
                return;
            }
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
                                st.services_search_cache.clear();
                                refresh_services_model(&mut st, &w);
                            }
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                });
            });
        }
    };

    // Helper to refresh FPS Advisor asynchronously without blocking UI thread
    let spawn_scan_fps_advisor = {
        let weak = window.as_weak();
        let state = state.clone();
        move || {
            let lang = state.lock().unwrap().lang();
            if demo_mode {
                if let Some(w) = weak.upgrade() {
                    let report = backend::build_demo_fps_advisor_report(lang);
                    apply_advisor_report_to_window(&w, &report);
                    let mut st = state.lock().unwrap();
                    st.last_advisor_report = Some(report);
                    st.advisor_scanned_once = true;
                }
                return;
            }
            if let Some(w) = weak.upgrade() {
                if w.get_advisor_scanning() {
                    return;
                }
                w.set_advisor_scanning(true);
            }
            {
                let mut st = state.lock().unwrap();
                st.advisor_scanned_once = true;
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let report = backend::scan_fps_advisor_native(lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_advisor_scanning(false);
                        apply_advisor_report_to_window(&w, &report);
                        let mut st = state_bg.lock().unwrap();
                        st.last_advisor_report = Some(report);
                    }
                });
            });
        }
    };

    // Optional Quick Boost auto-watch timer (3s interval, ONLY running when quick_boost_auto_watch == true)
    let auto_watch_timer = Rc::new(slint::Timer::default());
    let auto_watch_busy = Arc::new(AtomicBool::new(false));
    let sync_auto_watch_timer = {
        let weak = window.as_weak();
        let state = state.clone();
        let auto_watch_timer = auto_watch_timer.clone();
        let auto_watch_busy = auto_watch_busy.clone();
        move || {
            let enabled = !demo_mode && state.lock().unwrap().tuning.quick_boost_auto_watch;
            if !enabled {
                if auto_watch_timer.running() {
                    auto_watch_timer.stop();
                }
                return;
            }
            if auto_watch_timer.running() {
                return;
            }
            let weak_t = weak.clone();
            let state_t = state.clone();
            let busy_t = auto_watch_busy.clone();
            let timer_inner = auto_watch_timer.clone();
            auto_watch_timer.start(
                slint::TimerMode::Repeated,
                std::time::Duration::from_secs(3),
                move || {
                    let Some(w_tick) = weak_t.upgrade() else {
                        timer_inner.stop();
                        return;
                    };
                    if ALLOW_APP_EXIT.load(Ordering::SeqCst) {
                        timer_inner.stop();
                        return;
                    }
                    if busy_t
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_err()
                    {
                        return;
                    }
                    let (root, opts, lang) = {
                        let st = state_t.lock().unwrap();
                        (
                            st.runtime_root.clone(),
                            quick_boost_options_from_tuning(&st.tuning),
                            st.lang(),
                        )
                    };
                    let mode_now = w_tick.get_mode().to_string();
                    let gaming_active = mode_now == "Gaming" || mode_now == "Armed";
                    let weak_bg = weak_t.clone();
                    let state_bg = state_t.clone();
                    let busy_bg = busy_t.clone();
                    std::thread::spawn(move || {
                        let qb = backend::poll_auto_watch_tick_native(
                            &root,
                            &opts,
                            gaming_active,
                            lang,
                        );
                        busy_bg.store(false, Ordering::SeqCst);
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w_ui) = weak_bg.upgrade() {
                                apply_quick_boost_status_to_window(&w_ui, &qb);
                                state_bg.lock().unwrap().last_quick_boost_status = Some(qb);
                            }
                        });
                    });
                },
            );
        }
    };

    // Populate initial live FPS Lab metadata off the UI thread so startup stays instant
    if !demo_mode {
        let weak_init = window.as_weak();
        let state_init = state.clone();
        let root_init = runtime_root.clone();
        let lang_init = active_lang;
        std::thread::spawn(move || {
            let qb = backend::query_quick_boost_status(&root_init, lang_init);
            let irq_summary = backend::preview_irq_layout_summary(lang_init);
            let raw_mouse = backend::storage_input::query_raw_mouse_1to1_active();
            let rules = backend::storage_input::list_per_game_appcompat_rules_native();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak_init.upgrade() {
                    apply_quick_boost_status_to_window(&w, &qb);
                    w.set_irq_layout_summary(SharedString::from(irq_summary));
                    w.set_raw_mouse_1to1(raw_mouse);
                    apply_appcompat_rules_to_window(&w, &rules);
                    state_init.lock().unwrap().last_quick_boost_status = Some(qb);
                }
            });
        });
        sync_auto_watch_timer();
    }

    // Lazy load processes, services, autostart & FPS Advisor when switching tabs + sync RAM bar polling
    {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_processes_refresh = spawn_processes_refresh.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        let spawn_scan_fps_advisor = spawn_scan_fps_advisor.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        let lang_flag = current_lang.clone();
        window.on_tab_selected(move |tab_idx| {
            if let Some(w) = weak.upgrade() {
                let os_max = w.window().is_maximized();
                if os_max != w.get_is_maximized() {
                    w.set_is_maximized(os_max);
                }
                sync_ram_polling(&w);
            }
            if demo_mode {
                return;
            }
            let (need_procs, need_svcs, need_advisor) = {
                let st = state.lock().unwrap();
                (
                    tab_idx == 1 && st.processes_snap.is_none() && !st.loading_processes,
                    tab_idx == 2 && st.services_lists.is_none() && !st.loading_services,
                    tab_idx == 5 && !st.advisor_scanned_once,
                )
            };
            if need_procs {
                spawn_processes_refresh();
            } else if need_svcs {
                spawn_services_refresh();
            } else if need_advisor {
                spawn_scan_fps_advisor();
            } else if tab_idx == 3 {
                let weak_bg = weak.clone();
                let lang_now = lang_from_flag(&lang_flag);
                std::thread::spawn(move || {
                    if let Ok(auto_st) = backend::get_autostart_status_sync_lang(lang_now) {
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
        let ui_mode_busy = ui_mode_busy.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_mode(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) || w.get_is_busy() {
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
            ui_mode_busy.store(true, Ordering::SeqCst);
            let _ = sync_tray();
            let (lang, root) = {
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let msg = match (action, lang) {
                    ("Enable", AppLanguage::En) => "Enabling AAA Gaming Mode…",
                    ("Enable", AppLanguage::Ru) => "Включение игрового режима AAA…",
                    (_, AppLanguage::En) => "Restoring normal Windows state…",
                    (_, AppLanguage::Ru) => "Возврат штатного режима Windows…",
                };
                st.push_log(&w, "info", msg);
                (lang, st.runtime_root.clone())
            };

            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let ui_mode_busy_bg = ui_mode_busy.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            std::thread::spawn(move || {
                let pre_restore_elapsed = if action == "Restore" {
                    backend::read_active_session_elapsed_secs(&root)
                } else {
                    None
                };
                let res = backend::run_execute_mode_action_sync_lang(action, lang);
                let status = backend::read_system_status_sync_lang(lang).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    ui_mode_busy_bg.store(false, Ordering::SeqCst);
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_busy(false);
                        let new_mode = status.as_ref().map(|s| s.mode.as_str()).unwrap_or("");
                        if let Some(ref st_now) = status {
                            apply_status_to_window_lang(&w, st_now, lang);
                        }
                        let should_reload_svcs = {
                            let mut st = state_bg.lock().unwrap();
                            match res {
                                Ok(r) => {
                                    let ok = r.success;
                                    st.push_log(
                                        &w,
                                        if ok { "success" } else { "error" },
                                        r.message,
                                    );
                                    if ok {
                                        if action == "Enable" {
                                            st.session_started_at = Some(std::time::Instant::now());
                                            st.clean_rollback_done = false;
                                        } else if action == "Restore" && new_mode == "Normal" {
                                            let dur = pre_restore_elapsed.or_else(|| {
                                                st.session_started_at
                                                    .take()
                                                    .map(|t| t.elapsed().as_secs())
                                            });
                                            st.session_started_at = None;
                                            if let Some(secs) = dur {
                                                st.last_session_duration_secs = Some(secs);
                                            }
                                            st.clean_rollback_done = true;
                                            st.theme_prefs.record_clean_session_rollback();
                                            let _ = st.theme_prefs.save_to_runtime(&st.runtime_root);
                                            w.set_show_star_banner(
                                                st.theme_prefs.should_show_star_banner(false),
                                            );
                                        }
                                    }
                                }
                                Err(e) => st.push_log(&w, "error", e),
                            }
                            st.services_lists.is_some()
                        };
                        if should_reload_svcs {
                            refresh_svcs_done();
                        }
                    }
                    UI_TRAY_HOOKS.with(|slot| {
                        if let Some(hooks) = slot.borrow().as_ref() {
                            let _ = (hooks.sync)();
                        }
                    });
                });
            });
        });
    }

    // Finish Pending Restore
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        let ui_mode_busy = ui_mode_busy.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_finish_pending_restore(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) || w.get_is_busy() {
                return;
            }
            w.set_is_busy(true);
            ui_mode_busy.store(true, Ordering::SeqCst);
            let _ = sync_tray();
            let (lang, root) = {
                let st = state.lock().unwrap();
                (st.lang(), st.runtime_root.clone())
            };
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let ui_mode_busy_bg = ui_mode_busy.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            std::thread::spawn(move || {
                let pre_restore_elapsed = backend::read_active_session_elapsed_secs(&root);
                let res = backend::run_finish_pending_restore_sync_lang(lang);
                let status = backend::read_system_status_sync_lang(lang).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    ui_mode_busy_bg.store(false, Ordering::SeqCst);
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_busy(false);
                        let new_mode = status.as_ref().map(|s| s.mode.as_str()).unwrap_or("");
                        if let Some(ref st_now) = status {
                            apply_status_to_window_lang(&w, st_now, lang);
                        }
                        let should_reload_svcs = {
                            let mut st = state_bg.lock().unwrap();
                            match res {
                                Ok(r) => {
                                    let ok = r.success;
                                    st.push_log(
                                        &w,
                                        if ok { "success" } else { "error" },
                                        r.message,
                                    );
                                    if ok && new_mode == "Normal" {
                                        let dur = pre_restore_elapsed.or_else(|| {
                                            st.session_started_at
                                                .take()
                                                .map(|t| t.elapsed().as_secs())
                                        });
                                        st.session_started_at = None;
                                        if let Some(secs) = dur {
                                            st.last_session_duration_secs = Some(secs);
                                        }
                                        st.clean_rollback_done = true;
                                        st.theme_prefs.record_clean_session_rollback();
                                        let _ = st.theme_prefs.save_to_runtime(&st.runtime_root);
                                        w.set_show_star_banner(
                                            st.theme_prefs.should_show_star_banner(false),
                                        );
                                    }
                                }
                                Err(e) => st.push_log(&w, "error", e),
                            }
                            st.services_lists.is_some()
                        };
                        if should_reload_svcs {
                            refresh_svcs_done();
                        }
                    }
                    UI_TRAY_HOOKS.with(|slot| {
                        if let Some(hooks) = slot.borrow().as_ref() {
                            let _ = (hooks.sync)();
                        }
                    });
                });
            });
        });
    }

    // Timer Lock / Unlock
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_tray = sync_tray.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_timer_lock(move || {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                match backend::timer::lock_timer_resolution_05ms() {
                    Ok((cur_ms, _)) => {
                        w.set_timer_locked(true);
                        let label = match lang {
                            AppLanguage::En => format!("{:.3} ms (Locked)", cur_ms),
                            AppLanguage::Ru => format!("{:.3} мс (зафиксировано)", cur_ms),
                        };
                        let log_msg = match lang {
                            AppLanguage::En => {
                                format!("System timer resolution locked: {:.3} ms.", cur_ms)
                            }
                            AppLanguage::Ru => {
                                format!("Разрешение системного таймера зафиксировано: {:.3} мс.", cur_ms)
                            }
                        };
                        w.set_timer_resolution(SharedString::from(label));
                        st.push_log(&w, "success", log_msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_unlock_timer(move || {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                match backend::timer::unlock_timer_resolution() {
                    Ok(cur_ms) => {
                        w.set_timer_locked(false);
                        let label = match lang {
                            AppLanguage::En => format!("{:.3} ms", cur_ms),
                            AppLanguage::Ru => format!("{:.3} мс", cur_ms),
                        };
                        let log_msg = match lang {
                            AppLanguage::En => {
                                format!("System timer lock released ({:.3} ms).", cur_ms)
                            }
                            AppLanguage::Ru => {
                                format!("Фиксация системного таймера снята ({:.3} мс).", cur_ms)
                            }
                        };
                        w.set_timer_resolution(SharedString::from(label));
                        st.push_log(&w, "info", log_msg);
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
        let wake_tray_ui = wake_tray_ui.clone();
        let schedule_tray_tip_reset = schedule_tray_tip_reset.clone();
        let runtime_root = runtime_root.clone();
        let window_visible = window_visible.clone();
        let reject_if_demo = reject_if_demo.clone();
        let lang_flag = current_lang.clone();
        move || {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
            } else if demo_mode {
                return;
            }
            {
                let mut st = state.lock().unwrap();
                if st.cleaning_ram {
                    return;
                }
                st.cleaning_ram = true;
            }
            let lang = lang_from_flag(&lang_flag);
            if let Some(w) = weak.upgrade() {
                w.set_is_purging_ram(true);
            }
            if let Some(ref ctrl) = *tray_controller.borrow() {
                let cur_mode = backend::read_current_mode_fast(&runtime_root);
                let tip = backend::tr(lang, "Purging RAM cache…", "Очистка кэша ОЗУ…");
                ctrl.set_action_tooltip_lang(&cur_mode, tip, lang);
                schedule_tray_tip_reset();
            }
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let tip_tx_bg = tray_tip_tx.clone();
            let wake_bg = wake_tray_ui.clone();
            let runtime_root_bg = runtime_root.clone();
            let vis_bg = window_visible.clone();
            std::thread::spawn(move || {
                let res = backend::clean_memory_native_sync_lang(lang);
                let mode_now = backend::read_current_mode_fast(&runtime_root_bg);
                match &res {
                    Ok(ok_res) => {
                        let _ = tip_tx_bg.send((mode_now, ok_res.message.clone()));
                    }
                    Err(err_msg) => {
                        let _ = tip_tx_bg.send((mode_now, err_msg.clone()));
                    }
                }
                wake_bg();
                let updated_bd = if vis_bg.load(Ordering::SeqCst) {
                    backend::query_ram_breakdown_sync()
                } else {
                    None
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.cleaning_ram = false;
                    let ui_lang = st.lang();
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_purging_ram(false);
                        if let Some(bd) = updated_bd.or_else(|| {
                            if vis_bg.load(Ordering::SeqCst) {
                                backend::query_ram_breakdown_sync()
                            } else {
                                None
                            }
                        }) {
                            apply_ram_breakdown_to_window_lang(&w, &bd, ui_lang);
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

    // Check Updates, Install Update In-App, Dry-Run Preview, Report Copy, Star Banner & Community Links
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_check_updates(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) || w.get_is_checking_updates() || w.get_is_installing_update() {
                return;
            }
            let req_lang = state.lock().unwrap().lang();
            w.set_is_checking_updates(true);
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::check_for_updates_sync_lang(req_lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_is_checking_updates(false);
                        let mut st = state_bg.lock().unwrap();
                        let lang = st.lang();
                        match res {
                            Ok(info) => {
                                let preview = if info.has_update {
                                    backend::format_release_notes_preview_lang(
                                        &info.release_notes,
                                        lang,
                                    )
                                } else {
                                    String::new()
                                };
                                w.set_latest_version(SharedString::from(&info.latest_version));
                                w.set_has_update(info.has_update);
                                w.set_update_release_notes(SharedString::from(preview));
                                w.set_update_is_error(false);
                                let msg = if info.has_update {
                                    match lang {
                                        AppLanguage::En => format!(
                                            "Update available: v{} (current v{}).",
                                            info.latest_version, info.current_version
                                        ),
                                        AppLanguage::Ru => format!(
                                            "Доступно обновление v{} (текущая v{}).",
                                            info.latest_version, info.current_version
                                        ),
                                    }
                                } else {
                                    match lang {
                                        AppLanguage::En => format!(
                                            "Up to date: v{} (latest release v{}).",
                                            info.current_version, info.latest_version
                                        ),
                                        AppLanguage::Ru => format!(
                                            "Установлена актуальная версия v{} (последний релиз v{}).",
                                            info.current_version, info.latest_version
                                        ),
                                    }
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_install_update(move || {
            let Some(w) = weak.upgrade() else { return };
            sync_ram_polling(&w);
            if reject_if_demo(&w)
                || w.get_is_installing_update()
                || w.get_is_checking_updates()
                || w.get_is_busy()
                || !w.get_running_repair().is_empty()
            {
                return;
            }
            let (cached_info, lang) = {
                let st = state.lock().unwrap();
                (st.latest_update_info.clone(), st.lang())
            };
            w.set_is_installing_update(true);
            w.set_update_is_error(false);
            w.set_update_status_text(SharedString::from(backend::tr(
                lang,
                "Preparing update download…",
                "Подготовка к загрузке обновления…",
            )));

            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let weak_prog = weak_bg.clone();
                let res = backend::prepare_verified_update_sync_lang(
                    cached_info,
                    lang,
                    move |stage_msg| {
                        let msg_owned = stage_msg.to_string();
                        let weak_ui = weak_prog.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = weak_ui.upgrade() {
                                w.set_update_status_text(SharedString::from(&msg_owned));
                            }
                        });
                    },
                );

                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak_bg.upgrade() else { return };
                    let ui_lang = state_bg.lock().unwrap().lang();
                    match res {
                        Ok(prepared) => {
                            if MODE_ACTION_BUSY.load(Ordering::SeqCst)
                                || !w.get_running_repair().is_empty()
                            {
                                w.set_is_installing_update(false);
                                w.set_update_is_error(true);
                                let _ = std::fs::remove_dir_all(&prepared.stage_dir);
                                let warn_msg = backend::tr(
                                    ui_lang,
                                    "Wait for the active system operation to finish before restarting for update.",
                                    "Дождитесь завершения текущей системной операции перед перезапуском для обновления.",
                                );
                                w.set_update_status_text(SharedString::from(warn_msg));
                                state_bg.lock().unwrap().push_log(&w, "warn", warn_msg);
                                return;
                            }
                            match backend::spawn_detached_update_applier_lang(&prepared, ui_lang) {
                                Ok(()) => {
                                    let msg = match ui_lang {
                                        AppLanguage::En => format!(
                                            "Package v{} SHA-256 verified. Applying update and restarting…",
                                            prepared.latest_version
                                        ),
                                        AppLanguage::Ru => format!(
                                            "Пакет v{} проверен по SHA-256. Установка обновления и перезапуск…",
                                            prepared.latest_version
                                        ),
                                    };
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
    if !start_in_tray && !demo_mode {
        let weak_auto = window.as_weak();
        let state_auto = state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let auto_lang = state_auto.lock().unwrap().lang();
            if let Ok(info) = backend::check_for_updates_sync_lang(auto_lang) {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_auto.upgrade() {
                        if w.get_is_installing_update() || w.get_is_checking_updates() {
                            return;
                        }
                        let mut st = state_auto.lock().unwrap();
                        let lang = st.lang();
                        let preview = if info.has_update {
                            backend::format_release_notes_preview_lang(&info.release_notes, lang)
                        } else {
                            String::new()
                        };
                        w.set_latest_version(SharedString::from(&info.latest_version));
                        w.set_has_update(info.has_update);
                        w.set_update_release_notes(SharedString::from(preview));
                        if info.has_update {
                            w.set_update_is_error(false);
                            let msg = match lang {
                                AppLanguage::En => format!(
                                    "Update available: v{} (current v{}).",
                                    info.latest_version, info.current_version
                                ),
                                AppLanguage::Ru => format!(
                                    "Доступно обновление v{} (текущая v{}).",
                                    info.latest_version, info.current_version
                                ),
                            };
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
        let show_toast = show_toast.clone();
        window.on_open_releases_page(move || {
            let lang = state.lock().unwrap().lang();
            if let Err(e) = backend::open_release_url_sync_lang(backend::GITHUB_RELEASES_URL, lang) {
                show_toast(&e, true);
                if let Some(w) = weak.upgrade() {
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        window.on_open_github_repo(move || {
            let lang = state.lock().unwrap().lang();
            if let Err(e) = backend::open_release_url_sync_lang(backend::GITHUB_REPO_URL, lang) {
                show_toast(&e, true);
                if let Some(w) = weak.upgrade() {
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        window.on_open_license_page(move || {
            let lang = state.lock().unwrap().lang();
            if let Err(e) = backend::open_release_url_sync_lang(backend::GITHUB_LICENSE_URL, lang) {
                show_toast(&e, true);
                if let Some(w) = weak.upgrade() {
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_open_about(move || {
            if let Some(w) = weak.upgrade() {
                w.set_about_visible(true);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        window.on_copy_benchmark_report(move || {
            let Some(w) = weak.upgrade() else { return };
            let (lang, is_demo, root, fallback_dur, clean_rollback) = {
                let st = state.lock().unwrap();
                let dur = st.last_session_duration_secs.or_else(|| {
                    st.session_started_at
                        .as_ref()
                        .map(|t| t.elapsed().as_secs())
                });
                (
                    st.lang(),
                    st.demo_mode,
                    st.runtime_root.clone(),
                    dur,
                    st.clean_rollback_done,
                )
            };
            let report = if is_demo {
                backend::build_demo_session_report(lang)
            } else {
                let status = backend::read_system_status_sync_lang(lang)
                    .unwrap_or_else(|_| fallback_status_from_window(&w));
                backend::build_live_session_report(
                    &root,
                    &status,
                    fallback_dur,
                    clean_rollback,
                    lang,
                )
            };
            let md = backend::format_benchmark_report_markdown(&report, lang);
            match backend::copy_text_to_clipboard_sync_lang(&md, lang) {
                Ok(()) => {
                    let msg = backend::tr(
                        lang,
                        "Report copied for Discord / Reddit!",
                        "Отчёт скопирован для Discord / Reddit!",
                    );
                    show_toast(msg, false);
                    state.lock().unwrap().push_log(&w, "success", msg);
                }
                Err(e) => {
                    show_toast(&e, true);
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        window.on_star_banner_open_github(move || {
            let lang = {
                let mut st = state.lock().unwrap();
                st.theme_prefs.dismiss_star_prompt();
                if !st.demo_mode {
                    let _ = st.theme_prefs.save_to_runtime(&st.runtime_root);
                }
                st.lang()
            };
            if let Some(w) = weak.upgrade() {
                w.set_show_star_banner(false);
            }
            if let Err(e) = backend::open_release_url_sync_lang(backend::GITHUB_REPO_URL, lang) {
                show_toast(&e, true);
                if let Some(w) = weak.upgrade() {
                    state.lock().unwrap().push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_star_banner_dismiss(move || {
            let mut st = state.lock().unwrap();
            st.theme_prefs.dismiss_star_prompt();
            if !st.demo_mode {
                let _ = st.theme_prefs.save_to_runtime(&st.runtime_root);
            }
            if let Some(w) = weak.upgrade() {
                w.set_show_star_banner(false);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_set_process_mode(move |name, disable| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut need_bg_load = false;
                {
                    let mut st = state.lock().unwrap();
                    let root = st.runtime_root.clone();
                    let lang = st.lang();
                    match backend::set_process_gaming_mode_in_root_lang(
                        &root,
                        name.as_str(),
                        disable,
                        lang,
                    ) {
                        Ok(lists) => {
                            if let Some(ref mut snap) = st.processes_snap {
                                snap.blacklist_processes = lists.blacklist_processes;
                                snap.protected_startup_names = lists.protected_startup_names;
                                refresh_processes_model(&mut st, &w);
                            } else {
                                need_bg_load = true;
                            }
                            let msg = match (disable, lang) {
                                (true, AppLanguage::En) => {
                                    format!("Process {}: Kill in Gaming Mode.", name)
                                }
                                (false, AppLanguage::En) => {
                                    format!("Process {}: Keep Running.", name)
                                }
                                (true, AppLanguage::Ru) => {
                                    format!("Процесс {}: Выкл. в Gaming Mode.", name)
                                }
                                (false, AppLanguage::Ru) => {
                                    format!("Процесс {}: Оставить.", name)
                                }
                            };
                            st.push_log(&w, "success", msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_add_process(move |raw_name| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let clean = backend::strip_exe_suffix(raw_name.as_str()).trim().to_string();
                if clean.is_empty() {
                    return;
                }
                let mut need_bg_load = false;
                {
                    let mut st = state.lock().unwrap();
                    let root = st.runtime_root.clone();
                    let lang = st.lang();
                    match backend::set_process_gaming_mode_in_root_lang(&root, &clean, true, lang) {
                        Ok(lists) => {
                            w.set_new_process_name(SharedString::default());
                            if let Some(ref mut snap) = st.processes_snap {
                                snap.blacklist_processes = lists.blacklist_processes;
                                snap.protected_startup_names = lists.protected_startup_names;
                                refresh_processes_model(&mut st, &w);
                            } else {
                                need_bg_load = true;
                            }
                            let msg = match lang {
                                AppLanguage::En => format!(
                                    "Process '{}' added to Gaming Mode kill list.",
                                    clean
                                ),
                                AppLanguage::Ru => format!(
                                    "Процесс '{}' добавлен для выключения в Gaming Mode.",
                                    clean
                                ),
                            };
                            st.push_log(&w, "success", msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_feature_pack(move |pack_id, keep| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let root = {
                    let st = state.lock().unwrap();
                    st.runtime_root.clone()
                };
                match backend::apply_service_feature_pack_in_root(&root, pack_id.as_str(), keep, false) {
                    Ok(offline_lists) => {
                        let need_bg_refresh = {
                            let mut st = state.lock().unwrap();
                            let lang = st.lang();
                            let offline_has_live = !offline_lists.all_installed_services.is_empty();
                            let merged = if let Some(ref prev) = st.services_lists {
                                merge_offline_services_lists(prev, offline_lists)
                            } else {
                                offline_lists
                            };
                            let empty = merged.all_installed_services.is_empty();
                            st.services_lists = Some(merged);
                            if offline_has_live {
                                st.services_search_cache.clear();
                            }
                            refresh_services_model(&mut st, &w);
                            let msg = match (keep, lang) {
                                (true, AppLanguage::En) => {
                                    format!("Service preset '{}': Keep Running.", pack_id)
                                }
                                (false, AppLanguage::En) => {
                                    format!("Service preset '{}': Pause in Gaming Mode.", pack_id)
                                }
                                (true, AppLanguage::Ru) => {
                                    format!("Пресет служб '{}': Оставить.", pack_id)
                                }
                                (false, AppLanguage::Ru) => {
                                    format!("Пресет служб '{}': Выкл. в Gaming Mode.", pack_id)
                                }
                            };
                            st.push_log(&w, "success", msg);
                            empty
                        };
                        if cfg!(target_os = "windows") && need_bg_refresh {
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_set_service_mode(move |name, disable| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let root = {
                    let st = state.lock().unwrap();
                    st.runtime_root.clone()
                };
                match backend::set_service_gaming_mode_in_root(&root, name.as_str(), disable, false) {
                    Ok(offline_lists) => {
                        let need_bg_refresh = {
                            let mut st = state.lock().unwrap();
                            let lang = st.lang();
                            let offline_has_live = !offline_lists.all_installed_services.is_empty();
                            let merged = if let Some(ref prev) = st.services_lists {
                                merge_offline_services_lists(prev, offline_lists)
                            } else {
                                offline_lists
                            };
                            let empty = merged.all_installed_services.is_empty();
                            st.services_lists = Some(merged);
                            if offline_has_live {
                                st.services_search_cache.clear();
                            }
                            refresh_services_model(&mut st, &w);
                            let msg = match (disable, lang) {
                                (true, AppLanguage::En) => {
                                    format!("Service {}: Pause in Gaming Mode.", name)
                                }
                                (false, AppLanguage::En) => {
                                    format!("Service {}: Keep Running.", name)
                                }
                                (true, AppLanguage::Ru) => {
                                    format!("Служба {}: Выкл. в Gaming Mode.", name)
                                }
                                (false, AppLanguage::Ru) => {
                                    format!("Служба {}: Оставить.", name)
                                }
                            };
                            st.push_log(&w, "success", msg);
                            empty
                        };
                        if cfg!(target_os = "windows") && need_bg_refresh {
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_autostart(move |enabled, start_in_tray| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
            } else if demo_mode {
                return;
            }
            let lang = {
                let mut st = state.lock().unwrap();
                if st.toggling_autostart {
                    return;
                }
                st.toggling_autostart = true;
                st.lang()
            };
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::set_autostart_sync_lang(enabled, start_in_tray, lang);
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = state_bg.lock().unwrap();
                    st.toggling_autostart = false;
                    let ui_lang = st.lang();
                    if let Some(w) = weak_bg.upgrade() {
                        match res {
                            Ok(auto_st) => {
                                apply_autostart_to_window(&w, &auto_st);
                                let msg = match (auto_st.enabled, ui_lang) {
                                    (true, AppLanguage::En) => {
                                        "Elevated Windows logon autostart enabled."
                                    }
                                    (false, AppLanguage::En) => {
                                        "Windows logon autostart disabled."
                                    }
                                    (true, AppLanguage::Ru) => {
                                        "Повышенный автозапуск вместе с Windows включён."
                                    }
                                    (false, AppLanguage::Ru) => {
                                        "Автозапуск вместе с Windows отключён."
                                    }
                                };
                                st.push_log(&w, "success", msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_auto_lock_timer(move || {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let mut candidate = st.tuning.clone();
                candidate.auto_lock_timer_in_gaming = !candidate.auto_lock_timer_in_gaming;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let enabled = st.tuning.auto_lock_timer_in_gaming;
                        let msg = match (enabled, lang) {
                            (true, AppLanguage::En) => "Auto-lock 0.500 ms timer: Enabled.",
                            (false, AppLanguage::En) => "Auto-lock 0.500 ms timer: Disabled.",
                            (true, AppLanguage::Ru) => "Автофиксация таймера 0.500 мс: Вкл.",
                            (false, AppLanguage::Ru) => "Автофиксация таймера 0.500 мс: Выкл.",
                        };
                        st.push_log(&w, "info", msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_auto_purge_ram(move || {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let mut candidate = st.tuning.clone();
                candidate.auto_purge_ram_in_gaming = !candidate.auto_purge_ram_in_gaming;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let enabled = st.tuning.auto_purge_ram_in_gaming;
                        let msg = match (enabled, lang) {
                            (true, AppLanguage::En) => "Smart Standby RAM auto-purge: Enabled.",
                            (false, AppLanguage::En) => "Smart Standby RAM auto-purge: Disabled.",
                            (true, AppLanguage::Ru) => "Автоочистка Standby-кэша ОЗУ: Вкл.",
                            (false, AppLanguage::Ru) => "Автоочистка Standby-кэша ОЗУ: Выкл.",
                        };
                        st.push_log(&w, "info", msg);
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_set_ram_threshold(move |mb| {
            if let Some(w) = weak.upgrade() {
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let mut candidate = st.tuning.clone();
                candidate.auto_purge_ram_threshold_mb = mb as u32;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let threshold = st.tuning.auto_purge_ram_threshold_mb;
                        let msg = match lang {
                            AppLanguage::En => {
                                format!("Free RAM auto-purge threshold set: {} MB.", threshold)
                            }
                            AppLanguage::Ru => {
                                format!("Порог автоочистки ОЗУ установлен: {} МБ.", threshold)
                            }
                        };
                        st.push_log(&w, "info", msg);
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(&w, "error", e);
                    }
                }
            }
        });
    }

    // FPS Lab: Quick Boost & Smart Throttling
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_quick_boost(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) || w.get_quick_boost_busy() {
                return;
            }
            let currently_active = w.get_quick_boost_active();
            let mode_now = w.get_mode().to_string();
            let gaming_active = mode_now == "Gaming" || mode_now == "Armed";
            let (root, opts, lang) = {
                let st = state.lock().unwrap();
                (
                    st.runtime_root.clone(),
                    quick_boost_options_from_tuning(&st.tuning),
                    st.lang(),
                )
            };
            w.set_quick_boost_busy(true);
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = if currently_active {
                    backend::disengage_quick_boost_native(&root, gaming_active, lang)
                } else {
                    backend::engage_quick_boost_native(&root, &opts, lang)
                };
                let qb = backend::query_quick_boost_status(&root, lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        w_ui.set_quick_boost_busy(false);
                        apply_quick_boost_status_to_window(&w_ui, &qb);
                        show_toast_on_ui(&res.message, !res.success);
                        let mut st = state_bg.lock().unwrap();
                        st.last_quick_boost_status = Some(qb);
                        push_action_logs(&mut st, &w_ui, &res);
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_auto_watch_timer = sync_auto_watch_timer.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_quick_boost_auto_watch(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let updated_ok = {
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let mut candidate = st.tuning.clone();
                candidate.quick_boost_auto_watch = !candidate.quick_boost_auto_watch;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        let enabled = saved.quick_boost_auto_watch;
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(
                            &w,
                            "info",
                            match (enabled, lang) {
                                (true, AppLanguage::En) => {
                                    "Quick Boost auto-watch enabled (3s game check)."
                                }
                                (false, AppLanguage::En) => {
                                    "Quick Boost auto-watch disabled (0% idle polling)."
                                }
                                (true, AppLanguage::Ru) => {
                                    "Автонаблюдение Быстрого буста включено (проверка игр раз в 3 с)."
                                }
                                (false, AppLanguage::Ru) => {
                                    "Автонаблюдение Быстрого буста отключено (0% опроса в простое)."
                                }
                            },
                        );
                        true
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        st.push_log(&w, "error", e);
                        false
                    }
                }
            };
            if updated_ok {
                sync_auto_watch_timer();
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_eco_qos_throttle(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let mut st = state.lock().unwrap();
            let lang = st.lang();
            let mut candidate = st.tuning.clone();
            candidate.eco_qos_throttle_enabled = !candidate.eco_qos_throttle_enabled;
            match backend::write_tuning_config_sync(candidate) {
                Ok(saved) => {
                    let enabled = saved.eco_qos_throttle_enabled;
                    st.tuning = saved;
                    apply_tuning_to_window(&w, &st.tuning);
                    st.push_log(
                        &w,
                        "info",
                        match (enabled, lang) {
                            (true, AppLanguage::En) => "Background EcoQoS throttling: Enabled.",
                            (false, AppLanguage::En) => "Background EcoQoS throttling: Disabled.",
                            (true, AppLanguage::Ru) => "EcoQoS-дросселирование фона: Вкл.",
                            (false, AppLanguage::Ru) => "EcoQoS-дросселирование фона: Выкл.",
                        },
                    );
                }
                Err(e) => {
                    apply_tuning_to_window(&w, &st.tuning);
                    st.push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_add_custom_game(move |raw_exe| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let stem = backend::normalize_exe_stem(raw_exe.as_str());
            if stem.is_empty() {
                return;
            }
            let mut st = state.lock().unwrap();
            let lang = st.lang();
            let mut candidate = st.tuning.clone();
            if !candidate.custom_games.iter().any(|g| g == &stem) {
                candidate.custom_games.push(stem.clone());
            }
            match backend::write_tuning_config_sync(candidate) {
                Ok(saved) => {
                    st.tuning = saved;
                    apply_tuning_to_window(&w, &st.tuning);
                    w.set_new_custom_game_name(SharedString::default());
                    let msg = match lang {
                        AppLanguage::En => format!("Added custom game exe: {stem}"),
                        AppLanguage::Ru => format!("Добавлен процесс игры: {stem}"),
                    };
                    show_toast(&msg, false);
                    st.push_log(&w, "success", msg);
                }
                Err(e) => {
                    show_toast(&e, true);
                    st.push_log(&w, "error", e);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_remove_custom_game(move |raw_exe| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let stem = backend::normalize_exe_stem(raw_exe.as_str());
            if stem.is_empty() {
                return;
            }
            let mut st = state.lock().unwrap();
            let lang = st.lang();
            let mut candidate = st.tuning.clone();
            let before = candidate.custom_games.len();
            candidate.custom_games.retain(|g| g != &stem);
            if candidate.custom_games.len() == before {
                return;
            }
            match backend::write_tuning_config_sync(candidate) {
                Ok(saved) => {
                    st.tuning = saved;
                    apply_tuning_to_window(&w, &st.tuning);
                    w.set_new_custom_game_name(SharedString::default());
                    let msg = match lang {
                        AppLanguage::En => format!("Removed custom game exe: {stem}"),
                        AppLanguage::Ru => format!("Удалён процесс игры: {stem}"),
                    };
                    show_toast(&msg, false);
                    st.push_log(&w, "info", msg);
                }
                Err(e) => {
                    show_toast(&e, true);
                    st.push_log(&w, "error", e);
                }
            }
        });
    }

    // FPS Lab: Hardware / BIOS / Hz / Overlay Advisor
    {
        let spawn_scan_fps_advisor = spawn_scan_fps_advisor.clone();
        window.on_scan_fps_advisor(move || {
            spawn_scan_fps_advisor();
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_run_advisor_action(move |action_id| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let act = action_id.to_string();
            let (root, lang) = {
                let st = state.lock().unwrap();
                (st.runtime_root.clone(), st.lang())
            };
            if act == "toggle_mem_comp" {
                {
                    let mut st = state.lock().unwrap();
                    let mut candidate = st.tuning.clone();
                    candidate.memory_compression_off_32gb = true;
                    match backend::write_tuning_config_sync(candidate) {
                        Ok(saved) => {
                            st.tuning = saved;
                            apply_tuning_to_window(&w, &st.tuning);
                            let msg = backend::tr(
                                lang,
                                "Enabled 32GB+ Memory Compression disable (applies on next Gaming Mode enable + reboot).",
                                "Отключение сжатия памяти (32 ГБ+) включено (применится при следующем включении Gaming Mode + перезагрузке).",
                            );
                            show_toast(msg, false);
                            st.push_log(&w, "info", msg);
                        }
                        Err(e) => {
                            show_toast(&e, true);
                            st.push_log(&w, "error", e);
                        }
                    }
                }
                w.set_advisor_scanning(true);
                let weak_bg = weak.clone();
                let state_bg = state.clone();
                std::thread::spawn(move || {
                    let report = backend::scan_fps_advisor_native(lang);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w_ui) = weak_bg.upgrade() {
                            w_ui.set_advisor_scanning(false);
                            apply_advisor_report_to_window(&w_ui, &report);
                            state_bg.lock().unwrap().last_advisor_report = Some(report);
                        }
                    });
                });
                return;
            }
            if act != "fix_hz" && act != "throttle_overlays" {
                return;
            }
            w.set_advisor_scanning(true);
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let (res, qb_opt) = if act == "fix_hz" {
                    (backend::fix_primary_display_max_hz_native(lang), None)
                } else {
                    let r = backend::throttle_heavy_overlays_only_native(&root, lang);
                    let qb = backend::query_quick_boost_status(&root, lang);
                    (r, Some(qb))
                };
                let report = backend::scan_fps_advisor_native(lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        w_ui.set_advisor_scanning(false);
                        apply_advisor_report_to_window(&w_ui, &report);
                        show_toast_on_ui(&res.message, !res.success);
                        let mut st = state_bg.lock().unwrap();
                        if let Some(qb) = qb_opt {
                            apply_quick_boost_status_to_window(&w_ui, &qb);
                            st.last_quick_boost_status = Some(qb);
                        }
                        st.last_advisor_report = Some(report);
                        push_action_logs(&mut st, &w_ui, &res);
                    }
                });
            });
        });
    }

    // FPS Lab: IRQ Affinity, Storage & Esports Input
    macro_rules! wire_fps_tuning_toggle {
        ($method:ident, $field:ident, $en_on:expr, $en_off:expr, $ru_on:expr, $ru_off:expr) => {{
            let weak = window.as_weak();
            let state = state.clone();
            let show_toast = show_toast.clone();
            let reject_if_demo = reject_if_demo.clone();
            window.$method(move || {
                let Some(w) = weak.upgrade() else { return };
                if reject_if_demo(&w) {
                    return;
                }
                let mut st = state.lock().unwrap();
                let lang = st.lang();
                let mut candidate = st.tuning.clone();
                candidate.$field = !candidate.$field;
                match backend::write_tuning_config_sync(candidate) {
                    Ok(saved) => {
                        let enabled = saved.$field;
                        st.tuning = saved;
                        apply_tuning_to_window(&w, &st.tuning);
                        let msg = match (enabled, lang) {
                            (true, AppLanguage::En) => $en_on,
                            (false, AppLanguage::En) => $en_off,
                            (true, AppLanguage::Ru) => $ru_on,
                            (false, AppLanguage::Ru) => $ru_off,
                        };
                        show_toast(msg, false);
                        st.push_log(&w, "info", msg);
                    }
                    Err(e) => {
                        apply_tuning_to_window(&w, &st.tuning);
                        show_toast(&e, true);
                        st.push_log(&w, "error", e);
                    }
                }
            });
        }};
    }
    wire_fps_tuning_toggle!(
        on_toggle_irq_affinity,
        irq_affinity_enabled,
        "PCI IRQ Affinity enabled (applies on next Gaming Mode cycle).",
        "PCI IRQ Affinity disabled.",
        "Привязка PCI IRQ включена (применится при следующем цикле Gaming Mode).",
        "Привязка PCI IRQ отключена."
    );
    wire_fps_tuning_toggle!(
        on_toggle_usb_selective_suspend,
        usb_selective_suspend_off,
        "USB 8000 Hz Selective Suspend off enabled (applies on next Gaming Mode cycle).",
        "USB 8000 Hz Selective Suspend off disabled.",
        "Отключение USB Selective Suspend (8000 Гц) включено (следующий цикл Gaming Mode).",
        "Отключение USB Selective Suspend отключено."
    );
    wire_fps_tuning_toggle!(
        on_toggle_nvme_latency,
        nvme_latency_off,
        "NVMe zero-latency APST off enabled (applies on next Gaming Mode cycle).",
        "NVMe zero-latency APST off disabled.",
        "Отключение энергосбережения NVMe (APST) включено (следующий цикл Gaming Mode).",
        "Отключение энергосбережения NVMe (APST) отключено."
    );
    wire_fps_tuning_toggle!(
        on_toggle_memory_compression_32gb,
        memory_compression_off_32gb,
        "32GB+ Memory Compression off enabled (applies on next Gaming Mode + reboot).",
        "32GB+ Memory Compression off disabled.",
        "Отключение сжатия памяти (32 ГБ+) включено (Gaming Mode + перезагрузка).",
        "Отключение сжатия памяти (32 ГБ+) отключено."
    );
    wire_fps_tuning_toggle!(
        on_toggle_nvidia_shader_cache,
        nvidia_shader_cache_10gb,
        "NVIDIA 10 GB shader cache enabled (applies on next Gaming Mode cycle).",
        "NVIDIA 10 GB shader cache disabled.",
        "Кэш шейдеров NVIDIA 10 ГБ включён (следующий цикл Gaming Mode).",
        "Кэш шейдеров NVIDIA 10 ГБ отключён."
    );
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_toggle_raw_mouse_1to1(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let next = !w.get_raw_mouse_1to1();
            let (root, lang) = {
                let st = state.lock().unwrap();
                (st.runtime_root.clone(), st.lang())
            };
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::storage_input::set_raw_mouse_1to1_live_native(&root, next, lang);
                let live_active = if res.success {
                    next
                } else {
                    backend::storage_input::query_raw_mouse_1to1_active()
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        w_ui.set_raw_mouse_1to1(live_active);
                        show_toast_on_ui(&res.message, !res.success);
                        let mut st = state_bg.lock().unwrap();
                        if res.success {
                            let mut candidate = st.tuning.clone();
                            candidate.raw_mouse_1to1 = live_active;
                            if let Ok(saved) = backend::write_tuning_config_sync(candidate) {
                                st.tuning = saved;
                            }
                        }
                        push_action_logs(&mut st, &w_ui, &res);
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_add_appcompat_fse_rule(move |exe_path| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let raw_path = exe_path.to_string();
            if raw_path.trim().is_empty() {
                return;
            }
            let lang = state.lock().unwrap().lang();
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::storage_input::set_per_game_fse_rule_native(
                    &raw_path, true, true, lang,
                );
                let rules = backend::storage_input::list_per_game_appcompat_rules_native();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        apply_appcompat_rules_to_window(&w_ui, &rules);
                        if res.success {
                            w_ui.set_new_appcompat_exe_path(SharedString::default());
                        }
                        show_toast_on_ui(&res.message, !res.success);
                        let mut st = state_bg.lock().unwrap();
                        push_action_logs(&mut st, &w_ui, &res);
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let reject_if_demo = reject_if_demo.clone();
        window.on_remove_appcompat_fse_rule(move |exe_path| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let raw_path = exe_path.to_string();
            if raw_path.trim().is_empty() {
                return;
            }
            let lang = state.lock().unwrap().lang();
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::storage_input::remove_per_game_fse_rule_native(&raw_path, lang);
                let rules = backend::storage_input::list_per_game_appcompat_rules_native();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        apply_appcompat_rules_to_window(&w_ui, &rules);
                        show_toast_on_ui(&res.message, !res.success);
                        let mut st = state_bg.lock().unwrap();
                        push_action_logs(&mut st, &w_ui, &res);
                    }
                });
            });
        });
    }

    // FPS Lab: Effect Measurement (Timer/DPC Jitter Probe & In-Memory ETW A/B Bench)
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_run_timer_dpc_probe(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_jitter_probing() {
                return;
            }
            let lang = state.lock().unwrap().lang();
            if demo_mode {
                let probe = backend::build_demo_timer_dpc_probe(w.get_quick_boost_active());
                apply_jitter_probe_to_window(&w, &probe, lang);
                state.lock().unwrap().last_jitter_probe = Some(probe);
                return;
            }
            w.set_jitter_probing(true);
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::run_timer_dpc_probe_native_lang(120, lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        w_ui.set_jitter_probing(false);
                        let mut st = state_bg.lock().unwrap();
                        match res {
                            Ok(probe) => {
                                apply_jitter_probe_to_window(&w_ui, &probe, lang);
                                st.last_jitter_probe = Some(probe);
                                st.push_log(
                                    &w_ui,
                                    "success",
                                    backend::tr(
                                        lang,
                                        "Timer/DPC jitter probe completed (120 samples).",
                                        "Замер джиттера таймера/DPC завершён (120 замеров).",
                                    ),
                                );
                            }
                            Err(e) => {
                                show_toast_on_ui(&e, true);
                                st.push_log(&w_ui, "error", e);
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
        window.on_set_bench_duration(move |secs| {
            let clamped = secs.clamp(5, 120) as u32;
            state.lock().unwrap().bench_duration_secs = clamped;
            if let Some(w) = weak.upgrade() {
                w.set_bench_duration_secs(clamped as i32);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_start_etw_bench(move |slot_raw| {
            let Some(w) = weak.upgrade() else { return };
            if w.get_bench_capturing() {
                return;
            }
            let slot = slot_raw.to_string();
            if slot != "A" && slot != "B" {
                return;
            }
            let (lang, duration, cancel_flag) = {
                let st = state.lock().unwrap();
                (
                    st.lang(),
                    st.bench_duration_secs.clamp(5, 120),
                    st.bench_cancel_flag.clone(),
                )
            };
            cancel_flag.store(false, Ordering::SeqCst);
            if demo_mode {
                let stats = backend::build_demo_frame_bench_stats(slot == "B");
                let mut st = state.lock().unwrap();
                if slot == "A" {
                    st.bench_slot_a = Some(stats);
                } else {
                    st.bench_slot_b = Some(stats);
                }
                apply_bench_slots_to_window(
                    &w,
                    st.bench_slot_a.as_ref(),
                    st.bench_slot_b.as_ref(),
                    lang,
                );
                w.set_bench_status_text(SharedString::from(match lang {
                    AppLanguage::En => format!("Demo Slot {slot} captured (DXGI · CS2)"),
                    AppLanguage::Ru => format!("Демо слот {slot} записан (DXGI · CS2)"),
                }));
                return;
            }
            w.set_bench_capturing(true);
            w.set_bench_active_slot(SharedString::from(&slot));
            w.set_bench_status_text(SharedString::from(match lang {
                AppLanguage::En => format!("Capturing Slot {slot} ({duration}s)…"),
                AppLanguage::Ru => format!("Запись слота {slot} ({duration} с)…"),
            }));
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                let res = backend::run_etw_present_benchmark_native(duration, &cancel_flag, lang);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w_ui) = weak_bg.upgrade() {
                        w_ui.set_bench_capturing(false);
                        w_ui.set_bench_active_slot(SharedString::default());
                        let mut st = state_bg.lock().unwrap();
                        match res {
                            Ok(stats) => {
                                let status = match lang {
                                    AppLanguage::En => format!(
                                        "Slot {slot}: {} · {} · {} frames",
                                        stats.target_name, stats.provider_source, stats.sample_count
                                    ),
                                    AppLanguage::Ru => format!(
                                        "Слот {slot}: {} · {} · {} кадров",
                                        stats.target_name, stats.provider_source, stats.sample_count
                                    ),
                                };
                                if slot == "A" {
                                    st.bench_slot_a = Some(stats);
                                } else {
                                    st.bench_slot_b = Some(stats);
                                }
                                apply_bench_slots_to_window(
                                    &w_ui,
                                    st.bench_slot_a.as_ref(),
                                    st.bench_slot_b.as_ref(),
                                    lang,
                                );
                                w_ui.set_bench_status_text(SharedString::from(&status));
                                st.push_log(&w_ui, "success", status);
                            }
                            Err(e) => {
                                w_ui.set_bench_status_text(SharedString::from(&e));
                                show_toast_on_ui(&e, true);
                                st.push_log(&w_ui, "warn", e);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let state = state.clone();
        window.on_stop_etw_bench(move || {
            state.lock().unwrap().bench_cancel_flag.store(true, Ordering::SeqCst);
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_clear_etw_bench(move || {
            let mut st = state.lock().unwrap();
            let lang = st.lang();
            st.bench_slot_a = None;
            st.bench_slot_b = None;
            if let Some(w) = weak.upgrade() {
                apply_bench_slots_to_window(&w, None, None, lang);
                w.set_bench_status_text(SharedString::default());
            }
        });
    }

    // Maintenance & Confirm Dialog Actions
    let run_repair_action = {
        let weak = window.as_weak();
        let state = state.clone();
        let spawn_services_refresh = spawn_services_refresh.clone();
        let reject_if_demo = reject_if_demo.clone();
        move |kind: String| {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) || !w.get_running_repair().is_empty() {
                return;
            }
            w.set_running_repair(SharedString::from(&kind));
            let lang = state.lock().unwrap().lang();
            let weak_bg = weak.clone();
            let state_bg = state.clone();
            let refresh_svcs_done = spawn_services_refresh.clone();
            let kind_clone = kind.clone();
            std::thread::spawn(move || {
                let res = backend::execute_emergency_repair_sync_lang(&kind_clone, lang);
                let status = backend::read_system_status_sync_lang(lang).ok();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_running_repair(SharedString::default());
                        if let Some(ref st_now) = status {
                            apply_status_to_window_lang(&w, st_now, lang);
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
                        if status.is_some() {
                            UI_TRAY_HOOKS.with(|slot| {
                                if let Some(hooks) = slot.borrow().as_ref() {
                                    let _ = (hooks.sync)();
                                }
                            });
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_confirm_action(move |action| {
            let act = action.to_string();
            if act == "reboot" {
                if let Some(w) = weak.upgrade() {
                    if reject_if_demo(&w) {
                        return;
                    }
                    let mut st = state.lock().unwrap();
                    let lang = st.lang();
                    match backend::reboot_pc_sync_lang(lang) {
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
        let reject_if_demo = reject_if_demo.clone();
        window.on_open_backups_folder(move || {
            let Some(w) = weak.upgrade() else { return };
            if reject_if_demo(&w) {
                return;
            }
            let lang = state.lock().unwrap().lang();
            match backend::open_backups_folder_sync_lang(lang) {
                Ok(()) => state.lock().unwrap().push_log(
                    &w,
                    "info",
                    backend::tr(
                        lang,
                        "Opened logs and backups folder (Backups).",
                        "Открыта папка логов и резервных копий (Backups).",
                    ),
                ),
                Err(e) => state.lock().unwrap().push_log(&w, "error", e),
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let show_toast = show_toast.clone();
        window.on_copy_logs(move || {
            let Some(w) = weak.upgrade() else { return };
            let (formatted, lang) = {
                let st = state.lock().unwrap();
                if st.logs.is_empty() {
                    return;
                }
                let text = st
                    .logs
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
                    .join("\r\n");
                (text, st.lang())
            };
            match backend::copy_text_to_clipboard_sync_lang(&formatted, lang) {
                Ok(()) => {
                    let msg = backend::tr(
                        lang,
                        "Event log copied to clipboard.",
                        "Журнал событий скопирован в буфер обмена.",
                    );
                    show_toast(msg, false);
                    state.lock().unwrap().push_log(&w, "info", msg);
                }
                Err(e) => {
                    show_toast(&e, true);
                    state.lock().unwrap().push_log(&w, "error", e);
                }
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
                let current = w.get_logs();
                if let Some(vm) = current.as_any().downcast_ref::<VecModel<LogRowItem>>() {
                    vm.clear();
                } else {
                    w.set_logs(ModelRc::new(VecModel::from(Vec::<LogRowItem>::new())));
                }
            }
        });
    }

    // Event-driven tray command and transient tooltip drain (zero polling when hidden/minimized)
    let drain_tray_events: Rc<dyn Fn()> = {
        let weak = window.as_weak();
        let state = state.clone();
        let tray_controller = tray_controller.clone();
        let sync_tray = sync_tray.clone();
        let schedule_tray_tip_reset = schedule_tray_tip_reset.clone();
        let tray_rx = tray_rx.clone();
        let tray_tip_rx = tray_tip_rx.clone();
        let trigger_clean_ram = trigger_clean_ram.clone();
        let window_visible = window_visible.clone();
        let ram_poll_timer = ram_poll_timer.clone();
        let ram_poll_running = ram_poll_running.clone();
        let was_iconic_hint = was_iconic_hint.clone();
        let sync_ram_polling = sync_ram_polling.clone();
        let lang_flag = current_lang.clone();
        let reject_if_demo = reject_if_demo.clone();
        Rc::new(move || {
            let lang_now = lang_from_flag(&lang_flag);
            let tips: Vec<(String, String)> = tray_tip_rx
                .lock()
                .map(|rx| rx.try_iter().collect())
                .unwrap_or_default();
            if !tips.is_empty() {
                let mut updated = false;
                if let Some(ref ctrl) = *tray_controller.borrow() {
                    for (mode_str, detail) in &tips {
                        ctrl.set_action_tooltip_lang(mode_str, detail, lang_now);
                        updated = true;
                    }
                }
                if updated {
                    schedule_tray_tip_reset();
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
                            was_iconic_hint.store(false, Ordering::SeqCst);
                            let _ = w.show();
                            w.window().set_minimized(false);
                            let os_max = w.window().is_maximized();
                            if os_max != w.get_is_maximized() {
                                w.set_is_maximized(os_max);
                            }
                            w.invoke_focus_root();
                            if let Some(hwnd) = extract_window_hwnd(&w) {
                                bring_window_to_front(hwnd);
                            }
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
                        if let Some(w) = weak.upgrade() {
                            if reject_if_demo(&w) {
                                continue;
                            }
                        } else if demo_mode {
                            continue;
                        }
                        let timer_res = if TIMER_LOCKED.load(Ordering::SeqCst) {
                            backend::timer::unlock_timer_resolution().map(|ms| (false, ms))
                        } else {
                            backend::timer::lock_timer_resolution_05ms().map(|(ms, _)| (true, ms))
                        };
                        if let Some(w) = weak.upgrade() {
                            if let Ok(st) = backend::read_system_status_sync_lang(lang_now) {
                                apply_status_to_window_lang(&w, &st, lang_now);
                            }
                            let mut st = state.lock().unwrap();
                            match timer_res {
                                Ok((true, ms)) => {
                                    let msg = match lang_now {
                                        AppLanguage::En => {
                                            format!("Timer locked from tray: {:.3} ms.", ms)
                                        }
                                        AppLanguage::Ru => {
                                            format!("Таймер из трея зафиксирован: {:.3} мс.", ms)
                                        }
                                    };
                                    st.push_log(&w, "success", msg);
                                }
                                Ok((false, ms)) => {
                                    let msg = match lang_now {
                                        AppLanguage::En => format!(
                                            "Timer lock released from tray ({:.3} ms).",
                                            ms
                                        ),
                                        AppLanguage::Ru => format!(
                                            "Фиксация таймера из трея снята ({:.3} мс).",
                                            ms
                                        ),
                                    };
                                    st.push_log(&w, "info", msg);
                                }
                                Err(e) => st.push_log(&w, "error", e),
                            }
                        }
                        let _ = sync_tray();
                    }
                    TrayCommand::RebootPc => {
                        if let Some(w) = weak.upgrade() {
                            if reject_if_demo(&w) {
                                continue;
                            }
                        } else if demo_mode {
                            continue;
                        }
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
                                if backend::win_hw::confirm_reboot_dialog_win32_lang(lang_now) {
                                    let rb_res = backend::reboot_pc_sync_lang(lang_now);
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
                                    let _ = (weak_bg, state_bg, lang_now);
                                }
                            });
                        }
                    }
                    TrayCommand::ExitApp => {
                        window_visible.store(false, Ordering::SeqCst);
                        ram_poll_timer.stop();
                        ram_poll_running.store(false, Ordering::SeqCst);
                        was_iconic_hint.store(false, Ordering::SeqCst);
                        ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                        let _ = slint::quit_event_loop();
                        return;
                    }
                }
            }
        })
    };
    let sync_ram_ui: Rc<dyn Fn()> = {
        let sync_ram_polling = sync_ram_polling.clone();
        let weak = window.as_weak();
        Rc::new(move || {
            if let Some(w) = weak.upgrade() {
                let os_max = w.window().is_maximized();
                if os_max != w.get_is_maximized() {
                    w.set_is_maximized(os_max);
                }
                sync_ram_polling(&w);
            }
        })
    };
    UI_TRAY_HOOKS.with(|slot| {
        *slot.borrow_mut() = Some(UiTrayHooks {
            drain: drain_tray_events.clone(),
            sync: sync_tray.clone(),
            sync_ram: sync_ram_ui,
        });
    });

    // Background watcher thread (live mode only): Single-instance wake event, active_state.json changes, 60s Standby RAM auto-purge
    if !demo_mode {
        let weak_watcher = window.as_weak();
        let state_watcher = state.clone();
        let tray_tx_watcher = tray_tx.clone();
        let wake_tray_watcher = wake_tray_ui.clone();
        let runtime_root_watcher = runtime_root.clone();
        let lang_flag_watcher = current_lang.clone();
        let window_visible_watcher = window_visible.clone();
        let ram_poll_running_watcher = ram_poll_running.clone();
        let was_iconic_hint_watcher = was_iconic_hint.clone();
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
            #[cfg(target_os = "windows")]
            let mut was_hidden_or_iconic = false;

            if START_IN_TRAY.load(Ordering::SeqCst)
                && backend::read_current_mode_fast(&runtime_root_watcher) == "RestoringPending"
                && PENDING_RESTORE_TRIGGERED
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                let lang = lang_from_flag(&lang_flag_watcher);
                let pre_restore_elapsed =
                    backend::read_active_session_elapsed_secs(&runtime_root_watcher);
                let restore_res = backend::run_finish_pending_restore_sync_lang(lang);
                let st_after = backend::read_system_status_sync_lang(lang).ok();
                let weak_ui = weak_watcher.clone();
                let state_ui = state_watcher.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_ui.upgrade() {
                        let new_mode = st_after.as_ref().map(|s| s.mode.as_str()).unwrap_or("");
                        if let Some(ref st_now) = st_after {
                            apply_status_to_window_lang(&w, st_now, lang);
                        }
                        let mut st = state_ui.lock().unwrap();
                        match restore_res {
                            Ok(r) => {
                                let ok = r.success;
                                st.push_log(
                                    &w,
                                    if ok { "success" } else { "error" },
                                    r.message,
                                );
                                if ok && new_mode == "Normal" {
                                    st.session_started_at = None;
                                    if let Some(secs) = pre_restore_elapsed {
                                        st.last_session_duration_secs = Some(secs);
                                    }
                                    st.clean_rollback_done = true;
                                    st.theme_prefs.record_clean_session_rollback();
                                    let _ = st.theme_prefs.save_to_runtime(&st.runtime_root);
                                    w.set_show_star_banner(
                                        st.theme_prefs.should_show_star_banner(false),
                                    );
                                }
                            }
                            Err(e) => st.push_log(&w, "error", e),
                        }
                    }
                    UI_TRAY_HOOKS.with(|slot| {
                        if let Some(hooks) = slot.borrow().as_ref() {
                            let _ = (hooks.sync)();
                        }
                    });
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
                    wake_tray_watcher();
                }

                #[cfg(target_os = "windows")]
                if window_visible_watcher.load(Ordering::SeqCst)
                    && !ram_poll_running_watcher.load(Ordering::SeqCst)
                {
                    let hwnd = ICON_APPLIED_HWND.load(Ordering::Relaxed);
                    if hwnd != 0 {
                        if !backend::win_hw::is_window_visible_non_iconic(hwnd) {
                            was_hidden_or_iconic = true;
                        } else if was_hidden_or_iconic
                            || was_iconic_hint_watcher.swap(false, Ordering::SeqCst)
                        {
                            was_hidden_or_iconic = false;
                            let _ = slint::invoke_from_event_loop(|| {
                                let sync_ram = UI_TRAY_HOOKS
                                    .with(|slot| slot.borrow().as_ref().map(|h| h.sync_ram.clone()));
                                if let Some(sync_fn) = sync_ram {
                                    sync_fn();
                                }
                            });
                        }
                    }
                }
                #[cfg(not(target_os = "windows"))]
                let _ = (
                    &window_visible_watcher,
                    &ram_poll_running_watcher,
                    &was_iconic_hint_watcher,
                );

                let sig = std::fs::metadata(&active_state_path)
                    .ok()
                    .map(|m| (m.modified().ok(), m.len()));
                if sig != last_sig {
                    last_sig = sig;
                    backend::invalidate_active_state_cache();
                    let mode_after = backend::read_current_mode_fast(&runtime_root_watcher);
                    if mode_after == "Gaming" && !TIMER_LOCKED.load(Ordering::SeqCst) {
                        let t_cfg = backend::load_tuning_from_disk(&runtime_root_watcher);
                        if t_cfg.auto_lock_timer_in_gaming {
                            let _ = backend::timer::lock_timer_resolution_05ms();
                        }
                    }
                    let weak_ui = weak_watcher.clone();
                    let lang_now = lang_from_flag(&lang_flag_watcher);
                    let st_after = backend::read_system_status_sync_lang(lang_now).ok();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = weak_ui.upgrade() {
                            if let Some(ref st) = st_after {
                                apply_status_to_window_lang(&w, st, lang_now);
                            }
                        }
                        UI_TRAY_HOOKS.with(|slot| {
                            if let Some(hooks) = slot.borrow().as_ref() {
                                let _ = (hooks.sync)();
                            }
                        });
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
        if !demo_mode {
            match launch_opts.tab_override {
                Some(1) => spawn_processes_refresh(),
                Some(2) => spawn_services_refresh(),
                Some(3) => {
                    let weak_bg = window.as_weak();
                    std::thread::spawn(move || {
                        if let Ok(auto_st) = backend::get_autostart_status_sync_lang(active_lang) {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w) = weak_bg.upgrade() {
                                    apply_autostart_to_window(&w, &auto_st);
                                }
                            });
                        }
                    });
                }
                Some(5) => spawn_scan_fps_advisor(),
                _ => {}
            }
        }
        window_visible.store(true, Ordering::SeqCst);
        if launch_opts.mini_hud {
            window.set_mini_hud(true);
            window
                .window()
                .set_size(slint::LogicalSize::new(388.0, 248.0));
        }
        let _ = window.show();
        if launch_opts.mini_hud {
            window
                .window()
                .set_size(slint::LogicalSize::new(388.0, 248.0));
            let weak_defer = window.as_weak();
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                if let Some(w_def) = weak_defer.upgrade() {
                    if w_def.get_mini_hud() {
                        w_def
                            .window()
                            .set_size(slint::LogicalSize::new(388.0, 248.0));
                    }
                }
            });
        }
        window.invoke_focus_root();
        if let Some(hwnd) = extract_window_hwnd(&window) {
            bring_window_to_front(hwnd);
        }
        // Повторяем подъём на первом тике цикла событий, когда winit уже показал HWND.
        let weak_front = window.as_weak();
        let vis_front = window_visible.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if vis_front.load(Ordering::SeqCst) {
                if let Some(w_front) = weak_front.upgrade() {
                    if let Some(hwnd) = extract_window_hwnd(&w_front) {
                        bring_window_to_front(hwnd);
                    }
                    w_front.invoke_focus_root();
                }
            }
        });
        sync_window_dwm_chrome_with_options(
            &window,
            get_theme_by_id(theme_prefs.theme),
            theme_prefs.hud_mode || launch_opts.mini_hud,
        );
        sync_ram_polling(&window);
    }

    let _ = slint::run_event_loop_until_quit();
    auto_watch_timer.stop();
    state
        .lock()
        .unwrap()
        .bench_cancel_flag
        .store(true, Ordering::SeqCst);
    if !demo_mode {
        let cur_mode = backend::read_current_mode_fast(&runtime_root);
        if cur_mode != "Gaming"
            && cur_mode != "Armed"
            && backend::quick_boost_state_path(&runtime_root).exists()
        {
            let _ = backend::disengage_quick_boost_native(
                &runtime_root,
                false,
                lang_from_flag(&current_lang),
            );
        }
    }
    UI_TRAY_HOOKS.with(|slot| {
        *slot.borrow_mut() = None;
    });
    UI_TOAST_HOOK.with(|slot| {
        *slot.borrow_mut() = None;
    });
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
        for tab in 0..=5 {
            assert!(!should_poll_live_ram(false, false, false, tab));
            assert!(!should_poll_live_ram(false, false, true, tab));
            assert!(!should_poll_live_ram(true, true, false, tab));
            assert!(!should_poll_live_ram(true, true, true, tab));
            assert!(!should_poll_live_ram_with_mode(true, false, false, tab, true));
            assert!(!should_poll_live_ram_with_mode(true, false, true, tab, true));
        }

        assert!(should_poll_live_ram(true, false, false, 0));
        assert!(should_poll_live_ram_with_mode(true, false, false, 0, false));
        for tab in 1..=5 {
            assert!(!should_poll_live_ram(true, false, false, tab));
            assert!(!should_poll_live_ram_with_mode(true, false, false, tab, false));
            assert!(should_poll_live_ram(true, false, true, tab));
            assert!(should_poll_live_ram_with_mode(true, false, true, tab, false));
        }
        assert!(should_poll_live_ram(true, false, true, 0));
        assert!(should_poll_live_ram_with_mode(true, false, true, 0, false));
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

    #[test]
    fn test_bilingual_switching_across_all_8_themes_and_preview_about_rendering() {
        let (window, sw_window) = init_headless_window(860, 600);
        apply_fonts_to_window(&window);
        let bd = backend::build_demo_ram_breakdown();

        for lang in [AppLanguage::Ru, AppLanguage::En] {
            for t in all_themes() {
                let mut prefs = ThemePreferences::default_with_language(lang);
                prefs.select_theme(t.id);
                apply_ui_prefs_to_window(&window, &prefs);
                assert_eq!(window.get_is_en(), lang.is_en());
                assert_eq!(window.global::<ThemeTokens>().get_is_en(), lang.is_en());
                assert_eq!(
                    window.global::<ThemeTokens>().get_active_theme_name().as_str(),
                    t.display_name(lang)
                );
                assert_eq!(
                    window.get_theme_card_0().name_ru.as_str(),
                    all_themes()[0].display_name(lang)
                );
                assert_eq!(
                    window.get_theme_card_7().name_ru.as_str(),
                    all_themes()[7].display_name(lang)
                );
            }

            apply_language_to_window(&window, lang);
            apply_ram_breakdown_to_window(&window, &bd);
            let total_lbl = window.get_ram_total_label().to_string();
            if lang == AppLanguage::En {
                assert!(total_lbl.ends_with("GB"));
            } else {
                assert!(total_lbl.ends_with("ГБ"));
            }

            let demo_status = backend::build_demo_system_status(lang);
            apply_status_to_window_lang(&window, &demo_status, lang);
            window.set_demo_mode(true);
            window.set_show_star_banner(true);
            window.set_toast_text(SharedString::from(backend::tr(
                lang,
                "Report copied for Discord / Reddit!",
                "Отчёт скопирован для Discord / Reddit!",
            )));
            window.set_mini_hud(false);
            window.set_active_tab(0);
            let _ = render_software_frame(&window, &sw_window, 860, 600);

            window.set_about_visible(true);
            let _ = render_software_frame(&window, &sw_window, 960, 680);
            window.set_about_visible(false);
        }
    }

    #[test]
    fn test_sync_keyed_vec_model_preserves_instance_on_filter_removal() {
        let model_rc = ModelRc::new(VecModel::from(vec![
            ServiceRowItem {
                name: SharedString::from("SvcA"),
                display_name: SharedString::from("A"),
                disable_in_gaming: true,
                ..Default::default()
            },
            ServiceRowItem {
                name: SharedString::from("SvcB"),
                display_name: SharedString::from("B"),
                disable_in_gaming: true,
                ..Default::default()
            },
            ServiceRowItem {
                name: SharedString::from("SvcC"),
                display_name: SharedString::from("C"),
                disable_in_gaming: true,
                ..Default::default()
            },
        ]));
        let ptr_before = model_rc.as_any().downcast_ref::<VecModel<ServiceRowItem>>().unwrap() as *const _;
        let next = vec![
            ServiceRowItem {
                name: SharedString::from("SvcA"),
                display_name: SharedString::from("A"),
                disable_in_gaming: true,
                ..Default::default()
            },
            ServiceRowItem {
                name: SharedString::from("SvcC"),
                display_name: SharedString::from("C"),
                disable_in_gaming: true,
                ..Default::default()
            },
        ];
        assert!(sync_keyed_vec_model(&model_rc, next, |r| r.name.as_str()).is_ok());
        let vm = model_rc.as_any().downcast_ref::<VecModel<ServiceRowItem>>().unwrap();
        assert_eq!(vm as *const _, ptr_before);
        assert_eq!(vm.row_count(), 2);
        assert_eq!(vm.row_data(0).unwrap().name.as_str(), "SvcA");
        assert_eq!(vm.row_data(1).unwrap().name.as_str(), "SvcC");
    }

    #[test]
    fn test_sync_keyed_vec_model_handles_reorder_insert_update_and_fallback() {
        let row = |name: &str, display: &str, dis: bool| ServiceRowItem {
            name: SharedString::from(name),
            display_name: SharedString::from(display),
            disable_in_gaming: dis,
            ..Default::default()
        };
        let model_rc = ModelRc::new(VecModel::from(vec![
            row("A", "a", false),
            row("B", "b", false),
            row("C", "c", false),
            row("D", "d", false),
        ]));
        let ptr_before =
            model_rc.as_any().downcast_ref::<VecModel<ServiceRowItem>>().unwrap() as *const _;

        // Move D to front, update B, preserve A/B/C without wiping intervening entries
        let reordered = vec![
            row("D", "d-updated", true),
            row("A", "a", false),
            row("B", "b-updated", true),
            row("C", "c", false),
        ];
        assert!(sync_keyed_vec_model(&model_rc, reordered, |r| r.name.as_str()).is_ok());
        let vm = model_rc.as_any().downcast_ref::<VecModel<ServiceRowItem>>().unwrap();
        assert_eq!(vm as *const _, ptr_before);
        let got: Vec<_> = (0..vm.row_count())
            .map(|i| {
                let r = vm.row_data(i).unwrap();
                (r.name.to_string(), r.display_name.to_string(), r.disable_in_gaming)
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("D".into(), "d-updated".into(), true),
                ("A".into(), "a".into(), false),
                ("B".into(), "b-updated".into(), true),
                ("C".into(), "c".into(), false),
            ]
        );

        // Mixed remove (A), insert (E at front, F at tail), keep order D -> C -> B
        let mixed = vec![
            row("E", "e", false),
            row("D", "d-updated", true),
            row("C", "c", false),
            row("B", "b-updated", true),
            row("F", "f", false),
        ];
        assert!(sync_keyed_vec_model(&model_rc, mixed, |r| r.name.as_str()).is_ok());
        let names: Vec<String> = (0..vm.row_count())
            .map(|i| vm.row_data(i).unwrap().name.to_string())
            .collect();
        assert_eq!(names, vec!["E", "D", "C", "B", "F"]);

        // Non-VecModel fallback returns owned Vec untouched without cloning
        let empty_default: ModelRc<ServiceRowItem> = ModelRc::default();
        let fallback_rows = vec![row("X", "x", false)];
        let returned = sync_keyed_vec_model(&empty_default, fallback_rows, |r| r.name.as_str())
            .expect_err("default ModelRc should return Err(next)");
        assert_eq!(returned.len(), 1);
        assert_eq!(returned[0].name.as_str(), "X");
    }

    #[test]
    fn test_merge_offline_services_lists_preserves_live_rows_and_updates_membership() {
        let make_svc = |name: &str, display_name: &str, status: &str, membership: &str, is_core_locked: bool, disable_in_gaming: bool| InstalledServiceItem {
            name: name.to_string(),
            display_name: display_name.to_string(),
            status: status.to_string(),
            start_type: String::new(),
            category: String::new(),
            membership: membership.to_string(),
            is_core_locked,
            disable_in_gaming,
            summary_ru: String::new(),
            summary_en: String::new(),
            can_disable_hint: String::new(),
            can_disable_hint_en: String::new(),
            safety_level: String::new(),
        };
        let prev = ServicesLists {
            blacklist: Vec::new(),
            whitelist: Vec::new(),
            whitelist_descriptions: std::collections::HashMap::new(),
            whitelist_items: Vec::new(),
            all_installed_services: vec![
                make_svc("WSearch", "Windows Search", "Running", "blacklist", false, true),
                make_svc("Spooler", "Print Spooler", "Stopped", "blacklist", false, true),
                make_svc("WinDefend", "Defender", "Running", "core", true, false),
            ],
            wifi_active: true,
            feature_packs: Vec::new(),
        };
        let offline = ServicesLists {
            blacklist: vec![backend::BlacklistServiceItem {
                name: "Spooler".to_string(),
                display_name: String::new(),
                category: String::new(),
                reason: String::new(),
                status: String::new(),
                start_type: String::new(),
                summary_ru: String::new(),
                summary_en: String::new(),
                can_disable_hint: String::new(),
                can_disable_hint_en: String::new(),
                safety_level: String::new(),
            }],
            whitelist: vec!["WSearch".to_string()],
            whitelist_descriptions: std::collections::HashMap::new(),
            whitelist_items: Vec::new(),
            all_installed_services: Vec::new(),
            wifi_active: false,
            feature_packs: Vec::new(),
        };
        let merged = merge_offline_services_lists(&prev, offline);
        assert!(merged.wifi_active);
        assert_eq!(merged.all_installed_services.len(), 3);
        let ws = &merged.all_installed_services[0];
        assert_eq!(ws.status, "Running");
        assert_eq!(ws.membership, "whitelist");
        assert!(!ws.disable_in_gaming);
        let sp = &merged.all_installed_services[1];
        assert_eq!(sp.status, "Stopped");
        assert_eq!(sp.membership, "blacklist");
        assert!(sp.disable_in_gaming);
        let wd = &merged.all_installed_services[2];
        assert_eq!(wd.membership, "core");
        assert!(!wd.disable_in_gaming);
    }

    #[test]
    fn test_fps_lab_tab_renders_in_demo_mode_bilingual() {
        let (window, sw_window) = init_headless_window(960, 680);
        apply_fonts_to_window(&window);
        for lang in [AppLanguage::Ru, AppLanguage::En] {
            let mut prefs = ThemePreferences::default_with_language(lang);
            prefs.select_theme(ThemeId::EmeraldOps);
            apply_ui_prefs_to_window(&window, &prefs);
            let mut st = UiAppState {
                runtime_root: PathBuf::new(),
                demo_mode: true,
                demo_read_root: None,
                theme_prefs: prefs,
                saved_full_size: None,
                tuning: TuningConfig::default(),
                latest_update_info: None,
                processes_snap: None,
                services_lists: None,
                session_started_at: None,
                last_session_duration_secs: None,
                clean_rollback_done: false,
                loading_processes: false,
                loading_services: false,
                toggling_autostart: false,
                cleaning_ram: false,
                process_filter: "all".to_string(),
                process_search: String::new(),
                process_show_os_core: false,
                service_filter: "all".to_string(),
                service_search: String::new(),
                services_search_cache: Vec::new(),
                logs: Vec::new(),
                advisor_scanned_once: false,
                last_advisor_report: None,
                last_quick_boost_status: None,
                last_jitter_probe: None,
                bench_duration_secs: 15,
                bench_slot_a: None,
                bench_slot_b: None,
                bench_cancel_flag: Arc::new(AtomicBool::new(false)),
            };
            populate_demo_fps_lab(&mut st, &window, lang);
            window.set_demo_mode(true);
            window.set_mini_hud(false);
            window.set_active_tab(5);
            assert!(window.get_quick_boost_active());
            assert!(window.get_advisor_items().row_count() >= 5);
            assert!(window.get_appcompat_rules().row_count() >= 1);
            assert!(!window.get_bench_delta_summary().is_empty());
            window.set_toast_text(SharedString::default());
            let (base_pixels, _) = render_software_frame(&window, &sw_window, 960, 680);
            window.set_toast_is_error(false);
            window.set_toast_text(SharedString::from(match lang {
                AppLanguage::Ru => "Демо-режим: системные изменения отключены",
                AppLanguage::En => "Demo mode: system changes are disabled",
            }));
            let (toast_pixels, _) = render_software_frame(&window, &sw_window, 960, 680);
            let top_diff = (0..(960usize * 520))
                .filter(|&i| base_pixels[i] != toast_pixels[i])
                .count();
            assert_eq!(top_diff, 0, "toast overlay must not cover upper window ({lang:?})");
            let bottom_right_diff = (580usize..650)
                .flat_map(|y| (500usize..950).map(move |x| y * 960 + x))
                .filter(|&i| base_pixels[i] != toast_pixels[i])
                .count();
            assert!(
                bottom_right_diff > 500,
                "toast overlay must render visibly in bottom-right corner ({lang:?})"
            );
            window.set_toast_text(SharedString::default());
        }
    }
}