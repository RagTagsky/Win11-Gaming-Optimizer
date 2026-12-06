use std::cell::{Cell, RefCell};
use std::sync::{mpsc, Arc, Mutex, Once, OnceLock};

use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::themes::AppLanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenWindow,
    ToggleMode,
    CleanRam,
    ToggleTimer,
    RebootPc,
    ExitApp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStateSnapshot {
    pub mode: String,
    pub timer_locked: bool,
    pub mode_action_busy: bool,
    pub lang: AppLanguage,
}

impl Default for TrayStateSnapshot {
    fn default() -> Self {
        Self {
            mode: "Normal".to_string(),
            timer_locked: false,
            mode_action_busy: false,
            lang: AppLanguage::Ru,
        }
    }
}

pub const TRAY_MENU_ITEM_IDS: &[&str] = &[
    "tray-status",
    "tray-open",
    "tray-toggle",
    "tray-clean-ram",
    "tray-timer",
    "tray-reboot",
    "tray-exit",
];

pub fn tray_menu_item_ids() -> &'static [&'static str] {
    TRAY_MENU_ITEM_IDS
}

pub fn build_tray_icon_rgba(mode: &str) -> (Vec<u8>, u32, u32) {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let (fill_r, fill_g, fill_b, rim_r, rim_g, rim_b) = match mode {
        "Gaming" => (34u8, 197u8, 94u8, 21u8, 128u8, 61u8),
        "Armed" | "RestoringPending" => (245u8, 158u8, 11u8, 180u8, 83u8, 9u8),
        _ => (239u8, 68u8, 68u8, 185u8, 28u8, 28u8),
    };

    let center = 15.5_f32;
    let outer_r = 14.5_f32;
    let rim_inner_r = 12.2_f32;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = (y * SIZE + x) * 4;
            if dist <= outer_r {
                let alpha = if dist > outer_r - 1.1 {
                    ((outer_r - dist) / 1.1).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let (r, g, b) = if dist >= rim_inner_r {
                    (rim_r, rim_g, rim_b)
                } else {
                    (fill_r, fill_g, fill_b)
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = (alpha * 255.0).round() as u8;
            }
        }
    }

    (rgba, SIZE as u32, SIZE as u32)
}

pub fn mode_to_tray_meta_lang(
    mode: &str,
    lang: AppLanguage,
) -> (&'static str, &'static str, &'static str) {
    match (mode, lang) {
        ("Gaming", AppLanguage::En) => (
            "Status: Gaming Mode Active",
            "Ultra Gaming Mode — Gaming Mode Active (Green)",
            "Restore Normal Mode",
        ),
        ("Gaming", AppLanguage::Ru) => (
            "Статус: Игровой режим активен",
            "Ultra Gaming Mode — Игровой режим активен (зелёный)",
            "Вернуть штатный режим",
        ),
        ("Armed", AppLanguage::En) => (
            "Status: Reboot Pending",
            "Ultra Gaming Mode — Reboot Pending (Amber)",
            "Restore Normal Mode",
        ),
        ("Armed", AppLanguage::Ru) => (
            "Статус: Ожидает перезагрузки",
            "Ultra Gaming Mode — Ожидает перезагрузки (оранжевый)",
            "Вернуть штатный режим",
        ),
        ("RestoringPending", AppLanguage::En) => (
            "Status: Restore Incomplete",
            "Ultra Gaming Mode — Incomplete Profile Restore (Amber)",
            "Finish Restore",
        ),
        ("RestoringPending", AppLanguage::Ru) => (
            "Статус: Требуется завершить восстановление",
            "Ultra Gaming Mode — Незавершённое восстановление профиля (оранжевый)",
            "Завершить восстановление",
        ),
        (_, AppLanguage::En) => (
            "Status: Normal Mode (Idle)",
            "Ultra Gaming Mode — Normal Mode (Red)",
            "Enable Gaming Mode",
        ),
        (_, AppLanguage::Ru) => (
            "Статус: Штатный режим (неактивен)",
            "Ultra Gaming Mode — Штатный режим (красный)",
            "Включить игровой режим",
        ),
    }
}

pub fn mode_to_tray_meta(mode: &str) -> (&'static str, &'static str, &'static str) {
    mode_to_tray_meta_lang(mode, AppLanguage::Ru)
}

pub fn tray_static_labels(lang: AppLanguage) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    match lang {
        AppLanguage::En => (
            "Open Control Panel",
            "Purge RAM Cache (Standby List)",
            "Timer 0.500 ms",
            "Reboot PC...",
            "Exit (Close from Tray)",
        ),
        AppLanguage::Ru => (
            "Открыть панель управления",
            "Очистить кэш ОЗУ (Standby List)",
            "Таймер 0.500 мс",
            "Перезагрузить ПК...",
            "Выход (закрыть из трея)",
        ),
    }
}

pub fn map_menu_id_to_command(id: &str) -> Option<TrayCommand> {
    match id {
        "tray-open" => Some(TrayCommand::OpenWindow),
        "tray-toggle" => Some(TrayCommand::ToggleMode),
        "tray-clean-ram" => Some(TrayCommand::CleanRam),
        "tray-timer" => Some(TrayCommand::ToggleTimer),
        "tray-reboot" => Some(TrayCommand::RebootPc),
        "tray-exit" => Some(TrayCommand::ExitApp),
        _ => None,
    }
}

type DispatchTarget = (mpsc::Sender<TrayCommand>, Option<Arc<dyn Fn() + Send + Sync>>);

static TRAY_DISPATCH_TARGET: OnceLock<Mutex<Option<DispatchTarget>>> = OnceLock::new();
static TRAY_HANDLERS_INIT: Once = Once::new();

fn dispatch_tray_command(cmd: TrayCommand) {
    let slot = TRAY_DISPATCH_TARGET.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = slot.lock() {
        if let Some((tx, wake_ui)) = guard.as_ref() {
            let _ = tx.send(cmd);
            if let Some(wake) = wake_ui {
                wake();
            }
        }
    }
}

fn install_global_tray_handlers() {
    TRAY_HANDLERS_INIT.call_once(|| {
        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
            let is_left_click_up = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            if is_left_click_up {
                dispatch_tray_command(TrayCommand::OpenWindow);
            }
        }));

        MenuEvent::set_event_handler(Some(|event: MenuEvent| {
            if let Some(cmd) = map_menu_id_to_command(event.id().as_ref()) {
                dispatch_tray_command(cmd);
            }
        }));
    });
}

/// Native system tray controller owned strictly by the UI thread.
pub struct TrayController {
    tray: TrayIcon,
    status_item: MenuItem,
    open_item: MenuItem,
    toggle_item: MenuItem,
    clean_ram_item: MenuItem,
    timer_item: CheckMenuItem,
    reboot_item: MenuItem,
    exit_item: MenuItem,
    last_mode: RefCell<String>,
    last_lang: Cell<AppLanguage>,
    last_timer_locked: Cell<bool>,
    last_busy: Cell<bool>,
    transient_tooltip_until: Cell<Option<std::time::Instant>>,
}

impl TrayController {
    pub fn new(
        initial: &TrayStateSnapshot,
        cmd_tx: mpsc::Sender<TrayCommand>,
        wake_ui: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let slot = TRAY_DISPATCH_TARGET.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = slot.lock() {
            *guard = Some((cmd_tx, wake_ui));
        }
        install_global_tray_handlers();

        let lang = initial.lang;
        let (status_text, tooltip, toggle_text) = mode_to_tray_meta_lang(&initial.mode, lang);
        let (open_lbl, clean_lbl, timer_lbl, reboot_lbl, exit_lbl) = tray_static_labels(lang);
        let safe_initial_tooltip = truncate_tray_tooltip(tooltip);
        let (rgba, w, h) = build_tray_icon_rgba(&initial.mode);
        let icon = Icon::from_rgba(rgba, w, h).map_err(|e| match lang {
            AppLanguage::En => format!("Failed to create tray icon: {}", e),
            AppLanguage::Ru => format!("Не удалось создать иконку трея: {}", e),
        })?;

        let status_item = MenuItem::with_id("tray-status", status_text, false, None);
        let sep1 = PredefinedMenuItem::separator();
        let open_item = MenuItem::with_id("tray-open", open_lbl, true, None);
        let sep2 = PredefinedMenuItem::separator();
        let toggle_item =
            MenuItem::with_id("tray-toggle", toggle_text, !initial.mode_action_busy, None);
        let clean_ram_item = MenuItem::with_id("tray-clean-ram", clean_lbl, true, None);
        let timer_item = CheckMenuItem::with_id(
            "tray-timer",
            timer_lbl,
            true,
            initial.timer_locked,
            None,
        );
        let reboot_item = MenuItem::with_id("tray-reboot", reboot_lbl, true, None);
        let sep3 = PredefinedMenuItem::separator();
        let exit_item = MenuItem::with_id("tray-exit", exit_lbl, true, None);

        let items: [&dyn IsMenuItem; 10] = [
            &status_item,
            &sep1,
            &open_item,
            &sep2,
            &toggle_item,
            &clean_ram_item,
            &timer_item,
            &reboot_item,
            &sep3,
            &exit_item,
        ];
        let menu = Menu::with_items(&items).map_err(|e| match lang {
            AppLanguage::En => format!("Failed to build tray menu: {}", e),
            AppLanguage::Ru => format!("Не удалось построить меню трея: {}", e),
        })?;

        let tray = TrayIconBuilder::new()
            .with_id("ugm-tray")
            .with_icon(icon)
            .with_tooltip(&safe_initial_tooltip)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| match lang {
                AppLanguage::En => format!("Failed to register system tray icon: {}", e),
                AppLanguage::Ru => format!("Не удалось создать иконку в системном трее: {}", e),
            })?;

        Ok(Self {
            tray,
            status_item,
            open_item,
            toggle_item,
            clean_ram_item,
            timer_item,
            reboot_item,
            exit_item,
            last_mode: RefCell::new(initial.mode.clone()),
            last_lang: Cell::new(lang),
            last_timer_locked: Cell::new(initial.timer_locked),
            last_busy: Cell::new(initial.mode_action_busy),
            transient_tooltip_until: Cell::new(None),
        })
    }

    pub fn set_language(&self, lang: AppLanguage) {
        if self.last_lang.get() == lang {
            return;
        }
        self.last_lang.set(lang);
        let mode = self.last_mode.borrow().clone();
        let (status_text, tooltip, toggle_text) = mode_to_tray_meta_lang(&mode, lang);
        let (open_lbl, clean_lbl, timer_lbl, reboot_lbl, exit_lbl) = tray_static_labels(lang);
        self.status_item.set_text(status_text);
        self.open_item.set_text(open_lbl);
        self.toggle_item.set_text(toggle_text);
        self.clean_ram_item.set_text(clean_lbl);
        self.timer_item.set_text(timer_lbl);
        self.reboot_item.set_text(reboot_lbl);
        self.exit_item.set_text(exit_lbl);
        self.transient_tooltip_until.set(None);
        self.set_tooltip(tooltip);
    }

    pub fn sync_state(&self, state: &TrayStateSnapshot) {
        let mut transient_expired = false;
        if let Some(until) = self.transient_tooltip_until.get() {
            if std::time::Instant::now() >= until {
                self.transient_tooltip_until.set(None);
                transient_expired = true;
            }
        }

        let lang_changed = self.last_lang.get() != state.lang;
        if lang_changed {
            self.last_lang.set(state.lang);
            let (open_lbl, clean_lbl, timer_lbl, reboot_lbl, exit_lbl) =
                tray_static_labels(state.lang);
            self.open_item.set_text(open_lbl);
            self.clean_ram_item.set_text(clean_lbl);
            self.timer_item.set_text(timer_lbl);
            self.reboot_item.set_text(reboot_lbl);
            self.exit_item.set_text(exit_lbl);
        }

        let mode_changed = {
            let mut prev = self.last_mode.borrow_mut();
            if *prev != state.mode {
                *prev = state.mode.clone();
                true
            } else {
                false
            }
        };

        if mode_changed || lang_changed {
            self.transient_tooltip_until.set(None);
            let (status_text, tooltip, toggle_text) =
                mode_to_tray_meta_lang(&state.mode, state.lang);
            self.status_item.set_text(status_text);
            self.toggle_item.set_text(toggle_text);
            if mode_changed {
                let (rgba, w, h) = build_tray_icon_rgba(&state.mode);
                if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
                    let _ = self.tray.set_icon(Some(icon));
                }
            }
            self.set_tooltip(tooltip);
        } else if transient_expired {
            let (_, tooltip, _) = mode_to_tray_meta_lang(&state.mode, state.lang);
            self.set_tooltip(tooltip);
        }

        if self.last_timer_locked.get() != state.timer_locked {
            self.last_timer_locked.set(state.timer_locked);
            self.timer_item.set_checked(state.timer_locked);
        }

        if self.last_busy.get() != state.mode_action_busy {
            self.last_busy.set(state.mode_action_busy);
            self.toggle_item.set_enabled(!state.mode_action_busy);
        }
    }

    pub fn set_tooltip(&self, tooltip: &str) {
        let safe = truncate_tray_tooltip(tooltip);
        let _ = self.tray.set_tooltip(Some(&safe));
    }

    pub fn set_action_tooltip(&self, mode: &str, detail: &str) {
        self.set_action_tooltip_lang(mode, detail, self.last_lang.get());
    }

    pub fn set_action_tooltip_lang(&self, mode: &str, detail: &str, lang: AppLanguage) {
        self.transient_tooltip_until
            .set(Some(std::time::Instant::now() + std::time::Duration::from_secs(6)));
        let (_, base_tooltip, _) = mode_to_tray_meta_lang(mode, lang);
        let combined = format!("{} · {}", base_tooltip, detail.trim());
        self.set_tooltip(&combined);
    }

    pub fn set_toggle_enabled(&self, enabled: bool) {
        self.last_busy.set(!enabled);
        self.toggle_item.set_enabled(enabled);
    }
}

pub fn truncate_tray_tooltip(raw: &str) -> String {
    const MAX_UTF16_UNITS: usize = 120;
    let single_line: String = raw
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    if single_line.encode_utf16().count() <= MAX_UTF16_UNITS {
        return single_line;
    }
    let mut out = String::new();
    let mut units = 0usize;
    for ch in single_line.chars() {
        let len = ch.len_utf16();
        if units + len + 1 > MAX_UTF16_UNITS {
            out.push('…');
            break;
        }
        out.push(ch);
        units += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tray_tooltip_clamping_and_commands() {
        assert_eq!(map_menu_id_to_command("tray-open"), Some(TrayCommand::OpenWindow));
        assert_eq!(map_menu_id_to_command("tray-exit"), Some(TrayCommand::ExitApp));
        let long_ru = "Ultra Gaming Mode — ".to_string() + &"Длинное сообщение о памяти ".repeat(6);
        let clamped = truncate_tray_tooltip(&long_ru);
        assert!(clamped.encode_utf16().count() <= 120);
        assert!(clamped.ends_with('…'));

        for mode in ["Normal", "Armed", "Gaming", "RestoringPending"] {
            let (st_en, tip_en, tog_en) = mode_to_tray_meta_lang(mode, AppLanguage::En);
            let (st_ru, tip_ru, tog_ru) = mode_to_tray_meta_lang(mode, AppLanguage::Ru);
            assert!(!st_en.is_empty() && !tip_en.is_empty() && !tog_en.is_empty());
            assert!(!st_ru.is_empty() && !tip_ru.is_empty() && !tog_ru.is_empty());
            assert_ne!(st_en, st_ru);
            assert_ne!(tog_en, tog_ru);
        }
        let (o_en, c_en, t_en, r_en, e_en) = tray_static_labels(AppLanguage::En);
        let (o_ru, c_ru, t_ru, r_ru, e_ru) = tray_static_labels(AppLanguage::Ru);
        assert_ne!(o_en, o_ru);
        assert_ne!(c_en, c_ru);
        assert_ne!(t_en, t_ru);
        assert_ne!(r_en, r_ru);
        assert_ne!(e_en, e_ru);
    }
}
