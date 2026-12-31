//! Нативный движок карантина и восстановления автозагрузки: Run-ветки реестра,
//! ярлыки `.lnk`/`.url` и UWP-задачи `AppModel`. Структуры данных совместимы
//! с `active_state.json`, который создаёт `Core/StateEngine.ps1`.
use std::fs;
use std::path::{Path, PathBuf};

use crate::backend::processes::startup_entry_matches_process;
use crate::backend::types::is_protected_process_name;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StartupRegistryEntry {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Value")]
    pub value: String,
    #[serde(rename = "Scope")]
    pub scope: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StartupShortcutEntry {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "FolderTag")]
    pub folder_tag: String,
    #[serde(rename = "OriginalFolder")]
    pub original_folder: String,
    #[serde(rename = "OriginalPath")]
    pub original_path: String,
    #[serde(rename = "QuarantinePath")]
    pub quarantine_path: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AppModelStartupTaskEntry {
    #[serde(rename = "Package")]
    pub package: String,
    #[serde(rename = "TaskId")]
    pub task_id: String,
    #[serde(rename = "RegistryPath")]
    pub registry_path: String,
    #[serde(rename = "OriginalState")]
    pub original_state: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreScope {
    All,
    System,
    User,
}

/// Имя значения реестра, безопасное для записи (без path traversal).
pub fn is_safe_registry_value_name(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && t.chars().count() <= 255
        && !t.contains(['\\', '/', '\r', '\n'])
        && !t.contains("..")
}

const UWP_APPMODEL_REL_ROOT: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

const MAX_SHORTCUT_READ_BYTES: u64 = 1024 * 1024;

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let sb = s.as_bytes();
    let pb = prefix.as_bytes();
    if sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb) {
        Some(&s[pb.len()..])
    } else {
        None
    }
}

/// Нормализация `RegistryPath` из legacy `active_state.json` в подветку HKCU `AppModel\SystemAppData`.
pub fn normalize_hkcu_subkey(raw_ps_path: &str) -> Option<&str> {
    let trimmed = raw_ps_path.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains(['/', '\r', '\n']) {
        return None;
    }
    let mut rel = trimmed;
    for prefix in [
        "Microsoft.PowerShell.Core\\Registry::HKEY_CURRENT_USER\\",
        "Microsoft.PowerShell.Core\\Registry::HKEY_CURRENT_USER:",
        "HKEY_CURRENT_USER\\",
        "HKEY_CURRENT_USER:",
        "HKCU:\\",
        "HKCU:",
    ] {
        if let Some(rest) = strip_ascii_prefix_ci(trimmed, prefix) {
            rel = rest.trim_start_matches('\\');
            break;
        }
    }
    let rel = rel.trim_start_matches('\\').trim_end_matches('\\');
    if rel.is_empty() || rel.contains("..") {
        return None;
    }
    let root_bytes = UWP_APPMODEL_REL_ROOT.as_bytes();
    let rel_bytes = rel.as_bytes();
    if rel_bytes.len() <= root_bytes.len() + 1
        || !rel_bytes[..root_bytes.len()].eq_ignore_ascii_case(root_bytes)
        || rel_bytes[root_bytes.len()] != b'\\'
    {
        return None;
    }
    Some(rel)
}

fn exe_stems_in_command(cmd: &str) -> Vec<String> {
    cmd.split(['\\', '/', '"', '\'', ' ', '\t'])
        .filter_map(|tok| {
            tok.to_lowercase()
                .strip_suffix(".exe")
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .collect()
}

/// Чистый бинарный сканер `.lnk`/`.url`: ищет UTF-16LE и ASCII-подстроки
/// с `.exe`, чтобы `startup_entry_matches_process` мог сопоставить цель.
pub fn extract_lnk_exe_hint(bytes: &[u8]) -> String {
    fn keep(run: &str, parts: &mut Vec<String>) {
        if run.chars().count() >= 5 && run.to_lowercase().contains(".exe") {
            parts.push(run.to_string());
        }
    }
    let mut parts = Vec::new();
    let mut run = String::new();
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) {
            run.push(b as char);
        } else if !run.is_empty() {
            keep(&run, &mut parts);
            run.clear();
        }
    }
    if !run.is_empty() {
        keep(&run, &mut parts);
    }
    for start in [0usize, 1usize] {
        let mut run16 = String::new();
        let mut i = start;
        while i + 1 < bytes.len() {
            if bytes[i + 1] == 0 && (0x20..=0x7E).contains(&bytes[i]) {
                run16.push(bytes[i] as char);
            } else if !run16.is_empty() {
                keep(&run16, &mut parts);
                run16.clear();
            }
            i += 2;
        }
        if !run16.is_empty() {
            keep(&run16, &mut parts);
        }
    }
    parts.join(" ")
}

pub fn should_suppress_startup_entry(
    entry_name: &str,
    target_cmd: &str,
    blacklist: &[String],
    protected_names: &[String],
) -> bool {
    if entry_name.to_lowercase().contains("apple") || is_protected_process_name(entry_name) {
        return false;
    }
    if protected_names
        .iter()
        .any(|p| startup_entry_matches_process(entry_name, entry_name, target_cmd, p))
    {
        return false;
    }
    // Защита даже переименованных exe ( winws, zapret, vgk, ctfmon и т.п. )
    if exe_stems_in_command(target_cmd)
        .iter()
        .any(|s| is_protected_process_name(s))
    {
        return false;
    }
    blacklist
        .iter()
        .any(|b| startup_entry_matches_process(entry_name, entry_name, target_cmd, b))
}

fn move_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dest)?;
            fs::remove_file(src)
        }
    }
}

fn clean_shortcut_name(file_name: &str) -> String {
    file_name
        .strip_suffix(".ugm_backup")
        .unwrap_or(file_name)
        .to_string()
}

fn shortcut_stem(clean_name: &str) -> String {
    clean_name
        .rsplit_once('.')
        .map(|(s, _)| s.to_string())
        .unwrap_or_else(|| clean_name.to_string())
}

fn is_target_shortcut_ext(lower_name: &str) -> bool {
    lower_name.ends_with(".lnk") || lower_name.ends_with(".url") || lower_name.ends_with(".ugm_backup")
}

fn read_shortcut_hint_capped(path: &Path) -> String {
    use std::io::Read;
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::new();
    if file.take(MAX_SHORTCUT_READ_BYTES).read_to_end(&mut buf).is_err() {
        return String::new();
    }
    extract_lnk_exe_hint(&buf)
}

fn quarantine_shortcuts_in_dirs_inner(
    sources: &[(&Path, &Path, &str)],
    blacklist: &[String],
    protected_names: &[String],
    dry_snapshot_only: bool,
) -> (Vec<StartupShortcutEntry>, usize) {
    let mut entries = Vec::new();
    let mut moved = 0usize;
    for (startup_dir, quarantine_target, tag) in sources {
        let Ok(rd) = fs::read_dir(startup_dir) else {
            continue;
        };
        for file_res in rd.flatten() {
            let path = file_res.path();
            if !path.is_file() {
                continue;
            }
            let file_name = file_res.file_name().to_string_lossy().into_owned();
            if !is_target_shortcut_ext(&file_name.to_lowercase()) {
                continue;
            }
            let clean_name = clean_shortcut_name(&file_name);
            let quarantine_path = quarantine_target.join(&clean_name);
            if !dry_snapshot_only {
                let hint = read_shortcut_hint_capped(&path);
                if should_suppress_startup_entry(
                    &shortcut_stem(&clean_name),
                    &hint,
                    blacklist,
                    protected_names,
                ) {
                    let _ = fs::create_dir_all(quarantine_target);
                    if move_file(&path, &quarantine_path).is_ok() {
                        moved += 1;
                    }
                }
            }
            entries.push(StartupShortcutEntry {
                name: clean_name,
                folder_tag: (*tag).to_string(),
                original_folder: startup_dir.to_string_lossy().into_owned(),
                original_path: path.to_string_lossy().into_owned(),
                quarantine_path: quarantine_path.to_string_lossy().into_owned(),
            });
        }
    }
    (entries, moved)
}

/// Снимок (или карантинирование) ярлыков в папках автозагрузки.
/// Тестируется на временных каталогах без обращения к реальным папкам Windows.
pub fn quarantine_shortcuts_in_dirs(
    sources: &[(&Path, &Path, &str)],
    blacklist: &[String],
    protected_names: &[String],
    dry_snapshot_only: bool,
) -> Vec<StartupShortcutEntry> {
    quarantine_shortcuts_in_dirs_inner(sources, blacklist, protected_names, dry_snapshot_only).0
}

fn dir_is_empty(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut it) => it.next().is_none(),
        Err(_) => false,
    }
}

/// Переименование старых резервных копий `*.ugm_backup` в исходные имена.
fn heal_legacy_backups(folder: &Path) {
    let Ok(rd) = fs::read_dir(folder) else {
        return;
    };
    for file_res in rd.flatten() {
        let path = file_res.path();
        if !path.is_file() {
            continue;
        }
        let name = file_res.file_name().to_string_lossy().into_owned();
        if let Some(orig) = name.strip_suffix(".ugm_backup") {
            let _ = fs::rename(&path, folder.join(orig));
        }
    }
}

fn restore_segregated_dir(dir: &Path, dest_folder: &Path, skip_user_marker: bool) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let _ = fs::create_dir_all(dest_folder);
    let mut count = 0;
    for file_res in rd.flatten() {
        let path = file_res.path();
        if !path.is_file() {
            continue;
        }
        let name = file_res.file_name().to_string_lossy().into_owned();
        if skip_user_marker && name == ".user_restored" {
            continue;
        }
        let dest_name = clean_shortcut_name(&name);
        if move_file(&path, &dest_folder.join(dest_name)).is_ok() {
            count += 1;
        }
    }
    if dir_is_empty(dir) {
        let _ = fs::remove_dir(dir);
    }
    count
}

fn path_leaf(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

fn find_snap_entry<'a>(
    snap: &'a [StartupShortcutEntry],
    file_name: &str,
    clean_name: &str,
) -> Option<&'a StartupShortcutEntry> {
    let matches = |candidate: &str| {
        candidate.eq_ignore_ascii_case(file_name) || candidate.eq_ignore_ascii_case(clean_name)
    };
    snap.iter().find(|entry| {
        matches(&entry.name)
            || matches(path_leaf(&entry.quarantine_path))
            || matches(path_leaf(&entry.original_path))
    })
}

fn collect_subdirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_subdirs(&path, out);
            out.push(path);
        }
    }
}

fn remove_empty_dirs_bottom_up(root: &Path) {
    let mut dirs = Vec::new();
    collect_subdirs(root, &mut dirs);
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in dirs {
        let _ = fs::remove_dir(&dir);
    }
    if dir_is_empty(root) {
        let _ = fs::remove_dir(root);
    }
}

/// Восстановление ярлыков из карантина + лечение legacy `*.ugm_backup`
/// + bottom-up удаление пустых папок карантина. Возвращает число восстановленных ярлыков.
pub fn restore_quarantined_shortcuts_in_dirs(
    quarantine_root: &Path,
    user_startup: Option<&Path>,
    common_startup: Option<&Path>,
    snap: &[StartupShortcutEntry],
    scope: RestoreScope,
) -> usize {
    let user_in_scope = matches!(scope, RestoreScope::All | RestoreScope::User);
    let system_in_scope = matches!(scope, RestoreScope::All | RestoreScope::System);
    if user_in_scope {
        if let Some(folder) = user_startup {
            heal_legacy_backups(folder);
        }
    }
    if system_in_scope {
        if let Some(folder) = common_startup {
            heal_legacy_backups(folder);
        }
    }
    if !quarantine_root.is_dir() {
        return 0;
    }
    let mut restored = 0;
    if user_in_scope {
        if let Some(folder) = user_startup {
            restored += restore_segregated_dir(&quarantine_root.join("User"), folder, true);
        }
    }
    if system_in_scope {
        if let Some(folder) = common_startup {
            restored += restore_segregated_dir(&quarantine_root.join("ProgramData"), folder, false);
        }
    }
    // Неразделённые / устаревшие ярлыки прямо в корне карантина
    if let Ok(rd) = fs::read_dir(quarantine_root) {
        for file_res in rd.flatten() {
            let path = file_res.path();
            if !path.is_file() {
                continue;
            }
            let file_name = file_res.file_name().to_string_lossy().into_owned();
            if !is_target_shortcut_ext(&file_name.to_lowercase()) {
                continue;
            }
            let clean_name = clean_shortcut_name(&file_name);
            let mut dest_folder = user_startup;
            let mut dest_scope = RestoreScope::User;
            if let Some(matched) = find_snap_entry(snap, &file_name, &clean_name) {
                if matched.folder_tag.eq_ignore_ascii_case("ProgramData")
                    || matched.original_folder.to_lowercase().contains("programdata")
                {
                    dest_folder = common_startup;
                    dest_scope = RestoreScope::System;
                }
            }
            let in_scope = match dest_scope {
                RestoreScope::System => system_in_scope,
                _ => user_in_scope,
            };
            if !in_scope {
                continue;
            }
            if let Some(folder) = dest_folder {
                let _ = fs::create_dir_all(folder);
                if move_file(&path, &folder.join(&clean_name)).is_ok() {
                    restored += 1;
                }
            }
        }
    }
    remove_empty_dirs_bottom_up(quarantine_root);
    restored
}

// Win32 FFI (только advapi32; handle реестра — usize, как в win_hw.rs)

#[cfg(target_os = "windows")]
mod win32 {
    pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
    pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub const KEY_READ: u32 = 0x0002_0019;
    pub const KEY_SET_VALUE: u32 = 0x0000_0002;
    pub const KEY_WOW64_64KEY: u32 = 0x0000_0100;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_DWORD: u32 = 4;
    pub const ERROR_MORE_DATA: i32 = 234;

    #[link(name = "advapi32")]
    extern "system" {
        pub fn RegOpenKeyExW(hKey: usize, lpSubKey: *const u16, ulOptions: u32, samDesired: u32, phkResult: *mut usize) -> i32;
        pub fn RegCloseKey(hKey: usize) -> i32;
        pub fn RegEnumValueW(hKey: usize, dwIndex: u32, lpValueName: *mut u16, lpcchValueName: *mut u32, lpReserved: *const u32, lpType: *mut u32, lpData: *mut u8, lpcbData: *mut u32) -> i32;
        pub fn RegEnumKeyExW(hKey: usize, dwIndex: u32, lpName: *mut u16, lpcchName: *mut u32, lpReserved: *const u32, lpClass: *mut u16, lpcchClass: *mut u32, lpftLastWriteTime: *mut std::ffi::c_void) -> i32;
        pub fn RegQueryValueExW(hKey: usize, lpValueName: *const u16, lpReserved: *const u32, lpType: *mut u32, lpData: *mut u8, lpcbData: *mut u32) -> i32;
        pub fn RegSetValueExW(hKey: usize, lpValueName: *const u16, Reserved: u32, dwType: u32, lpData: *const u8, cbData: u32) -> i32;
        pub fn RegDeleteValueW(hKey: usize, lpValueName: *const u16) -> i32;
    }
}

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `ulOptions` (3-й аргумент) всегда `0`; `KEY_WOW64_64KEY` передаётся внутри `samDesired`.
#[cfg(target_os = "windows")]
fn open_reg(root: usize, subkey: &str, access: u32) -> Option<usize> {
    unsafe {
        let wide = to_wide(subkey);
        let mut hkey = 0usize;
        let rc = win32::RegOpenKeyExW(root, wide.as_ptr(), 0, access | win32::KEY_WOW64_64KEY, &mut hkey);
        if rc == 0 {
            Some(hkey)
        } else {
            None
        }
    }
}

#[cfg(target_os = "windows")]
fn enumerate_values(hkey: usize) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    unsafe {
        let mut index = 0u32;
        let mut name_buf = vec![0u16; 260];
        loop {
            let mut name_len = name_buf.len() as u32;
            let mut rtype = 0u32;
            let rc = win32::RegEnumValueW(hkey, index, name_buf.as_mut_ptr(), &mut name_len, std::ptr::null(), &mut rtype, std::ptr::null_mut(), std::ptr::null_mut());
            if rc == win32::ERROR_MORE_DATA {
                const MAX_NAME_CHARS: usize = 32768;
                if name_buf.len() < MAX_NAME_CHARS {
                    name_buf.resize((name_buf.len() * 2).min(MAX_NAME_CHARS), 0);
                    continue;
                }
                index += 1;
                continue;
            }
            if rc != 0 {
                break;
            }
            index += 1;
            let used = (name_len as usize).min(name_buf.len());
            out.push((String::from_utf16_lossy(&name_buf[..used]), rtype));
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn enumerate_subkeys(hkey: usize) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut index = 0u32;
        let mut name_buf = vec![0u16; 260];
        loop {
            let mut name_len = name_buf.len() as u32;
            let rc = win32::RegEnumKeyExW(hkey, index, name_buf.as_mut_ptr(), &mut name_len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            if rc == win32::ERROR_MORE_DATA {
                const MAX_NAME_CHARS: usize = 32768;
                if name_buf.len() < MAX_NAME_CHARS {
                    name_buf.resize((name_buf.len() * 2).min(MAX_NAME_CHARS), 0);
                    continue;
                }
                index += 1;
                continue;
            }
            if rc != 0 {
                break;
            }
            index += 1;
            let used = (name_len as usize).min(name_buf.len());
            out.push(String::from_utf16_lossy(&name_buf[..used]));
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn read_string_value(hkey: usize, name: &str) -> Option<String> {
    unsafe {
        let wide = to_wide(name);
        let mut data_len = 0u32;
        let rc = win32::RegQueryValueExW(hkey, wide.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut data_len);
        if rc != 0 || data_len == 0 {
            return None;
        }
        let mut buf = vec![0u8; data_len as usize];
        let rc = win32::RegQueryValueExW(hkey, wide.as_ptr(), std::ptr::null(), std::ptr::null_mut(), buf.as_mut_ptr(), &mut data_len);
        if rc != 0 {
            return None;
        }
        let units: Vec<u16> = buf[..data_len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units).trim_end_matches('\0').to_string())
    }
}

#[cfg(target_os = "windows")]
fn read_dword_value(hkey: usize, name: &str) -> Option<u32> {
    unsafe {
        let wide = to_wide(name);
        let mut data = [0u8; 4];
        let mut data_len = 4u32;
        let mut rtype = 0u32;
        let rc = win32::RegQueryValueExW(hkey, wide.as_ptr(), std::ptr::null(), &mut rtype, data.as_mut_ptr(), &mut data_len);
        if rc != 0 || rtype != win32::REG_DWORD || data_len < 4 {
            return None;
        }
        Some(u32::from_le_bytes(data))
    }
}

#[cfg(target_os = "windows")]
fn set_string_value(hkey: usize, name: &str, value: &str) -> bool {
    unsafe {
        let wide_name = to_wide(name);
        let wide_val: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes: Vec<u8> = wide_val.iter().flat_map(|u| u.to_le_bytes()).collect();
        win32::RegSetValueExW(hkey, wide_name.as_ptr(), 0, win32::REG_SZ, bytes.as_ptr(), bytes.len() as u32) == 0
    }
}

#[cfg(target_os = "windows")]
fn set_dword_value(hkey: usize, name: &str, value: u32) -> bool {
    unsafe {
        let wide_name = to_wide(name);
        let bytes = value.to_le_bytes();
        win32::RegSetValueExW(hkey, wide_name.as_ptr(), 0, win32::REG_DWORD, bytes.as_ptr(), 4) == 0
    }
}

#[cfg(target_os = "windows")]
fn delete_reg_value(hkey: usize, name: &str) -> bool {
    unsafe { win32::RegDeleteValueW(hkey, to_wide(name).as_ptr()) == 0 }
}

#[cfg(target_os = "windows")]
fn run_hive_for_scope(scope: &str) -> Option<(usize, &'static str)> {
    match scope {
        "HKCU" => Some((win32::HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run")),
        "HKLM" => Some((win32::HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run")),
        "HKLM32" => Some((win32::HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run")),
        _ => None,
    }
}

/// Источники папок автозагрузки (User/ProgramData) + папки карантина под `root`.
#[cfg(target_os = "windows")]
fn startup_folder_sources<'a>(
    root: &Path,
    is_system: bool,
    owned: &'a mut Vec<(PathBuf, PathBuf, &'static str)>,
) -> Vec<(&'a Path, &'a Path, &'a str)> {
    let quarantine_root = root.join("Backups").join("QuarantinedShortcuts");
    if !is_system {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            owned.push((
                PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
                quarantine_root.join("User"),
                "User",
            ));
        }
    }
    if let Some(progdata) = std::env::var_os("ProgramData") {
        owned.push((
            PathBuf::from(progdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            quarantine_root.join("ProgramData"),
            "ProgramData",
        ));
    }
    owned
        .iter()
        .map(|(a, b, c)| (a.as_path(), b.as_path(), *c))
        .collect()
}

#[cfg(target_os = "windows")]
fn uwp_names_match(names: &[String], pkg: &str, task: &str) -> bool {
    names.iter().any(|n| {
        startup_entry_matches_process(pkg, pkg, "", n) || startup_entry_matches_process(task, task, "", n)
    })
}

/// Обход UWP `AppModel\SystemAppData\<Package>\<TaskId>` (пропуская `*Apple*`).
#[cfg(target_os = "windows")]
fn for_each_uwp_task<F>(writable: bool, mut visit: F)
where
    F: FnMut(&str, &str, usize),
{
    let task_access = if writable {
        win32::KEY_READ | win32::KEY_SET_VALUE
    } else {
        win32::KEY_READ
    };
    let Some(hkey) = open_reg(win32::HKEY_CURRENT_USER, UWP_APPMODEL_REL_ROOT, win32::KEY_READ) else {
        return;
    };
    for pkg in enumerate_subkeys(hkey) {
        if pkg.to_lowercase().contains("apple") {
            continue;
        }
        let pkg_path = format!("{UWP_APPMODEL_REL_ROOT}\\{pkg}");
        let Some(hpkg) = open_reg(win32::HKEY_CURRENT_USER, &pkg_path, win32::KEY_READ) else {
            continue;
        };
        for task in enumerate_subkeys(hpkg) {
            if task.to_lowercase().contains("apple") {
                continue;
            }
            let task_path = format!("{pkg_path}\\{task}");
            if let Some(htask) = open_reg(win32::HKEY_CURRENT_USER, &task_path, task_access) {
                visit(&pkg, &task, htask);
                unsafe { win32::RegCloseKey(htask) };
            }
        }
        unsafe { win32::RegCloseKey(hpkg) };
    }
    unsafe { win32::RegCloseKey(hkey) };
}

/// Снимок состояния автозагрузки ( Run-ветки, ярлыки, UWP-задачи ).
pub fn snapshot_startup_state_native(
    root: &Path,
    is_system: bool,
) -> (Vec<StartupRegistryEntry>, Vec<StartupShortcutEntry>, Vec<AppModelStartupTaskEntry>) {
    #[cfg(target_os = "windows")]
    {
        let mut run_items = Vec::new();
        for scope in ["HKLM", "HKLM32", "HKCU"] {
            if scope == "HKCU" && is_system {
                continue;
            }
            let Some((hroot, subkey)) = run_hive_for_scope(scope) else {
                continue;
            };
            let Some(hkey) = open_reg(hroot, subkey, win32::KEY_READ) else {
                continue;
            };
            for (name, rtype) in enumerate_values(hkey) {
                if name.trim().is_empty() || (rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ) {
                    continue;
                }
                if let Some(value) = read_string_value(hkey, &name) {
                    run_items.push(StartupRegistryEntry { name, value, scope: scope.to_string() });
                }
            }
            unsafe { win32::RegCloseKey(hkey) };
        }
        let mut owned = Vec::new();
        let sources = startup_folder_sources(root, is_system, &mut owned);
        let shortcuts = quarantine_shortcuts_in_dirs(&sources, &[], &[], true);
        let mut uwp_tasks = Vec::new();
        if !is_system {
            for_each_uwp_task(false, |pkg, task, htask| {
                if read_dword_value(htask, "State") == Some(2) {
                    uwp_tasks.push(AppModelStartupTaskEntry {
                        package: pkg.to_string(),
                        task_id: task.to_string(),
                        registry_path: format!("HKCU:\\{UWP_APPMODEL_REL_ROOT}\\{pkg}\\{task}"),
                        original_state: 2,
                    });
                }
            });
        }
        (run_items, shortcuts, uwp_tasks)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (root, is_system);
        (Vec::new(), Vec::new(), Vec::new())
    }
}

/// Подавление автозагрузки для игрового режима:
/// `(удалённые Run-значения, карантинированные ярлыки, отключённые UWP-задачи)`.
pub fn suppress_startup_for_gaming_native(
    root: &Path,
    blacklist: &[String],
    protected_names: &[String],
    is_system: bool,
) -> (usize, usize, usize) {
    #[cfg(target_os = "windows")]
    {
        let mut removed = 0usize;
        for scope in ["HKLM", "HKLM32", "HKCU"] {
            if scope == "HKCU" && is_system {
                continue;
            }
            let Some((hroot, subkey)) = run_hive_for_scope(scope) else {
                continue;
            };
            let Some(hkey) = open_reg(hroot, subkey, win32::KEY_READ | win32::KEY_SET_VALUE) else {
                continue;
            };
            for (name, rtype) in enumerate_values(hkey) {
                if rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ {
                    continue;
                }
                let value = read_string_value(hkey, &name).unwrap_or_default();
                if should_suppress_startup_entry(&name, &value, blacklist, protected_names)
                    && delete_reg_value(hkey, &name)
                {
                    removed += 1;
                }
            }
            unsafe { win32::RegCloseKey(hkey) };
        }
        let mut owned = Vec::new();
        let sources = startup_folder_sources(root, is_system, &mut owned);
        let (_snap, quarantined) =
            quarantine_shortcuts_in_dirs_inner(&sources, blacklist, protected_names, false);
        let mut disabled = 0usize;
        if !is_system {
            for_each_uwp_task(true, |pkg, task, htask| {
                if is_protected_process_name(pkg)
                    || is_protected_process_name(task)
                    || uwp_names_match(protected_names, pkg, task)
                    || !uwp_names_match(blacklist, pkg, task)
                {
                    return;
                }
                if read_dword_value(htask, "State") == Some(2) && set_dword_value(htask, "State", 1) {
                    disabled += 1;
                }
            });
        }
        (removed, quarantined, disabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (root, blacklist, protected_names, is_system);
        (0, 0, 0)
    }
}

/// Восстановление автозагрузки:
/// `(восстановленные Run-значения, восстановленные ярлыки, восстановленные UWP-задачи)`.
pub fn restore_startup_state_native(
    root: &Path,
    run_items: &[StartupRegistryEntry],
    shortcuts: &[StartupShortcutEntry],
    uwp_tasks: &[AppModelStartupTaskEntry],
    scope: RestoreScope,
    is_system: bool,
) -> (usize, usize, usize) {
    #[cfg(target_os = "windows")]
    {
        let system_scope = matches!(scope, RestoreScope::All | RestoreScope::System);
        let user_scope = matches!(scope, RestoreScope::All | RestoreScope::User);
        let mut restored_run = 0usize;
        for item in run_items {
            let allowed = match item.scope.as_str() {
                "HKLM" | "HKLM32" => system_scope,
                "HKCU" => user_scope && !is_system,
                _ => false,
            };
            if !allowed || !is_safe_registry_value_name(&item.name) {
                continue;
            }
            let Some((hroot, subkey)) = run_hive_for_scope(&item.scope) else {
                continue;
            };
            let Some(hkey) = open_reg(hroot, subkey, win32::KEY_SET_VALUE) else {
                continue;
            };
            if set_string_value(hkey, &item.name, &item.value) {
                restored_run += 1;
            }
            unsafe { win32::RegCloseKey(hkey) };
        }
        let user_startup: Option<PathBuf> = if !is_system && user_scope {
            std::env::var_os("APPDATA")
                .map(|appdata| PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
        } else {
            None
        };
        let common_startup: Option<PathBuf> = if system_scope {
            std::env::var_os("ProgramData")
                .map(|progdata| PathBuf::from(progdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
        } else {
            None
        };
        let quarantine_root = root.join("Backups").join("QuarantinedShortcuts");
        let restored_shortcuts = restore_quarantined_shortcuts_in_dirs(
            &quarantine_root,
            user_startup.as_deref(),
            common_startup.as_deref(),
            shortcuts,
            scope,
        );
        let mut restored_uwp = 0usize;
        if !is_system && user_scope {
            for task in uwp_tasks {
                let Some(rel_subkey) = normalize_hkcu_subkey(&task.registry_path) else {
                    continue;
                };
                let Some(hkey) = open_reg(win32::HKEY_CURRENT_USER, rel_subkey, win32::KEY_SET_VALUE) else {
                    continue;
                };
                if set_dword_value(hkey, "State", task.original_state) {
                    restored_uwp += 1;
                }
                unsafe { win32::RegCloseKey(hkey) };
            }
        }
        (restored_run, restored_shortcuts, restored_uwp)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (root, run_items, shortcuts, uwp_tasks, scope, is_system);
        (0, 0, 0)
    }
}

// Юнит-тесты (только временные каталоги; реестр и реальные папки автозагрузки не трогаются)

#[cfg(test)]
mod tests {
    use super::*;

    fn lnk_bytes(target: &str) -> Vec<u8> {
        let mut bytes = vec![0u8; 8];
        for unit in target.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    fn temp_case_dir(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("e_mode_sq_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn test_should_suppress_startup_entry_protections() {
        let blacklist: Vec<String> = [
            "Discord", "Telegram", "ctfmon", "winws", "vgk", "UltraGamingMode", "zapret",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let protected_names = vec!["Telegram".to_string()];
        for name in ["ctfmon", "winws", "zapret", "vgk", "UltraGamingMode"] {
            assert!(
                !should_suppress_startup_entry(name, "", &blacklist, &protected_names),
                "{name} не должен подавляться"
            );
        }
        assert!(!should_suppress_startup_entry("AppleSoftwareUpdate", "", &blacklist, &protected_names));
        assert!(!should_suppress_startup_entry("Telegram", "", &blacklist, &protected_names));
        // Защита переименованного исполняемого файла внутри командной строки
        assert!(!should_suppress_startup_entry("Custom", "C:\\tools\\winws.exe", &["Custom".to_string()], &[]));
        let discord = r"C:\Users\x\AppData\Local\Discord\Update.exe --processStart Discord.exe";
        assert!(should_suppress_startup_entry("Discord", discord, &["Discord".to_string()], &[]));
    }

    #[test]
    fn test_extract_lnk_exe_hint_and_hkcu_path_normalization() {
        let hint = extract_lnk_exe_hint(&lnk_bytes("C:\\App\\Discord.exe"));
        assert!(hint.to_lowercase().contains("discord.exe"), "hint: {hint}");
        // UTF-16LE string starting at an odd byte offset must still trigger the protection hint.
        let mut odd_lnk = vec![0u8; 9];
        for unit in "C:\\tools\\winws.exe".encode_utf16() {
            odd_lnk.extend_from_slice(&unit.to_le_bytes());
        }
        let odd_hint = extract_lnk_exe_hint(&odd_lnk);
        assert!(odd_hint.to_lowercase().contains("winws.exe"), "odd_hint: {odd_hint}");
        assert!(!should_suppress_startup_entry("Custom", &odd_hint, &["Custom".to_string()], &[]));

        let valid_rel = format!(r"{UWP_APPMODEL_REL_ROOT}\Pkg_123\TaskId");
        let ps_full = format!(r"Microsoft.PowerShell.Core\Registry::HKEY_CURRENT_USER\{valid_rel}");
        assert_eq!(normalize_hkcu_subkey(&ps_full), Some(valid_rel.as_str()));
        let hkcu_lc = format!(r"hkcu:\{valid_rel}");
        assert_eq!(normalize_hkcu_subkey(&hkcu_lc), Some(valid_rel.as_str()));
        assert_eq!(normalize_hkcu_subkey(&valid_rel), Some(valid_rel.as_str()));
        assert_eq!(normalize_hkcu_subkey("HKCU:\\Software\\Classes\\Foo"), None);
        assert_eq!(normalize_hkcu_subkey("Software\\Classes\\Foo"), None);
        assert_eq!(normalize_hkcu_subkey(UWP_APPMODEL_REL_ROOT), None);
        assert_eq!(normalize_hkcu_subkey("€€€"), None);
        assert_eq!(normalize_hkcu_subkey(""), None);
        assert_eq!(normalize_hkcu_subkey("HKCU:\\.."), None);
        assert_eq!(normalize_hkcu_subkey(&format!(r"HKCU:\{UWP_APPMODEL_REL_ROOT}\..\SAM")), None);
    }

    #[test]
    fn test_quarantine_and_scoped_restore_temp_dirs() {
        let base = temp_case_dir("quarantine_restore");
        let user_startup = base.join("UserStartup");
        let common_startup = base.join("CommonStartup");
        let quarantine_root = base.join("QuarantineDir");
        let quar_user = quarantine_root.join("User");
        let quar_common = quarantine_root.join("ProgramData");
        fs::create_dir_all(&user_startup).unwrap();
        fs::create_dir_all(&common_startup).unwrap();
        fs::create_dir_all(&quar_user).unwrap();
        fs::write(user_startup.join("Discord.lnk"), lnk_bytes("Discord.exe")).unwrap();
        fs::write(user_startup.join("winws.lnk"), lnk_bytes("winws.exe")).unwrap();
        fs::write(user_startup.join("Steam.lnk"), lnk_bytes("steam.exe")).unwrap();
        fs::write(user_startup.join("Legacy.lnk.ugm_backup"), b"legacy").unwrap();

        let blacklist = vec!["Discord".to_string()];
        let protected_names: Vec<String> = Vec::new();
        let sources: Vec<(&Path, &Path, &str)> = vec![
            (user_startup.as_path(), quar_user.as_path(), "User"),
            (common_startup.as_path(), quar_common.as_path(), "ProgramData"),
        ];
        let snap = quarantine_shortcuts_in_dirs(&sources, &blacklist, &protected_names, false);
        assert_eq!(snap.len(), 4);
        assert!(quar_user.join("Discord.lnk").is_file());
        assert!(!user_startup.join("Discord.lnk").exists());
        assert!(user_startup.join("winws.lnk").is_file());
        assert!(user_startup.join("Steam.lnk").is_file());
        assert!(user_startup.join("Legacy.lnk.ugm_backup").is_file());

        let restored = restore_quarantined_shortcuts_in_dirs(
            &quarantine_root,
            Some(user_startup.as_path()),
            Some(common_startup.as_path()),
            &snap,
            RestoreScope::All,
        );
        assert_eq!(restored, 1);
        assert!(user_startup.join("Discord.lnk").is_file());
        assert!(user_startup.join("Legacy.lnk").is_file());
        assert!(!user_startup.join("Legacy.lnk.ugm_backup").exists());
        assert!(!quarantine_root.exists());
        let _ = fs::remove_dir_all(&base);
    }
}