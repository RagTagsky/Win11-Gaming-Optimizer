//! Нативный движок автообнаружения игр и управления предпочтением дискретного GPU
//! Windows (`HKCU\Software\Microsoft\DirectX\UserGpuPreferences`, `GpuPreference=2;`)
//! с предоперационным снимком, применением и точным по-ключевым откатом через
//! чистый Rust + Win32 FFI (`advapi32`).

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::backend::registry_tweaks::GAME_IFEO_EXECUTABLES;
use crate::backend::types::{tr, ActionResult};
use crate::themes::AppLanguage;

/// Максимальное количество обнаруженных игровых `.exe` за один проход снимка.
pub const MAX_DISCOVERED_GAMES: usize = 64;

const STEAM_SCAN_MAX_DEPTH: usize = 3;
const STEAM_SCAN_MAX_ENTRIES: usize = 300;
const MAX_VDF_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EXE_PATH_LEN: usize = 4096;

#[cfg(target_os = "windows")]
const USER_GPU_PREFERENCES_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
#[cfg(target_os = "windows")]
const GAME_CONFIG_STORE_CHILDREN_SUBKEY: &str = r"System\GameConfigStore\Children";
#[cfg(target_os = "windows")]
const STEAM_HKCU_SUBKEY: &str = r"Software\Valve\Steam";
#[cfg(target_os = "windows")]
const STEAM_HKLM_WOW64_SUBKEY: &str = r"SOFTWARE\WOW6432Node\Valve\Steam";
#[cfg(target_os = "windows")]
const RIOT_VALORANT_UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Riot Game valorant.live";

/// Дополнительные известные исполняемые файлы игр Steam (в дополнение к `GAME_IFEO_EXECUTABLES`).
pub const EXTRA_KNOWN_GAME_EXECUTABLES: &[&str] = &[
    "helldivers2.exe",
    "TslGame.exe",
    "Marvel-Win64-Shipping.exe",
    "PathOfExileSteam.exe",
    "EscapeFromTarkov.exe",
    "overwatch.exe",
    "cod.exe",
    "bf2042.exe",
    "Deadlock.exe",
];

const EXCLUDED_DIR_MARKERS: &[&str] = &[
    r"\windows\",
    r"\systemapps\",
    r"\windowsapps\microsoft.",
    r"\temp\",
];

const EXCLUDED_EXE_STEMS: &[&str] = &[
    "explorer",
    "dwm",
    "cmd",
    "powershell",
    "pwsh",
    "conhost",
    "windowsterminal",
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "discord",
    "telegram",
    "ayugram",
    "spotify",
    "steam",
    "steamwebhelper",
    "steamservice",
    "epicgameslauncher",
    "epicwebhelper",
    "eadesktop",
    "ealauncher",
    "radeonsoftware",
    "amdrsserv",
    "nvcontainer",
    "nvidia overlay",
    "nvidiashare",
    "nvidia share",
    "obs64",
    "obs32",
    "overwolf",
    "overwolfbrowser",
    "medal",
    "medalencoder",
    "wallpaper32",
    "wallpaper64",
    "lively",
    "code",
    "devenv",
    "ultragamingmode",
    "dxsetup",
];

const EXCLUDED_EXE_PREFIXES: &[&str] = &[
    "vcredist",
    "vc_redist",
    "unins",
    "unitycrashhandler",
];

const EXCLUDED_EXE_SUBSTRINGS: &[&str] = &[
    "setup",
    "installer",
    "crashhandler",
    "crashreporter",
];

/// Запись снимка `UserGpuPreferences` для отката.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuPreferenceSnapshotEntry {
    #[serde(rename = "ExePath")]
    pub exe_path: String,
    #[serde(rename = "Existed", default)]
    pub existed: bool,
    #[serde(rename = "PrevValue", default)]
    pub prev_value: Option<String>,
}

/// Проверяет, является ли путь безопасным и допустимым игровым `.exe` для настройки `UserGpuPreferences`.
pub fn is_eligible_game_exe_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_EXE_PATH_LEN || path != path.trim() {
        return false;
    }
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '*' | '?' | '<' | '>' | '|' | '"' | '/'))
    {
        return false;
    }
    if path.contains("..") {
        return false;
    }

    let bytes = path.as_bytes();
    if bytes.len() < 8
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
    {
        return false;
    }

    let rest = &path[3..];
    if rest.contains(':') {
        return false;
    }

    let segments: Vec<&str> = rest.split('\\').collect();
    if segments.is_empty()
        || segments
            .iter()
            .any(|seg| seg.is_empty() || *seg == "." || *seg == "..")
    {
        return false;
    }

    let lower_full = path.to_ascii_lowercase();
    if EXCLUDED_DIR_MARKERS
        .iter()
        .any(|marker| lower_full.contains(marker))
    {
        return false;
    }

    let Some(file_name) = segments.last() else {
        return false;
    };
    let file_lower = file_name.to_ascii_lowercase();
    if !file_lower.ends_with(".exe") || file_lower.len() <= 4 {
        return false;
    }
    let stem = &file_lower[..file_lower.len() - 4];
    if stem.trim().is_empty() {
        return false;
    }

    if EXCLUDED_EXE_STEMS.iter().any(|blocked| *blocked == stem) {
        return false;
    }
    if EXCLUDED_EXE_PREFIXES
        .iter()
        .any(|prefix| stem.starts_with(prefix))
    {
        return false;
    }
    if EXCLUDED_EXE_SUBSTRINGS
        .iter()
        .any(|sub| stem.contains(sub))
    {
        return false;
    }

    true
}

/// Формирует значение `UserGpuPreferences` с `GpuPreference=2;`, сохраняя все прочие токены.
///
/// Возвращает `None`, если `GpuPreference=2` уже присутствует (изменения и снимок не требуются).
pub fn upsert_high_perf_gpu_preference(existing: Option<&str>) -> Option<String> {
    let mut preserved: Vec<String> = Vec::new();
    if let Some(raw) = existing {
        for part in raw.split(';') {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if token.eq_ignore_ascii_case("GpuPreference=2") {
                return None;
            }
            if let Some((key, val)) = token.split_once('=') {
                if key.trim().eq_ignore_ascii_case("GpuPreference") {
                    if val.trim() == "2" {
                        return None;
                    }
                    continue;
                }
            }
            preserved.push(token.to_string());
        }
    }

    preserved.push("GpuPreference=2".to_string());
    let mut out = preserved.join(";");
    out.push(';');
    Some(out)
}

#[derive(Debug, PartialEq, Eq)]
enum VdfToken {
    LBrace,
    RBrace,
    Text(String),
}

fn tokenize_vdf(raw: &str) -> Vec<VdfToken> {
    let content = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut chars = content.chars().peekable();
    let mut tokens = Vec::new();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '/' {
            chars.next();
            if chars.peek() == Some(&'/') {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            let mut atom = String::from('/');
            while let Some(&next) = chars.peek() {
                if next.is_whitespace() || matches!(next, '{' | '}' | '"') {
                    break;
                }
                atom.push(next);
                chars.next();
            }
            tokens.push(VdfToken::Text(atom));
            continue;
        }
        if ch == '{' {
            chars.next();
            tokens.push(VdfToken::LBrace);
            continue;
        }
        if ch == '}' {
            chars.next();
            tokens.push(VdfToken::RBrace);
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut val = String::new();
            while let Some(c) = chars.next() {
                if c == '"' {
                    break;
                }
                if c == '\\' {
                    match chars.peek().copied() {
                        Some('\\') => {
                            chars.next();
                            val.push('\\');
                        }
                        Some('"') => {
                            chars.next();
                            val.push('"');
                        }
                        Some('n') => {
                            chars.next();
                            val.push('\n');
                        }
                        Some('t') => {
                            chars.next();
                            val.push('\t');
                        }
                        Some('r') => {
                            chars.next();
                            val.push('\r');
                        }
                        Some(other) => {
                            chars.next();
                            val.push('\\');
                            val.push(other);
                        }
                        None => val.push('\\'),
                    }
                } else {
                    val.push(c);
                }
            }
            tokens.push(VdfToken::Text(val));
            continue;
        }

        let mut atom = String::new();
        while let Some(&next) = chars.peek() {
            if next.is_whitespace() || matches!(next, '{' | '}' | '"') {
                break;
            }
            atom.push(next);
            chars.next();
        }
        if !atom.is_empty() {
            tokens.push(VdfToken::Text(atom));
        }
    }

    tokens
}

fn normalize_library_dir_path(raw: &str) -> Option<String> {
    let mut normalized = raw.trim().trim_matches('"').trim().replace('/', "\\");
    while normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

/// Извлекает пути библиотек Steam (`"path"`) из содержимого `libraryfolders.vdf`
/// с разэкранированием `\\` -> `\` и дедупликацией без учёта регистра.
pub fn parse_steam_library_paths(vdf_content: &str) -> Vec<String> {
    let tokens = tokenize_vdf(vdf_content);
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut i = 0usize;

    while i < tokens.len() {
        match &tokens[i] {
            VdfToken::LBrace | VdfToken::RBrace => {
                i += 1;
            }
            VdfToken::Text(key) => {
                if i + 1 < tokens.len() {
                    match &tokens[i + 1] {
                        VdfToken::LBrace => {
                            i += 2;
                        }
                        VdfToken::Text(val) => {
                            if key.eq_ignore_ascii_case("path") {
                                if let Some(norm) = normalize_library_dir_path(val) {
                                    let lower = norm.to_ascii_lowercase();
                                    if seen.insert(lower) {
                                        out.push(norm);
                                    }
                                }
                            }
                            i += 2;
                        }
                        VdfToken::RBrace => {
                            i += 1;
                        }
                    }
                } else {
                    i += 1;
                }
            }
        }
    }

    out
}

fn is_known_steam_game_exe(file_name: &str) -> bool {
    GAME_IFEO_EXECUTABLES
        .iter()
        .chain(EXTRA_KNOWN_GAME_EXECUTABLES.iter())
        .any(|known| known.eq_ignore_ascii_case(file_name))
}

fn steam_dir_priority_tier(dir_name: &str) -> u8 {
    let lower = dir_name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "bin" | "binaries" | "win64" | "x64" | "game" | "_retail_"
    ) {
        0
    } else if matches!(
        lower.as_str(),
        "content"
            | "assets"
            | "data"
            | "paks"
            | "movies"
            | "sound"
            | "sounds"
            | "textures"
            | "logs"
            | "locales"
            | "support"
            | "redist"
            | "directx"
            | "_commonredist"
            | "steamworks shared"
    ) {
        2
    } else {
        1
    }
}

/// Ограниченный обход `<lib>\steamapps\common` (до глубины `<= max_depth` от `<GameDir>`
/// и не более `max_entries` просмотренных элементов каталогов суммарно).
fn scan_steam_common_dir_bounded(
    common_dir: &Path,
    max_depth: usize,
    max_entries: usize,
    max_results: usize,
) -> Vec<String> {
    if max_entries == 0 || max_results == 0 {
        return Vec::new();
    }
    let Ok(root_entries) = fs::read_dir(common_dir) else {
        return Vec::new();
    };

    let mut visited = 0usize;
    let mut queue: BinaryHeap<Reverse<(usize, u8, PathBuf)>> = BinaryHeap::new();
    let mut found = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();

    for entry_res in root_entries {
        if visited >= max_entries {
            break;
        }
        visited += 1;
        let Ok(entry) = entry_res else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let dir_name = entry.file_name();
        let tier = steam_dir_priority_tier(&dir_name.to_string_lossy());
        queue.push(Reverse((0usize, tier, entry.path())));
    }

    while let Some(Reverse((depth, _, dir_path))) = queue.pop() {
        if visited >= max_entries || found.len() >= max_results {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir_path) else {
            continue;
        };
        for entry_res in entries {
            if visited >= max_entries || found.len() >= max_results {
                break;
            }
            visited += 1;
            let Ok(entry) = entry_res else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                let name_os = entry.file_name();
                if let Some(name_str) = name_os.to_str() {
                    if is_known_steam_game_exe(name_str) {
                        let candidate = entry.path().to_string_lossy().replace('/', "\\");
                        let key = candidate.to_ascii_lowercase();
                        if seen_lower.insert(key) {
                            found.push(candidate);
                        }
                    }
                }
            } else if ft.is_dir() && depth < max_depth {
                let dir_name = entry.file_name();
                let tier = steam_dir_priority_tier(&dir_name.to_string_lossy());
                queue.push(Reverse((depth + 1, tier, entry.path())));
            }
        }
    }

    found
}

#[cfg(target_os = "windows")]
mod win32 {
    pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
    pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub const KEY_QUERY_VALUE: u32 = 0x0001;
    pub const KEY_SET_VALUE: u32 = 0x0002;
    pub const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
    pub const KEY_WOW64_64KEY: u32 = 0x0100;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const ERROR_SUCCESS: i32 = 0;
    pub const ERROR_FILE_NOT_FOUND: i32 = 2;
    pub const ERROR_MORE_DATA: i32 = 234;

    pub fn to_wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    #[link(name = "advapi32")]
    extern "system" {
        pub fn RegOpenKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut usize,
        ) -> i32;
        pub fn RegCreateKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            Reserved: u32,
            lpClass: *const u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const std::ffi::c_void,
            phkResult: *mut usize,
            lpdwDisposition: *mut u32,
        ) -> i32;
        pub fn RegQueryValueExW(
            hKey: usize,
            lpValueName: *const u16,
            lpReserved: *const u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        pub fn RegSetValueExW(
            hKey: usize,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        pub fn RegDeleteValueW(hKey: usize, lpValueName: *const u16) -> i32;
        pub fn RegEnumKeyExW(
            hKey: usize,
            dwIndex: u32,
            lpName: *mut u16,
            lpcchName: *mut u32,
            lpReserved: *const u32,
            lpClass: *mut u16,
            lpcchClass: *mut u32,
            lpftLastWriteTime: *mut std::ffi::c_void,
        ) -> i32;
        pub fn RegCloseKey(hKey: usize) -> i32;
    }
}

#[cfg(target_os = "windows")]
enum RegStrQuery {
    Missing,
    Found(String),
    Error,
}

#[cfg(target_os = "windows")]
fn open_reg_key(root: usize, subkey: &str, access: u32) -> Result<usize, i32> {
    let w = win32::to_wide(subkey);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            root,
            w.as_ptr(),
            0,
            access | win32::KEY_WOW64_64KEY,
            &mut h,
        )
    };
    if rc == win32::ERROR_SUCCESS {
        Ok(h)
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn create_reg_key(root: usize, subkey: &str, access: u32) -> Result<usize, i32> {
    let w = win32::to_wide(subkey);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            root,
            w.as_ptr(),
            0,
            std::ptr::null(),
            0,
            access | win32::KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if rc == win32::ERROR_SUCCESS {
        Ok(h)
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn enum_subkeys(hkey: usize) -> Vec<String> {
    const MAX_CAP: u32 = 16384;
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut cap = 260u32;
    let mut buf = vec![0u16; cap as usize];
    loop {
        let mut len = cap;
        let rc = unsafe {
            win32::RegEnumKeyExW(
                hkey,
                idx,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc == win32::ERROR_MORE_DATA {
            if cap >= MAX_CAP {
                idx += 1;
                continue;
            }
            cap = cap.saturating_mul(2).min(MAX_CAP);
            buf.resize(cap as usize, 0);
            continue;
        }
        if rc != win32::ERROR_SUCCESS {
            break;
        }
        let slice_len = (len as usize).min(buf.len());
        out.push(String::from_utf16_lossy(&buf[..slice_len]));
        idx += 1;
    }
    out
}

#[cfg(target_os = "windows")]
fn query_hkey_str_state(hkey: usize, name: &str) -> RegStrQuery {
    const MAX_REG_STR_BYTES: u32 = 65536;
    let w = win32::to_wide(name);
    let mut rtype = 0u32;
    let mut size = 0u32;
    let rc = unsafe {
        win32::RegQueryValueExW(
            hkey,
            w.as_ptr(),
            std::ptr::null(),
            &mut rtype,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if rc == win32::ERROR_FILE_NOT_FOUND {
        return RegStrQuery::Missing;
    }
    if rc != win32::ERROR_SUCCESS {
        return RegStrQuery::Error;
    }
    if rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ {
        return RegStrQuery::Error;
    }
    if size == 0 {
        return RegStrQuery::Found(String::new());
    }
    if size > MAX_REG_STR_BYTES {
        return RegStrQuery::Error;
    }

    let word_len = (size as usize).div_ceil(2) + 1;
    let mut buf = vec![0u16; word_len];
    let mut actual = (word_len * 2) as u32;
    let rc = unsafe {
        win32::RegQueryValueExW(
            hkey,
            w.as_ptr(),
            std::ptr::null(),
            &mut rtype,
            buf.as_mut_ptr().cast::<u8>(),
            &mut actual,
        )
    };
    if rc == win32::ERROR_FILE_NOT_FOUND {
        return RegStrQuery::Missing;
    }
    if rc != win32::ERROR_SUCCESS || (rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ) {
        return RegStrQuery::Error;
    }
    let read_words = ((actual as usize) / 2).min(buf.len());
    let slice = &buf[..read_words];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    RegStrQuery::Found(String::from_utf16_lossy(&slice[..end]))
}

#[cfg(target_os = "windows")]
fn read_hkey_str(hkey: usize, name: &str) -> Option<String> {
    match query_hkey_str_state(hkey, name) {
        RegStrQuery::Found(s) => Some(s),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn write_hkey_sz(hkey: usize, name: &str, value: &str) -> Result<(), i32> {
    let wn = win32::to_wide(name);
    let wv = win32::to_wide(value);
    let Ok(cb_data) = u32::try_from(wv.len().saturating_mul(2)) else {
        return Err(-1);
    };
    let rc = unsafe {
        win32::RegSetValueExW(
            hkey,
            wn.as_ptr(),
            0,
            win32::REG_SZ,
            wv.as_ptr().cast::<u8>(),
            cb_data,
        )
    };
    if rc == win32::ERROR_SUCCESS {
        Ok(())
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn delete_hkey_value(hkey: usize, name: &str) -> Result<(), i32> {
    let wn = win32::to_wide(name);
    let rc = unsafe { win32::RegDeleteValueW(hkey, wn.as_ptr()) };
    if rc == win32::ERROR_SUCCESS || rc == win32::ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn clean_candidate_exe_path(raw: &str) -> String {
    raw.trim().trim_matches('"').trim().replace('/', "\\")
}

#[cfg(target_os = "windows")]
fn push_eligible_exe(
    candidate_raw: &str,
    out: &mut Vec<String>,
    seen_lower: &mut HashSet<String>,
) {
    if out.len() >= MAX_DISCOVERED_GAMES {
        return;
    }
    let candidate = clean_candidate_exe_path(candidate_raw);
    if !is_eligible_game_exe_path(&candidate) || !Path::new(&candidate).is_file() {
        return;
    }
    let lower = candidate.to_ascii_lowercase();
    if seen_lower.insert(lower) {
        out.push(candidate);
    }
}

#[cfg(target_os = "windows")]
fn discover_steam_library_dirs() -> Vec<String> {
    let mut steam_roots = Vec::new();
    let mut seen_roots: HashSet<String> = HashSet::new();

    if let Ok(h) = open_reg_key(
        win32::HKEY_CURRENT_USER,
        STEAM_HKCU_SUBKEY,
        win32::KEY_QUERY_VALUE,
    ) {
        if let Some(raw) = read_hkey_str(h, "SteamPath") {
            if let Some(norm) = normalize_library_dir_path(&raw) {
                if seen_roots.insert(norm.to_ascii_lowercase()) {
                    steam_roots.push(norm);
                }
            }
        }
        unsafe {
            win32::RegCloseKey(h);
        }
    }

    if let Ok(h) = open_reg_key(
        win32::HKEY_LOCAL_MACHINE,
        STEAM_HKLM_WOW64_SUBKEY,
        win32::KEY_QUERY_VALUE,
    ) {
        if let Some(raw) = read_hkey_str(h, "InstallPath") {
            if let Some(norm) = normalize_library_dir_path(&raw) {
                if seen_roots.insert(norm.to_ascii_lowercase()) {
                    steam_roots.push(norm);
                }
            }
        }
        unsafe {
            win32::RegCloseKey(h);
        }
    }

    let mut libraries = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();

    for root in steam_roots {
        if seen_libs.insert(root.to_ascii_lowercase()) {
            libraries.push(root.clone());
        }
        let vdf_path = PathBuf::from(&root)
            .join("steamapps")
            .join("libraryfolders.vdf");
        let Ok(meta) = fs::metadata(&vdf_path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_VDF_BYTES {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&vdf_path) {
            for lib in parse_steam_library_paths(&content) {
                if seen_libs.insert(lib.to_ascii_lowercase()) {
                    libraries.push(lib);
                }
            }
        }
    }

    libraries
}

/// Нативное обнаружение установленных игровых `.exe` из GameConfigStore, Steam и Riot Games.
#[cfg(target_os = "windows")]
pub fn discover_installed_game_exes_native(is_system: bool) -> Vec<String> {
    if is_system {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();

    // Источник A: HKCU\System\GameConfigStore\Children\<subkey> -> MatchedExeFullPath
    if let Ok(h_children) = open_reg_key(
        win32::HKEY_CURRENT_USER,
        GAME_CONFIG_STORE_CHILDREN_SUBKEY,
        win32::KEY_ENUMERATE_SUB_KEYS,
    ) {
        for sub in enum_subkeys(h_children) {
            if out.len() >= MAX_DISCOVERED_GAMES {
                break;
            }
            let rel = format!(r"{GAME_CONFIG_STORE_CHILDREN_SUBKEY}\{sub}");
            if let Ok(h_entry) = open_reg_key(
                win32::HKEY_CURRENT_USER,
                &rel,
                win32::KEY_QUERY_VALUE,
            ) {
                if let Some(exe_path) = read_hkey_str(h_entry, "MatchedExeFullPath") {
                    push_eligible_exe(&exe_path, &mut out, &mut seen_lower);
                }
                unsafe {
                    win32::RegCloseKey(h_entry);
                }
            }
        }
        unsafe {
            win32::RegCloseKey(h_children);
        }
    }

    // Источник B: библиотеки Steam (ограниченный обход steamapps\common)
    if out.len() < MAX_DISCOVERED_GAMES {
        for lib in discover_steam_library_dirs() {
            if out.len() >= MAX_DISCOVERED_GAMES {
                break;
            }
            let common_dir = PathBuf::from(&lib).join("steamapps").join("common");
            let candidates = scan_steam_common_dir_bounded(
                &common_dir,
                STEAM_SCAN_MAX_DEPTH,
                STEAM_SCAN_MAX_ENTRIES,
                MAX_DISCOVERED_GAMES,
            );
            for candidate in candidates {
                if out.len() >= MAX_DISCOVERED_GAMES {
                    break;
                }
                push_eligible_exe(&candidate, &mut out, &mut seen_lower);
            }
        }
    }

    // Источник C: Riot Games (VALORANT)
    if out.len() < MAX_DISCOVERED_GAMES {
        if let Ok(h_riot) = open_reg_key(
            win32::HKEY_CURRENT_USER,
            RIOT_VALORANT_UNINSTALL_SUBKEY,
            win32::KEY_QUERY_VALUE,
        ) {
            if let Some(loc) = read_hkey_str(h_riot, "InstallLocation") {
                if let Some(base) = normalize_library_dir_path(&loc) {
                    let candidate = PathBuf::from(&base)
                        .join("ShooterGame")
                        .join("Binaries")
                        .join("Win64")
                        .join("VALORANT-Win64-Shipping.exe");
                    push_eligible_exe(
                        &candidate.to_string_lossy(),
                        &mut out,
                        &mut seen_lower,
                    );
                }
            }
            unsafe {
                win32::RegCloseKey(h_riot);
            }
        }
    }

    out
}

/// Читает текущие значения `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` ДО записи.
/// Включает только игры, для которых `upsert_high_perf_gpu_preference` возвращает `Some(...)`.
#[cfg(target_os = "windows")]
pub fn snapshot_gpu_preferences_native(is_system: bool) -> Vec<GpuPreferenceSnapshotEntry> {
    if is_system {
        return Vec::new();
    }

    let games = discover_installed_game_exes_native(is_system);
    if games.is_empty() {
        return Vec::new();
    }

    let h_prefs = open_reg_key(
        win32::HKEY_CURRENT_USER,
        USER_GPU_PREFERENCES_SUBKEY,
        win32::KEY_QUERY_VALUE,
    )
    .ok();

    let mut out = Vec::with_capacity(games.len());
    for exe_path in games {
        match h_prefs {
            None => {
                if upsert_high_perf_gpu_preference(None).is_some() {
                    out.push(GpuPreferenceSnapshotEntry {
                        exe_path,
                        existed: false,
                        prev_value: None,
                    });
                }
            }
            Some(hkey) => match query_hkey_str_state(hkey, &exe_path) {
                RegStrQuery::Missing => {
                    if upsert_high_perf_gpu_preference(None).is_some() {
                        out.push(GpuPreferenceSnapshotEntry {
                            exe_path,
                            existed: false,
                            prev_value: None,
                        });
                    }
                }
                RegStrQuery::Found(prev) => {
                    if upsert_high_perf_gpu_preference(Some(&prev)).is_some() {
                        out.push(GpuPreferenceSnapshotEntry {
                            exe_path,
                            existed: true,
                            prev_value: Some(prev),
                        });
                    }
                }
                RegStrQuery::Error => {}
            },
        }
    }

    if let Some(hkey) = h_prefs {
        unsafe {
            win32::RegCloseKey(hkey);
        }
    }

    out
}

/// Записывает `GpuPreference=2;` в `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`
/// для каждой игры из снимка с сохранением прочих токенов (`AutoHDREnable=1;` и т.д.).
#[cfg(target_os = "windows")]
pub fn apply_gpu_preferences_gaming_native(
    snapshot: &[GpuPreferenceSnapshotEntry],
    is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    if is_system {
        let msg = tr(
            lang,
            "Discrete GPU preferences skipped in SYSTEM context (HKCU requires user session).",
            "Назначение дискретного GPU пропущено в контексте SYSTEM (HKCU требует пользовательскую сессию).",
        )
        .to_string();
        return ActionResult {
            success: true,
            message: msg.clone(),
            log_entries: vec![("info".to_string(), msg)],
        };
    }

    if snapshot.is_empty() {
        let msg = tr(
            lang,
            "No discovered games require discrete GPU preference updates.",
            "Не обнаружено игр, требующих обновления предпочтения дискретного GPU.",
        )
        .to_string();
        return ActionResult {
            success: true,
            message: msg.clone(),
            log_entries: vec![("info".to_string(), msg)],
        };
    }

    let h_prefs = match create_reg_key(
        win32::HKEY_CURRENT_USER,
        USER_GPU_PREFERENCES_SUBKEY,
        win32::KEY_QUERY_VALUE | win32::KEY_SET_VALUE,
    ) {
        Ok(h) => h,
        Err(rc) => {
            let msg = match lang {
                AppLanguage::En => format!(
                    "Failed to open UserGpuPreferences registry key (Win32 error {rc})."
                ),
                AppLanguage::Ru => format!(
                    "Не удалось открыть ключ реестра UserGpuPreferences (ошибка Win32 {rc})."
                ),
            };
            return ActionResult {
                success: false,
                message: msg.clone(),
                log_entries: vec![("error".to_string(), msg)],
            };
        }
    };

    let mut applied = 0usize;
    let mut already_optimal = 0usize;
    let mut skipped_invalid = 0usize;
    let mut failed = 0usize;
    let mut logs: Vec<(String, String)> = Vec::new();

    for entry in snapshot {
        if !is_eligible_game_exe_path(&entry.exe_path) {
            skipped_invalid += 1;
            logs.push((
                "warn".to_string(),
                match lang {
                    AppLanguage::En => {
                        format!("Skipped ineligible executable path: {}", entry.exe_path)
                    }
                    AppLanguage::Ru => {
                        format!("Пропущен недопустимый путь исполняемого файла: {}", entry.exe_path)
                    }
                },
            ));
            continue;
        }

        let live_val = match query_hkey_str_state(h_prefs, &entry.exe_path) {
            RegStrQuery::Found(s) => Some(s),
            _ => None,
        };
        let base = live_val.as_deref().or(entry.prev_value.as_deref());
        let Some(new_val) = upsert_high_perf_gpu_preference(base) else {
            already_optimal += 1;
            continue;
        };

        let exe_label = Path::new(&entry.exe_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&entry.exe_path);

        match write_hkey_sz(h_prefs, &entry.exe_path, &new_val) {
            Ok(()) => {
                applied += 1;
                logs.push((
                    "info".to_string(),
                    match lang {
                        AppLanguage::En => {
                            format!("Discrete GPU preference set for {exe_label}: {new_val}")
                        }
                        AppLanguage::Ru => {
                            format!("Дискретный GPU назначен для {exe_label}: {new_val}")
                        }
                    },
                ));
            }
            Err(rc) => {
                failed += 1;
                logs.push((
                    "warn".to_string(),
                    match lang {
                        AppLanguage::En => format!(
                            "Failed to set GPU preference for {exe_label} (Win32 error {rc})."
                        ),
                        AppLanguage::Ru => format!(
                            "Не удалось назначить дискретный GPU для {exe_label} (ошибка Win32 {rc})."
                        ),
                    },
                ));
            }
        }
    }

    unsafe {
        win32::RegCloseKey(h_prefs);
    }

    if applied == 0 && failed > 0 {
        let msg = tr(
            lang,
            "Failed to apply discrete GPU preferences.",
            "Не удалось применить настройки дискретного GPU.",
        )
        .to_string();
        logs.push(("error".to_string(), msg.clone()));
        return ActionResult {
            success: false,
            message: msg,
            log_entries: logs,
        };
    }

    let summary = match lang {
        AppLanguage::En => format!(
            "Applied High Performance GPU preference (GpuPreference=2;) for {applied} game(s) ({already_optimal} already optimal, {skipped_invalid} skipped)."
        ),
        AppLanguage::Ru => format!(
            "Назначен производительный GPU (GpuPreference=2;) для {applied} игр (уже настроено: {already_optimal}, пропущено: {skipped_invalid})."
        ),
    };
    logs.push(("success".to_string(), summary.clone()));
    ActionResult {
        success: failed == 0 || applied > 0,
        message: summary,
        log_entries: logs,
    }
}

/// Восстанавливает исходные значения `UserGpuPreferences` по снимку (или удаляет созданные записи).
#[cfg(target_os = "windows")]
pub fn restore_gpu_preferences_native(
    snapshot: &[GpuPreferenceSnapshotEntry],
    is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    if is_system {
        let msg = tr(
            lang,
            "Discrete GPU preferences restore skipped in SYSTEM context (HKCU requires user session).",
            "Откат предпочтений GPU пропущен в контексте SYSTEM (HKCU требует пользовательскую сессию).",
        )
        .to_string();
        return ActionResult {
            success: true,
            message: msg.clone(),
            log_entries: vec![("info".to_string(), msg)],
        };
    }

    if snapshot.is_empty() {
        return ActionResult {
            success: true,
            message: tr(
                lang,
                "No discrete GPU preference entries to restore.",
                "Нет сохранённых предпочтений GPU для восстановления.",
            )
            .to_string(),
            log_entries: Vec::new(),
        };
    }

    let mut h_prefs_opt: Option<usize> = match open_reg_key(
        win32::HKEY_CURRENT_USER,
        USER_GPU_PREFERENCES_SUBKEY,
        win32::KEY_SET_VALUE,
    ) {
        Ok(h) => Some(h),
        Err(win32::ERROR_FILE_NOT_FOUND) => None,
        Err(rc) => {
            let msg = match lang {
                AppLanguage::En => format!(
                    "Failed to open UserGpuPreferences for restore (Win32 error {rc})."
                ),
                AppLanguage::Ru => format!(
                    "Не удалось открыть UserGpuPreferences для отката (ошибка Win32 {rc})."
                ),
            };
            return ActionResult {
                success: false,
                message: msg.clone(),
                log_entries: vec![("error".to_string(), msg)],
            };
        }
    };

    let mut restored = 0usize;
    let mut skipped_invalid = 0usize;
    let mut failed = 0usize;
    let mut logs: Vec<(String, String)> = Vec::new();

    for entry in snapshot {
        if !is_eligible_game_exe_path(&entry.exe_path) {
            skipped_invalid += 1;
            logs.push((
                "warn".to_string(),
                match lang {
                    AppLanguage::En => format!(
                        "Skipped ineligible executable path during GPU restore: {}",
                        entry.exe_path
                    ),
                    AppLanguage::Ru => format!(
                        "Пропущен недопустимый путь при откате GPU: {}",
                        entry.exe_path
                    ),
                },
            ));
            continue;
        }

        let exe_label = Path::new(&entry.exe_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&entry.exe_path);

        if entry.existed {
            if let Some(ref prev) = entry.prev_value {
                if h_prefs_opt.is_none() {
                    match create_reg_key(
                        win32::HKEY_CURRENT_USER,
                        USER_GPU_PREFERENCES_SUBKEY,
                        win32::KEY_SET_VALUE,
                    ) {
                        Ok(h) => h_prefs_opt = Some(h),
                        Err(rc) => {
                            failed += 1;
                            logs.push((
                                "warn".to_string(),
                                match lang {
                                    AppLanguage::En => format!(
                                        "Failed to recreate UserGpuPreferences for {exe_label} (Win32 error {rc})."
                                    ),
                                    AppLanguage::Ru => format!(
                                        "Не удалось создать ключ UserGpuPreferences для {exe_label} (ошибка Win32 {rc})."
                                    ),
                                },
                            ));
                            continue;
                        }
                    }
                }
                if let Some(hkey) = h_prefs_opt {
                    match write_hkey_sz(hkey, &entry.exe_path, prev) {
                        Ok(()) => restored += 1,
                        Err(rc) => {
                            failed += 1;
                            logs.push((
                                "warn".to_string(),
                                match lang {
                                    AppLanguage::En => format!(
                                        "Failed to restore GPU preference for {exe_label} (Win32 error {rc})."
                                    ),
                                    AppLanguage::Ru => format!(
                                        "Не удалось восстановить параметр GPU для {exe_label} (ошибка Win32 {rc})."
                                    ),
                                },
                            ));
                        }
                    }
                }
            } else if let Some(hkey) = h_prefs_opt {
                match delete_hkey_value(hkey, &entry.exe_path) {
                    Ok(()) => restored += 1,
                    Err(rc) => {
                        failed += 1;
                        logs.push((
                            "warn".to_string(),
                            match lang {
                                AppLanguage::En => format!(
                                    "Failed to clean up GPU preference for {exe_label} (Win32 error {rc})."
                                ),
                                AppLanguage::Ru => format!(
                                    "Не удалось очистить параметр GPU для {exe_label} (ошибка Win32 {rc})."
                                ),
                            },
                        ));
                    }
                }
            } else {
                restored += 1;
            }
        } else if let Some(hkey) = h_prefs_opt {
            match delete_hkey_value(hkey, &entry.exe_path) {
                Ok(()) => restored += 1,
                Err(rc) => {
                    failed += 1;
                    logs.push((
                        "warn".to_string(),
                        match lang {
                            AppLanguage::En => format!(
                                "Failed to delete GPU preference for {exe_label} (Win32 error {rc})."
                            ),
                            AppLanguage::Ru => format!(
                                "Не удалось удалить параметр GPU для {exe_label} (ошибка Win32 {rc})."
                            ),
                        },
                    ));
                }
            }
        } else {
            restored += 1;
        }
    }

    if let Some(hkey) = h_prefs_opt {
        unsafe {
            win32::RegCloseKey(hkey);
        }
    }

    let ok = failed == 0;
    let message = match lang {
        AppLanguage::En => {
            if ok {
                format!(
                    "Restored discrete GPU preferences for {restored} game(s){}.",
                    if skipped_invalid > 0 {
                        format!(" ({skipped_invalid} invalid skipped)")
                    } else {
                        String::new()
                    }
                )
            } else {
                format!(
                    "Discrete GPU preferences restore completed with {failed} error(s) ({restored} restored)."
                )
            }
        }
        AppLanguage::Ru => {
            if ok {
                format!(
                    "Восстановлены настройки дискретного GPU для {restored} игр{}.",
                    if skipped_invalid > 0 {
                        format!(" (пропущено недопустимых: {skipped_invalid})")
                    } else {
                        String::new()
                    }
                )
            } else {
                format!(
                    "Откат предпочтений GPU завершён с ошибками: {failed} (восстановлено: {restored})."
                )
            }
        }
    };
    logs.push((
        if ok { "success" } else { "warn" }.to_string(),
        message.clone(),
    ));

    ActionResult {
        success: ok,
        message,
        log_entries: logs,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn discover_installed_game_exes_native(_is_system: bool) -> Vec<String> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_gpu_preferences_native(_is_system: bool) -> Vec<GpuPreferenceSnapshotEntry> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn apply_gpu_preferences_gaming_native(
    _snapshot: &[GpuPreferenceSnapshotEntry],
    _is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: true,
        message: tr(
            lang,
            "Discrete GPU preferences skipped on non-Windows host.",
            "Настройка дискретного GPU пропущена вне Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn restore_gpu_preferences_native(
    _snapshot: &[GpuPreferenceSnapshotEntry],
    _is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: true,
        message: tr(
            lang,
            "Discrete GPU preferences restore skipped on non-Windows host.",
            "Откат предпочтений GPU пропущен вне Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_upsert_high_perf_gpu_preference_preserves_tokens_and_skips_optimal() {
        assert_eq!(
            upsert_high_perf_gpu_preference(None),
            Some("GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("")),
            Some("GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some(" ; ; ")),
            Some("GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("AutoHDREnable=1;")),
            Some("AutoHDREnable=1;GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("AutoHDREnable=1;SwapEffectUpgradeEnable=1")),
            Some("AutoHDREnable=1;SwapEffectUpgradeEnable=1;GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("AutoHDREnable=1;GpuPreference=1;")),
            Some("AutoHDREnable=1;GpuPreference=2;".to_string())
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("GpuPreference=2;")),
            None
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("AutoHDREnable=1;GpuPreference=2;")),
            None
        );
        assert_eq!(
            upsert_high_perf_gpu_preference(Some("  gpupreference=2 ; SwapEffectUpgradeEnable=1; ")),
            None
        );
    }

    #[test]
    fn test_parse_steam_library_paths_unescape_and_dedup() {
        let vdf = r#"
// Steam library configuration
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"730"		"32000000000"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		"Games"
		"some_key"	"path"
		"other_key"	"not_a_library_path"
	}
	"2"
	{
		"path"		"d:\\steamlibrary\\"
		"label"		"Duplicate"
	}
	"3"
	{
		"path"		""
	}
	"4"
	{
		"Path"		"E:\\Games\\Steam\\"
	}
}
"#;
        let parsed = parse_steam_library_paths(vdf);
        assert_eq!(
            parsed,
            vec![
                r"C:\Program Files (x86)\Steam".to_string(),
                r"D:\SteamLibrary".to_string(),
                r"E:\Games\Steam".to_string(),
            ]
        );
    }

    #[test]
    fn test_is_eligible_game_exe_path_acceptance_and_exclusions() {
        // Valid game executables
        assert!(is_eligible_game_exe_path(
            r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"
        ));
        assert!(is_eligible_game_exe_path(
            r"D:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"
        ));
        assert!(is_eligible_game_exe_path(
            r"D:\SteamLibrary\steamapps\common\Path of Exile\PathOfExileSteam.exe"
        ));
        assert!(is_eligible_game_exe_path(r"D:\Games\Call of Duty\cod.exe"));
        assert!(is_eligible_game_exe_path(r"D:\Игры\Elden Ring\eldenring.exe"));
        assert!(is_eligible_game_exe_path(
            r"C:\Program Files\WindowsApps\BethesdaSoftworks.DOOMEternal-PC_1.0.0.0_x64\DOOMEternalx64vk.exe"
        ));

        // Path format & traversal rejections
        assert!(!is_eligible_game_exe_path(""));
        assert!(!is_eligible_game_exe_path(r"games\cs2.exe"));
        assert!(!is_eligible_game_exe_path("C:/Games/cs2.exe"));
        assert!(!is_eligible_game_exe_path(r"C:\Games\..\cs2.exe"));
        assert!(!is_eligible_game_exe_path(r"C:\Games\cs2.dll"));
        assert!(!is_eligible_game_exe_path(r"C:\Games\.exe"));
        assert!(!is_eligible_game_exe_path(r" C:\Games\cs2.exe"));

        // Excluded directories
        assert!(!is_eligible_game_exe_path(r"C:\Windows\System32\notepad.exe"));
        assert!(!is_eligible_game_exe_path(
            r"C:\Windows\SystemApps\Microsoft.LockApp_cw5n1h2txyewy\LockApp.exe"
        ));
        assert!(!is_eligible_game_exe_path(
            r"D:\SystemApps\SomeApp\helper.exe"
        ));
        assert!(!is_eligible_game_exe_path(
            r"C:\Program Files\WindowsApps\Microsoft.GamingApp_2401.1001.1.0_x64\XboxPcApp.exe"
        ));
        assert!(!is_eligible_game_exe_path(
            r"C:\Users\Player\AppData\Local\Temp\cs2.exe"
        ));

        // Excluded stems, prefixes, and substrings
        for blocked in [
            r"C:\Program Files\App\explorer.exe",
            r"C:\Tools\dwm.exe",
            r"C:\Tools\cmd.exe",
            r"C:\Tools\powershell.exe",
            r"C:\Tools\pwsh.exe",
            r"C:\Tools\conhost.exe",
            r"C:\Tools\WindowsTerminal.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Mozilla Firefox\firefox.exe",
            r"C:\Program Files\BraveSoftware\brave.exe",
            r"C:\Program Files\Opera\opera.exe",
            r"C:\Program Files\Vivaldi\vivaldi.exe",
            r"C:\Users\Player\AppData\Local\Discord\Discord.exe",
            r"C:\Users\Player\AppData\Roaming\Telegram Desktop\Telegram.exe",
            r"C:\Apps\AyuGram\AyuGram.exe",
            r"C:\Apps\Spotify\Spotify.exe",
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
            r"C:\Program Files (x86)\Common Files\Steam\SteamService.exe",
            r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
            r"C:\Program Files (x86)\Epic Games\EpicWebHelper.exe",
            r"C:\Program Files\Electronic Arts\EA Desktop\EADesktop.exe",
            r"C:\Program Files\Electronic Arts\EA Desktop\EALauncher.exe",
            r"C:\Program Files\AMD\CNext\CNext\RadeonSoftware.exe",
            r"C:\Program Files\AMD\CNext\CNext\AMDRSServ.exe",
            r"C:\Program Files\NVIDIA Corporation\NvContainer\nvcontainer.exe",
            r"C:\Program Files\NVIDIA Corporation\NVIDIA App\CEF\NVIDIA Overlay.exe",
            r"C:\Program Files\NVIDIA Corporation\NVIDIA GeForce Experience\NvidiaShare.exe",
            r"C:\Program Files\NVIDIA Corporation\NVIDIA GeForce Experience\NVIDIA Share.exe",
            r"C:\Program Files\obs-studio\bin\64bit\obs64.exe",
            r"C:\Program Files\obs-studio\bin\32bit\obs32.exe",
            r"C:\Program Files (x86)\Overwolf\Overwolf.exe",
            r"C:\Program Files (x86)\Overwolf\OverwolfBrowser.exe",
            r"C:\Users\Player\AppData\Local\Medal\Medal.exe",
            r"C:\Users\Player\AppData\Local\Medal\MedalEncoder.exe",
            r"D:\Steam\steamapps\common\wallpaper_engine\wallpaper32.exe",
            r"D:\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe",
            r"C:\Users\Player\AppData\Local\Programs\Lively Wallpaper\Lively.exe",
            r"C:\Users\Player\AppData\Local\Programs\Microsoft VS Code\Code.exe",
            r"C:\Program Files\Microsoft Visual Studio\devenv.exe",
            r"C:\Apps\UltraGamingMode\UltraGamingMode.exe",
            r"D:\Steam\steamapps\common\Steamworks Shared\_CommonRedist\DirectX\DXSETUP.exe",
            r"D:\Steam\vcredist_x64.exe",
            r"D:\Steam\VC_redist.x64.exe",
            r"D:\Games\MyGame\unins000.exe",
            r"D:\Games\MyGame\UnityCrashHandler64.exe",
            r"D:\Games\MyGame\GameSetup.exe",
            r"D:\Games\MyGame\LauncherInstaller.exe",
            r"D:\Games\MyGame\CustomCrashHandler.exe",
            r"D:\Games\MyGame\CrashReporter.exe",
        ] {
            assert!(
                !is_eligible_game_exe_path(blocked),
                "expected blocked exe to be rejected: {blocked}"
            );
        }
    }

    #[test]
    fn test_gpu_preference_snapshot_entry_json_roundtrip() {
        let entries = vec![
            GpuPreferenceSnapshotEntry {
                exe_path: r"C:\Games\cs2.exe".to_string(),
                existed: true,
                prev_value: Some("AutoHDREnable=1;".to_string()),
            },
            GpuPreferenceSnapshotEntry {
                exe_path: r"D:\Games\eldenring.exe".to_string(),
                existed: false,
                prev_value: None,
            },
        ];

        let json = serde_json::to_string(&entries).expect("serialize snapshot entries");
        assert!(json.contains("\"ExePath\""));
        assert!(json.contains("\"Existed\""));
        assert!(json.contains("\"PrevValue\""));

        let decoded: Vec<GpuPreferenceSnapshotEntry> =
            serde_json::from_str(&json).expect("deserialize snapshot entries");
        assert_eq!(decoded, entries);

        let minimal_json = r#"[{"ExePath":"C:\\Games\\GTA5.exe"}]"#;
        let decoded_minimal: Vec<GpuPreferenceSnapshotEntry> =
            serde_json::from_str(minimal_json).expect("deserialize minimal entry");
        assert_eq!(
            decoded_minimal,
            vec![GpuPreferenceSnapshotEntry {
                exe_path: r"C:\Games\GTA5.exe".to_string(),
                existed: false,
                prev_value: None,
            }]
        );
    }

    #[test]
    fn test_scan_steam_common_dir_bounded_depth_and_limits() {
        let root = std::env::temp_dir().join(format!(
            "ugm_gpu_prefs_scan_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);

        let common = root.join("steamapps").join("common");
        // Depth 0: <GameDir>\GTA5.exe
        let g1 = common.join("GTA V");
        fs::create_dir_all(&g1).unwrap();
        fs::write(g1.join("GTA5.exe"), b"MZ").unwrap();

        // Depth 3: <GameDir>\game\bin\win64\cs2.exe
        let g2 = common.join("Counter-Strike Global Offensive").join("game").join("bin").join("win64");
        fs::create_dir_all(&g2).unwrap();
        fs::write(g2.join("cs2.exe"), b"MZ").unwrap();

        // Depth 4 (beyond max_depth=3): should NOT be visited
        let g3 = common.join("DeepGame").join("a").join("b").join("c").join("d");
        fs::create_dir_all(&g3).unwrap();
        fs::write(g3.join("Deadlock.exe"), b"MZ").unwrap();

        // Non-known executable: should NOT match
        fs::write(g1.join("steamwebhelper.exe"), b"MZ").unwrap();

        let found = scan_steam_common_dir_bounded(&common, 3, 300, 64);
        assert!(found.iter().any(|p| p.ends_with("GTA5.exe")));
        assert!(found.iter().any(|p| p.ends_with("cs2.exe")));
        assert!(!found.iter().any(|p| p.ends_with("Deadlock.exe")));
        assert!(!found.iter().any(|p| p.ends_with("steamwebhelper.exe")));

        // Verify max_entries cap strictly bounds traversal
        let capped = scan_steam_common_dir_bounded(&common, 3, 2, 64);
        assert!(capped.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_is_system_guards_skip_discovery_and_hkcu_mutations() {
        assert!(discover_installed_game_exes_native(true).is_empty());
        assert!(snapshot_gpu_preferences_native(true).is_empty());

        let dummy = vec![GpuPreferenceSnapshotEntry {
            exe_path: r"C:\Games\cs2.exe".to_string(),
            existed: false,
            prev_value: None,
        }];
        let apply_res = apply_gpu_preferences_gaming_native(&dummy, true, AppLanguage::En);
        assert!(apply_res.success);
        assert!(apply_res
            .log_entries
            .iter()
            .all(|(lvl, _)| matches!(lvl.as_str(), "info" | "warn" | "error" | "success")));

        let restore_res = restore_gpu_preferences_native(&dummy, true, AppLanguage::Ru);
        assert!(restore_res.success);
        assert!(restore_res
            .log_entries
            .iter()
            .all(|(lvl, _)| matches!(lvl.as_str(), "info" | "warn" | "error" | "success")));
    }
}
