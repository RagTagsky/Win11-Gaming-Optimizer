use super::*;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or("").trim();
    if core.is_empty() {
        return None;
    }
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts.get(1).copied().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.get(2).copied().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver_tuple(latest), parse_semver_tuple(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn contains_cyrillic(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{0400}'..='\u{04FF}'))
}

pub fn format_release_notes_preview_lang(
    raw_notes: &str,
    lang: crate::themes::AppLanguage,
) -> String {
    let mut candidates = Vec::new();
    for raw_line in raw_notes.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line == "---" {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if line.starts_with('#')
            || line.starts_with("<!--")
            || lower.contains("sha-256")
            || lower.contains("sha256sums")
        {
            break;
        }
        candidates.push(line);
    }

    let has_ru = candidates.iter().any(|l| contains_cyrillic(l));
    let has_en = candidates.iter().any(|l| !contains_cyrillic(l));

    let filtered: Vec<&str> = if has_ru && has_en {
        match lang {
            crate::themes::AppLanguage::Ru => candidates
                .into_iter()
                .filter(|l| contains_cyrillic(l))
                .take(3)
                .collect(),
            crate::themes::AppLanguage::En => candidates
                .into_iter()
                .filter(|l| !contains_cyrillic(l))
                .take(3)
                .collect(),
        }
    } else {
        candidates.into_iter().take(3).collect()
    };

    filtered.join("\n")
}

pub fn format_release_notes_preview(raw_notes: &str) -> String {
    format_release_notes_preview_lang(raw_notes, crate::themes::AppLanguage::Ru)
}

pub fn is_allowed_github_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with("https://")
        || trimmed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '"' | '\'' | '`' | '\\' | '<' | '>' | ';' | '|' | '&')
        })
    {
        return false;
    }
    let rest = &trimmed["https://".len()..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    let path_lower = rest[authority_end..].to_ascii_lowercase();

    match host.as_str() {
        "github.com" => {
            path_lower == "/ragtagsky/win11-gaming-optimizer"
                || path_lower.starts_with("/ragtagsky/win11-gaming-optimizer/")
        }
        "api.github.com" => path_lower.starts_with("/repos/ragtagsky/win11-gaming-optimizer/"),
        _ => false,
    }
}

pub fn extract_release_download_tag(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return None;
    }
    let rest = &trimmed["https://".len()..];
    let path_start = rest.find('/')?;
    let path = &rest[path_start..];
    const PREFIX: &str = "/ragtagsky/win11-gaming-optimizer/releases/download/";
    if path.len() <= PREFIX.len() || !path.is_char_boundary(PREFIX.len()) {
        return None;
    }
    if !path[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let after_dl = &path[PREFIX.len()..];
    let slash_idx = after_dl.find('/')?;
    let tag = &after_dl[..slash_idx];
    if tag.is_empty() || parse_semver_tuple(tag).is_none() {
        return None;
    }
    Some(tag)
}

pub(crate) fn extract_release_download_file(url: &str, tag: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = trimmed.strip_prefix("https://")?;
    let path_start = rest.find('/')?;
    let path = &rest[path_start..];
    let expected_prefix = format!(
        "/ragtagsky/win11-gaming-optimizer/releases/download/{}/",
        tag
    );
    if path.len() <= expected_prefix.len() || !path.is_char_boundary(expected_prefix.len()) {
        return None;
    }
    if !path[..expected_prefix.len()].eq_ignore_ascii_case(&expected_prefix) {
        return None;
    }
    let file_part = &path[expected_prefix.len()..];
    if file_part.is_empty() || file_part.contains(['/', '?', '#']) {
        return None;
    }
    Some(file_part.to_string())
}

pub fn validate_release_update_urls_lang(
    installer_url: &str,
    checksum_url: &str,
    expected_file_name: &str,
    current_version: &str,
    lang: crate::themes::AppLanguage,
) -> Result<String, String> {
    let is_en = lang.is_en();
    if !is_allowed_github_url(installer_url) || !is_allowed_github_url(checksum_url) {
        return Err(if is_en {
            "Release URL failed trusted GitHub origin verification.".to_string()
        } else {
            "URL релиза не проходит проверку доверенного источника GitHub.".to_string()
        });
    }
    if !is_safe_asset_filename(expected_file_name) {
        return Err(if is_en {
            "Invalid installer asset filename.".to_string()
        } else {
            "Недопустимое имя файла установщика.".to_string()
        });
    }

    let tag_inst = extract_release_download_tag(installer_url).ok_or_else(|| {
        if is_en {
            "Installer URL must match /releases/download/<tag>/<file>.".to_string()
        } else {
            "URL установщика должен указывать на /releases/download/<tag>/<file>.".to_string()
        }
    })?;
    let tag_sum = extract_release_download_tag(checksum_url).ok_or_else(|| {
        if is_en {
            "SHA256SUMS.txt URL must match /releases/download/<tag>/SHA256SUMS.txt.".to_string()
        } else {
            "URL SHA256SUMS.txt должен указывать на /releases/download/<tag>/SHA256SUMS.txt."
                .to_string()
        }
    })?;

    if tag_inst != tag_sum {
        return Err(if is_en {
            format!(
                "Release tag mismatch between installer ('{}') and SHA256SUMS.txt ('{}').",
                tag_inst, tag_sum
            )
        } else {
            format!(
                "Несовпадение тегов релиза между установщиком ('{}') и SHA256SUMS.txt ('{}').",
                tag_inst, tag_sum
            )
        });
    }
    if !is_newer_version(tag_inst, current_version) {
        return Err(if is_en {
            format!(
                "Refusing downgrade or reinstall: release '{}' is not newer than current '{}'.",
                tag_inst, current_version
            )
        } else {
            format!(
                "Отказ от понижения или повторной установки версии: релиз '{}' не новее текущей '{}'.",
                tag_inst, current_version
            )
        });
    }

    let inst_file = extract_release_download_file(installer_url, tag_inst).ok_or_else(|| {
        if is_en {
            "Invalid file path in installer URL.".to_string()
        } else {
            "Недопустимый путь файла в URL установщика.".to_string()
        }
    })?;
    if !inst_file.eq_ignore_ascii_case(expected_file_name.trim()) {
        return Err(if is_en {
            format!(
                "URL filename ('{}') does not match expected '{}'.",
                inst_file, expected_file_name
            )
        } else {
            format!(
                "Имя файла в URL ('{}') не совпадает с ожидаемым '{}'.",
                inst_file, expected_file_name
            )
        });
    }

    let sum_file = extract_release_download_file(checksum_url, tag_sum).ok_or_else(|| {
        if is_en {
            "Invalid file path in SHA256SUMS.txt URL.".to_string()
        } else {
            "Недопустимый путь файла в URL SHA256SUMS.txt.".to_string()
        }
    })?;
    if !sum_file.eq_ignore_ascii_case("SHA256SUMS.txt") {
        return Err(if is_en {
            format!(
                "Checksum URL must point to SHA256SUMS.txt, got '{}'.",
                sum_file
            )
        } else {
            format!(
                "URL контрольных сумм должен указывать на SHA256SUMS.txt, получено '{}'.",
                sum_file
            )
        });
    }

    Ok(tag_inst.to_string())
}

pub fn validate_release_update_urls(
    installer_url: &str,
    checksum_url: &str,
    expected_file_name: &str,
    current_version: &str,
) -> Result<String, String> {
    validate_release_update_urls_lang(
        installer_url,
        checksum_url,
        expected_file_name,
        current_version,
        crate::themes::AppLanguage::Ru,
    )
}

pub fn is_safe_asset_filename(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.len() > 128 || t.contains("..") {
        return false;
    }
    t.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress_block(h: &mut [u32; 8], chunk: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let next = [a, b, c, d, e, f, g, hh];
        for (dst, add) in h.iter_mut().zip(next.iter()) {
            *dst = dst.wrapping_add(*add);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                Self::compress_block(&mut self.h, &self.buf);
                self.buf_len = 0;
            }
        }
        for chunk in data.chunks_exact(64) {
            Self::compress_block(&mut self.h, chunk);
        }
        let rem = data.chunks_exact(64).remainder();
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            Self::compress_block(&mut self.h, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        Self::compress_block(&mut self.h, &self.buf);

        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = [0u8; 64];
        for (i, word) in self.h.iter().enumerate() {
            let bytes = word.to_be_bytes();
            for (j, b) in bytes.iter().enumerate() {
                let idx = (i * 4 + j) * 2;
                out[idx] = HEX[(b >> 4) as usize];
                out[idx + 1] = HEX[(b & 0x0f) as usize];
            }
        }
        String::from_utf8(out.to_vec()).unwrap_or_default()
    }
}

pub(crate) fn sha256_file_hex_and_magic(path: &Path) -> std::io::Result<(String, u64, [u8; 8])> {
    use std::io::{BufReader, Read};
    let file = std::fs::File::open(path)?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut total: u64 = 0;
    let mut magic = [0u8; 8];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if total < 8 {
            let start = total as usize;
            let copy_len = (8 - start).min(n);
            magic[start..start + copy_len].copy_from_slice(&chunk[..copy_len]);
        }
        total = total.saturating_add(n as u64);
        hasher.update(&chunk[..n]);
    }
    Ok((hasher.finalize_hex(), total, magic))
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

fn find_expected_sha256_in_manifest(
    manifest_text: &str,
    expected_filename: &str,
    lang: crate::themes::AppLanguage,
) -> Result<String, String> {
    let mut expected_hash: Option<String> = None;
    for raw_line in manifest_text.trim_start_matches('\u{feff}').lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash_tok) = parts.next() else { continue };
        let Some(file_tok) = parts.next() else { continue };
        let clean_name = file_tok
            .trim_start_matches('*')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("");
        if hash_tok.len() == 64
            && hash_tok.chars().all(|c| c.is_ascii_hexdigit())
            && clean_name.eq_ignore_ascii_case(expected_filename)
        {
            expected_hash = Some(hash_tok.to_ascii_lowercase());
            break;
        }
    }
    expected_hash.ok_or_else(|| {
        if lang.is_en() {
            format!(
                "File '{}' was not found in SHA256SUMS.txt — installation aborted for security.",
                expected_filename
            )
        } else {
            format!(
                "Файл '{}' не найден в SHA256SUMS.txt — установка отменена по соображениям безопасности.",
                expected_filename
            )
        }
    })
}

fn check_sha256_digest_match(
    expected: &str,
    actual: &str,
    expected_filename: &str,
    lang: crate::themes::AppLanguage,
) -> Result<(), String> {
    if actual != expected {
        return Err(if lang.is_en() {
            format!(
                "SHA-256 checksum mismatch for '{}': expected {}, got {}.",
                expected_filename, expected, actual
            )
        } else {
            format!(
                "Несовпадение контрольной суммы SHA-256 для '{}': ожидалось {}, получено {}.",
                expected_filename, expected, actual
            )
        });
    }
    Ok(())
}

pub fn verify_sha256_manifest_lang(
    manifest_text: &str,
    expected_filename: &str,
    file_bytes: &[u8],
    lang: crate::themes::AppLanguage,
) -> Result<(), String> {
    let expected = find_expected_sha256_in_manifest(manifest_text, expected_filename, lang)?;
    let actual = sha256_hex(file_bytes);
    check_sha256_digest_match(&expected, &actual, expected_filename, lang)
}

pub fn verify_sha256_manifest(
    manifest_text: &str,
    expected_filename: &str,
    file_bytes: &[u8],
) -> Result<(), String> {
    verify_sha256_manifest_lang(
        manifest_text,
        expected_filename,
        file_bytes,
        crate::themes::AppLanguage::Ru,
    )
}

pub fn parse_github_release_json_lang(
    raw_json: &str,
    current_version: &str,
    lang: crate::themes::AppLanguage,
) -> Result<UpdateInfo, String> {
    let val: serde_json::Value = serde_json::from_str(raw_json.trim_start_matches('\u{feff}'))
        .map_err(|e| {
            if lang.is_en() {
                format!("Failed to parse GitHub Releases API response: {}", e)
            } else {
                format!("Ошибка разбора ответа GitHub Releases API: {}", e)
            }
        })?;

    let tag_raw = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            if lang.is_en() {
                "GitHub API response is missing tag_name".to_string()
            } else {
                "Ответ GitHub API не содержит tag_name".to_string()
            }
        })?;
    let latest_version = tag_raw.trim().trim_start_matches(['v', 'V']).to_string();
    let default_url = format!("https://github.com/{}/releases", GITHUB_REPO);
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .filter(|u| is_allowed_github_url(u))
        .unwrap_or(&default_url)
        .to_string();
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(2000)
        .collect::<String>();

    let mut exe_setup: Option<(String, String, Option<u64>)> = None;
    let mut exe_portable: Option<(String, String, Option<u64>)> = None;
    let mut msi_any: Option<(String, String, Option<u64>)> = None;
    let mut checksum_url: Option<String> = None;

    if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let Some(name) = asset.get("name").and_then(|v| v.as_str()) else { continue };
            let Some(url) = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .filter(|u| is_allowed_github_url(u))
            else {
                continue;
            };
            if !is_safe_asset_filename(name) {
                continue;
            }
            let size = asset.get("size").and_then(|v| v.as_u64());
            let lower = name.to_ascii_lowercase();
            if lower == "sha256sums.txt" {
                checksum_url = Some(url.to_string());
            } else if lower.ends_with(".exe") {
                if lower.contains("setup") && exe_setup.is_none() {
                    exe_setup = Some((url.to_string(), name.to_string(), size));
                } else if !lower.contains("setup") && exe_portable.is_none() {
                    exe_portable = Some((url.to_string(), name.to_string(), size));
                }
            } else if lower.ends_with(".msi") && msi_any.is_none() {
                msi_any = Some((url.to_string(), name.to_string(), size));
            }
        }
    }

    let setup_url = exe_setup.as_ref().map(|(u, _, _)| u.clone());
    let setup_size_bytes = exe_setup.as_ref().and_then(|(_, _, s)| *s);
    let msi_url = msi_any.as_ref().map(|(u, _, _)| u.clone());
    let msi_size_bytes = msi_any.as_ref().and_then(|(_, _, s)| *s);
    let portable_url = exe_portable.as_ref().map(|(u, _, _)| u.clone());
    let portable_size_bytes = exe_portable.as_ref().and_then(|(_, _, s)| *s);

    let chosen = exe_setup.or(exe_portable).or(msi_any);
    let (installer_url, installer_name, size_bytes) = match chosen {
        Some((u, n, s)) => (Some(u), Some(n), s),
        None => (None, None, None),
    };

    Ok(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: latest_version.clone(),
        has_update: is_newer_version(&latest_version, current_version),
        release_url: html_url,
        published_at,
        release_notes,
        installer_url,
        installer_name,
        checksum_url,
        size_bytes,
        setup_url,
        setup_size_bytes,
        msi_url,
        msi_size_bytes,
        portable_url,
        portable_size_bytes,
    })
}

pub fn parse_github_release_json(
    raw_json: &str,
    current_version: &str,
) -> Result<UpdateInfo, String> {
    parse_github_release_json_lang(raw_json, current_version, crate::themes::AppLanguage::Ru)
}

pub(crate) fn resolve_curl_exe() -> PathBuf {
    resolve_system32_binary("curl.exe")
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\curl.exe"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CurlTlsProfile {
    ModernBestEffort,
    ModernLegacyNoFlag,
    Tls12Http11BestEffort,
    Tls12Http11LegacyNoFlag,
}

pub(crate) fn build_curl_github_args(
    mode_flag: &str,
    profile: CurlTlsProfile,
    max_redirs: &str,
    timeout_secs: &str,
    extra_args: &[&str],
    url: &str,
) -> Vec<String> {
    let mut args = vec![
        "-q".to_string(),
        mode_flag.to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--proto-redir".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        "10".to_string(),
    ];
    match profile {
        CurlTlsProfile::ModernBestEffort => {
            args.push("--ssl-revoke-best-effort".to_string());
        }
        CurlTlsProfile::ModernLegacyNoFlag => {}
        CurlTlsProfile::Tls12Http11BestEffort => {
            args.push("--ssl-revoke-best-effort".to_string());
            args.push("--tlsv1.2".to_string());
            args.push("--tls-max".to_string());
            args.push("1.2".to_string());
            args.push("--http1.1".to_string());
        }
        CurlTlsProfile::Tls12Http11LegacyNoFlag => {
            args.push("--tlsv1.2".to_string());
            args.push("--http1.1".to_string());
        }
    }
    args.extend([
        "--max-redirs".to_string(),
        max_redirs.to_string(),
        "--max-time".to_string(),
        timeout_secs.to_string(),
        "-A".to_string(),
        format!("UltraGamingMode/{}", APP_VERSION),
    ]);
    for extra in extra_args {
        args.push((*extra).to_string());
    }
    args.push("--".to_string());
    args.push(url.to_string());
    args
}

pub fn format_curl_failure_lang(
    raw_stderr: &str,
    exit_code: Option<i32>,
    attempts: usize,
    lang: crate::themes::AppLanguage,
) -> String {
    let clean_detail: String = raw_stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    let detail = if clean_detail.is_empty() {
        format!("curl exit {:?}", exit_code)
    } else {
        clean_detail
    };
    let lower = detail.to_ascii_lowercase();
    let is_tls = matches!(exit_code, Some(35 | 51 | 58 | 60 | 77 | 83 | 90 | 91))
        || lower.contains("schannel")
        || lower.contains("ssl")
        || lower.contains("tls")
        || lower.contains("handshake");
    let is_timeout_or_reset = matches!(exit_code, Some(6 | 7 | 16 | 18 | 28 | 52 | 55 | 56 | 92))
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection reset")
        || lower.contains("receiving data");

    let tries = attempts.max(1);
    if is_tls {
        if lang.is_en() {
            format!(
                "Secure TLS connection to GitHub CDN failed after {} attempts (possible ISP / DPI interference). Retry or download via 'GitHub Releases'. [{}]",
                tries, detail
            )
        } else {
            format!(
                "Сбой TLS-соединения с CDN GitHub после {} попыток (возможна фильтрация DPI / провайдера). Повторите попытку или скачайте пакет через «GitHub Releases». [{}]",
                tries, detail
            )
        }
    } else if is_timeout_or_reset {
        if lang.is_en() {
            format!(
                "Connection to GitHub timed out or was reset after {} attempts. Please retry or open 'GitHub Releases'. [{}]",
                tries, detail
            )
        } else {
            format!(
                "Соединение с GitHub прервано или истекло время ожидания (попыток: {}). Повторите попытку или откройте «GitHub Releases». [{}]",
                tries, detail
            )
        }
    } else if lang.is_en() {
        format!("GitHub request failed (attempts: {}): {}", tries, detail)
    } else {
        format!("Ошибка запроса к GitHub (попыток: {}): {}", tries, detail)
    }
}

fn run_curl_github_with_retries<F>(
    mode_flag: &str,
    max_redirs: &str,
    timeout_secs: &str,
    extra_args: &[&str],
    url: &str,
    lang: crate::themes::AppLanguage,
    mut before_attempt: F,
) -> Result<std::process::Output, String>
where
    F: FnMut(usize, usize),
{
    let curl = resolve_curl_exe();
    let total_attempts = 3usize;
    let mut modern_flags_supported = true;
    let mut last_stderr = String::new();
    let mut last_code: Option<i32> = None;
    let mut executed_attempts = 0usize;

    for attempt_idx in 0..total_attempts {
        if attempt_idx == 1 {
            std::thread::sleep(std::time::Duration::from_millis(400));
        } else if attempt_idx >= 2 {
            std::thread::sleep(std::time::Duration::from_millis(850));
        }

        before_attempt(attempt_idx + 1, total_attempts);
        executed_attempts = attempt_idx + 1;

        let profile = match (attempt_idx, modern_flags_supported) {
            (0 | 1, true) => CurlTlsProfile::ModernBestEffort,
            (0 | 1, false) => CurlTlsProfile::ModernLegacyNoFlag,
            (_, true) => CurlTlsProfile::Tls12Http11BestEffort,
            (_, false) => CurlTlsProfile::Tls12Http11LegacyNoFlag,
        };

        let mut args = build_curl_github_args(
            mode_flag,
            profile,
            max_redirs,
            timeout_secs,
            extra_args,
            url,
        );
        let mut cmd = Command::new(&curl);
        cmd.args(&args);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut output = cmd.output().map_err(|e| {
            if lang.is_en() {
                format!("Failed to execute curl.exe: {}", e)
            } else {
                format!("Не удалось запустить curl.exe: {}", e)
            }
        })?;

        // Fallback for older Windows 10 builds whose System32\curl.exe predates --ssl-revoke-best-effort / --tls-max
        if output.status.code() == Some(2) && modern_flags_supported {
            modern_flags_supported = false;
            before_attempt(attempt_idx + 1, total_attempts);
            let legacy_profile = if attempt_idx >= 2 {
                CurlTlsProfile::Tls12Http11LegacyNoFlag
            } else {
                CurlTlsProfile::ModernLegacyNoFlag
            };
            args = build_curl_github_args(
                mode_flag,
                legacy_profile,
                max_redirs,
                timeout_secs,
                extra_args,
                url,
            );
            let mut retry_cmd = Command::new(&curl);
            retry_cmd.args(&args);
            #[cfg(target_os = "windows")]
            retry_cmd.creation_flags(CREATE_NO_WINDOW);
            output = retry_cmd.output().map_err(|e| {
                if lang.is_en() {
                    format!("Failed to execute curl.exe: {}", e)
                } else {
                    format!("Не удалось запустить curl.exe: {}", e)
                }
            })?;
        }

        if output.status.success() {
            return Ok(output);
        }

        last_code = output.status.code();
        last_stderr = decode_powershell_output(&output.stderr).trim().to_string();

        // Do not waste retries on deterministic HTTP 403 (rate limit) or 404 responses
        if last_code == Some(22)
            && (last_stderr.contains(" 403")
                || last_stderr.contains(" 404")
                || last_stderr.ends_with("403")
                || last_stderr.ends_with("404"))
        {
            break;
        }
    }

    Err(format_curl_failure_lang(
        &last_stderr,
        last_code,
        executed_attempts,
        lang,
    ))
}

pub fn http_get_text_github_lang(
    url: &str,
    timeout_secs: &str,
    lang: crate::themes::AppLanguage,
) -> Result<String, String> {
    if !is_allowed_github_url(url) {
        return Err(if lang.is_en() {
            "URL failed GitHub allowlist verification.".to_string()
        } else {
            "URL не прошёл проверку белого списка GitHub.".to_string()
        });
    }
    let output = run_curl_github_with_retries(
        "-fsSL",
        "5",
        timeout_secs,
        &["-H", "Accept: application/vnd.github+json"],
        url,
        lang,
        |_, _| {},
    )?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn http_get_text_github(url: &str, timeout_secs: &str) -> Result<String, String> {
    http_get_text_github_lang(url, timeout_secs, crate::themes::AppLanguage::Ru)
}

pub fn http_download_file_github_with_progress_lang<F>(
    url: &str,
    dest_path: &Path,
    lang: crate::themes::AppLanguage,
    mut on_retry: F,
) -> Result<(), String>
where
    F: FnMut(usize, usize),
{
    if !is_allowed_github_url(url) {
        return Err(if lang.is_en() {
            "Download URL failed GitHub allowlist verification.".to_string()
        } else {
            "URL скачивания не прошёл проверку белого списка GitHub.".to_string()
        });
    }
    let dest_str = dest_path.to_str().ok_or_else(|| {
        if lang.is_en() {
            "Invalid temporary download file path.".to_string()
        } else {
            "Недопустимый временный путь скачивания".to_string()
        }
    })?;
    run_curl_github_with_retries(
        "-fsSL",
        "6",
        "180",
        &["-o", dest_str],
        url,
        lang,
        |attempt, total| {
            let _ = std::fs::remove_file(dest_path);
            if attempt > 1 {
                on_retry(attempt, total);
            }
        },
    )?;
    Ok(())
}

pub fn http_download_file_github(url: &str, dest_path: &Path) -> Result<(), String> {
    http_download_file_github_with_progress_lang(
        url,
        dest_path,
        crate::themes::AppLanguage::Ru,
        |_, _| {},
    )
}

pub(crate) fn parse_curl_redirect_metadata(raw_stdout: &str) -> Option<(u16, String)> {
    let lines: Vec<&str> = raw_stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return None;
    }
    let status = lines[lines.len() - 2].parse::<u16>().ok()?;
    let effective_url = lines[lines.len() - 1];
    if effective_url.is_empty() {
        return None;
    }
    Some((status, effective_url.to_string()))
}

pub fn resolve_latest_release_via_redirect_lang(
    current_version: &str,
    lang: crate::themes::AppLanguage,
) -> Result<UpdateInfo, String> {
    let url = format!("https://github.com/{}/releases/latest", GITHUB_REPO);
    let output = run_curl_github_with_retries(
        "-sSLI",
        "5",
        "12",
        &["-o", "NUL", "-w", "%{http_code}\n%{url_effective}"],
        &url,
        lang,
        |_, _| {},
    )
    .map_err(|err| {
        if lang.is_en() {
            format!(
                "GitHub API and Releases page are temporarily unreachable. {}",
                err
            )
        } else {
            format!(
                "GitHub API и страница релизов временно недоступны. {}",
                err
            )
        }
    })?;
    let stdout_str = decode_powershell_output(&output.stdout);
    let stderr_str = decode_powershell_output(&output.stderr).trim().to_string();
    let format_redirect_diag = |status_opt: Option<u16>, eff: &str| -> String {
        let status_txt = status_opt
            .map(|s| s.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let eff_txt = if eff.trim().is_empty() {
            "<empty>"
        } else {
            eff.trim()
        };
        let stderr_txt = if stderr_str.is_empty() {
            "<empty>"
        } else {
            stderr_str.as_str()
        };
        if lang.is_en() {
            format!(
                "GitHub Releases redirect check failed (HTTP {}, effective URL: {}, curl stderr: {}).",
                status_txt, eff_txt, stderr_txt
            )
        } else {
            format!(
                "Сбой проверки редиректа GitHub Releases (HTTP {}, итоговый URL: {}, stderr curl: {}).",
                status_txt, eff_txt, stderr_txt
            )
        }
    };

    let Some((http_status, effective)) = parse_curl_redirect_metadata(&stdout_str) else {
        return Err(format_redirect_diag(None, &stdout_str));
    };
    if !(200..300).contains(&http_status) || !is_allowed_github_url(&effective) {
        return Err(format_redirect_diag(Some(http_status), &effective));
    }
    let tag = effective
        .split("/releases/tag/")
        .nth(1)
        .and_then(|s| s.split(['?', '#']).next())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && parse_semver_tuple(s).is_some())
        .ok_or_else(|| format_redirect_diag(Some(http_status), &effective))?;
    let clean_ver = tag.trim_start_matches(['v', 'V']).to_string();
    let dl_base = format!(
        "https://github.com/{}/releases/download/{}",
        GITHUB_REPO, tag
    );
    let setup_url = Some(format!("{}/UltraGamingMode-Setup.exe", dl_base));
    let msi_url = Some(format!("{}/UltraGamingMode.msi", dl_base));
    let portable_url = Some(format!("{}/UltraGamingMode.exe", dl_base));
    let checksum_url = Some(format!("{}/SHA256SUMS.txt", dl_base));
    let fallback_notes = "- Подробности изменений доступны на странице релиза GitHub (API временно ограничен по лимиту).\n- Full release notes are available on the GitHub Release page (API temporarily rate-limited).".to_string();
    Ok(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: clean_ver.clone(),
        has_update: is_newer_version(&clean_ver, current_version),
        release_url: effective,
        published_at: None,
        release_notes: fallback_notes,
        installer_url: setup_url.clone(),
        installer_name: Some("UltraGamingMode-Setup.exe".to_string()),
        checksum_url,
        size_bytes: None,
        setup_url,
        setup_size_bytes: None,
        msi_url,
        msi_size_bytes: None,
        portable_url,
        portable_size_bytes: None,
    })
}

pub fn resolve_latest_release_via_redirect(current_version: &str) -> Result<UpdateInfo, String> {
    resolve_latest_release_via_redirect_lang(current_version, crate::themes::AppLanguage::Ru)
}

pub fn clean_win_path(p: &Path) -> PathBuf {
    let raw = p.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p.to_path_buf()
    }
}

pub(crate) fn norm_dir_key(p: &Path) -> String {
    clean_win_path(p)
        .to_string_lossy()
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase()
}

pub fn detect_install_kind_with(
    exe_path: &Path,
    nsis_reg_install_dir: Option<&str>,
    msi_installed: bool,
    program_files_dir: Option<&str>,
) -> InstallKind {
    let cleaned_exe = clean_win_path(exe_path);
    let Some(exe_dir) = cleaned_exe.parent() else {
        return InstallKind::Portable;
    };
    if exe_dir.join("Uninstall.exe").is_file() {
        return InstallKind::NsisSetup;
    }
    let exe_dir_key = norm_dir_key(exe_dir);
    if let Some(nsis_dir) = nsis_reg_install_dir {
        let trimmed = nsis_dir.trim().trim_matches('"');
        if !trimmed.is_empty() && norm_dir_key(Path::new(trimmed)) == exe_dir_key {
            return InstallKind::NsisSetup;
        }
    }
    if msi_installed {
        let pf = program_files_dir
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(r"C:\Program Files");
        let default_msi_dir = Path::new(pf).join("UltraGamingMode");
        if norm_dir_key(&default_msi_dir) == exe_dir_key {
            return InstallKind::WixMsi;
        }
    }
    InstallKind::Portable
}

pub fn detect_install_kind_for_exe(exe_path: &Path) -> InstallKind {
    #[cfg(target_os = "windows")]
    {
        let nsis_dir = win_hw::read_reg_string(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UltraGamingMode",
            "InstallLocation",
        );
        let msi_installed = win_hw::query_installed_msi_product_code().is_some();
        let pf = std::env::var("ProgramW6432")
            .ok()
            .or_else(|| std::env::var("ProgramFiles").ok());
        detect_install_kind_with(
            exe_path,
            nsis_dir.as_deref(),
            msi_installed,
            pf.as_deref(),
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        detect_install_kind_with(exe_path, None, false, None)
    }
}

pub fn select_update_target_for_kind_lang(
    info: &UpdateInfo,
    kind: InstallKind,
    lang: crate::themes::AppLanguage,
) -> Result<(String, String, String, Option<u64>), String> {
    let is_en = lang.is_en();
    let checksum_url = info.checksum_url.clone().ok_or_else(|| {
        if is_en {
            "Release is missing SHA256SUMS.txt — automatic installation aborted for integrity protection."
                .to_string()
        } else {
            "В релизе отсутствует SHA256SUMS.txt — автоматическая установка отменена для защиты целостности."
                .to_string()
        }
    })?;
    match kind {
        InstallKind::NsisSetup => {
            let url = info.setup_url.clone().ok_or_else(|| {
                if is_en {
                    "Release does not contain UltraGamingMode-Setup.exe.".to_string()
                } else {
                    "В релизе не найден пакет обновления UltraGamingMode-Setup.exe.".to_string()
                }
            })?;
            Ok((
                url,
                "UltraGamingMode-Setup.exe".to_string(),
                checksum_url,
                info.setup_size_bytes,
            ))
        }
        InstallKind::WixMsi => {
            let url = info.msi_url.clone().ok_or_else(|| {
                if is_en {
                    "Release does not contain UltraGamingMode.msi.".to_string()
                } else {
                    "В релизе не найден пакет обновления UltraGamingMode.msi.".to_string()
                }
            })?;
            Ok((
                url,
                "UltraGamingMode.msi".to_string(),
                checksum_url,
                info.msi_size_bytes,
            ))
        }
        InstallKind::Portable => {
            let url = info.portable_url.clone().ok_or_else(|| {
                if is_en {
                    "Release does not contain portable UltraGamingMode.exe.".to_string()
                } else {
                    "В релизе не найден портативный бинарник UltraGamingMode.exe.".to_string()
                }
            })?;
            Ok((
                url,
                "UltraGamingMode.exe".to_string(),
                checksum_url,
                info.portable_size_bytes,
            ))
        }
    }
}

pub fn select_update_target_for_kind(
    info: &UpdateInfo,
    kind: InstallKind,
) -> Result<(String, String, String, Option<u64>), String> {
    select_update_target_for_kind_lang(info, kind, crate::themes::AppLanguage::Ru)
}

pub fn cleanup_stale_update_artifacts() {
    if let Ok(exe) = std::env::current_exe() {
        let cleaned = clean_win_path(&exe);
        if let Some(fname) = cleaned.file_name().and_then(|n| n.to_str()) {
            let old_bak = cleaned.with_file_name(format!("{}.old", fname));
            if old_bak.exists() {
                let _ = std::fs::remove_file(&old_bak);
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
        let cutoff = std::time::Duration::from_secs(30 * 60);
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name
                .to_str()
                .map(|s| s.starts_with("ugm_update_"))
                .unwrap_or(false)
            {
                let is_stale = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map(|age| age > cutoff)
                    .unwrap_or(false);
                if is_stale {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
    }
}

pub(crate) fn update_applier_error_log_path(root: &Path) -> PathBuf {
    root.join("Backups").join("last_update_error.log")
}

pub fn take_last_update_applier_error(root: &Path) -> Option<String> {
    let log_path = update_applier_error_log_path(root);
    let bytes = std::fs::read(&log_path).ok()?;
    let _ = std::fs::remove_file(&log_path);
    let decoded = decode_powershell_output(&bytes);
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn build_update_applier_script() -> &'static str {
    concat!(
        "$ErrorActionPreference = 'Stop'\n",
        "$waitPid   = 0\n",
        "[void][int]::TryParse($env:UGM_UPD_PID, [ref]$waitPid)\n",
        "$mode      = $env:UGM_UPD_MODE\n",
        "$pkg       = $env:UGM_UPD_PKG\n",
        "$targetExe = $env:UGM_UPD_TARGET_EXE\n",
        "$stageDir  = $env:UGM_UPD_STAGE_DIR\n",
        "$noRelaunch = ($env:UGM_UPD_NO_RELAUNCH -eq '1')\n",
        "$targetDir = Split-Path -Parent $targetExe\n",
        "$errLog    = if ($env:UGM_UPD_ERR_LOG) { $env:UGM_UPD_ERR_LOG } else { Join-Path $env:TEMP 'ugm_apply_update_error.log' }\n",
        "$script:lastExitCode = ''\n",
        "\n",
        "function Write-UpdateErrorLog {\n",
        "    param(\n",
        "        [string]$Message,\n",
        "        [string]$Stack = '',\n",
        "        [string]$ExitCode = ''\n",
        "    )\n",
        "    try {\n",
        "        $ts = (Get-Date).ToString('o')\n",
        "        $parts = @(\"[$ts] mode=$mode $Message\")\n",
        "        if (-not [string]::IsNullOrWhiteSpace($ExitCode)) {\n",
        "            $parts += \"ExitCode=$ExitCode\"\n",
        "        }\n",
        "        if (-not [string]::IsNullOrWhiteSpace($Stack)) {\n",
        "            $parts += \"StackTrace: $Stack\"\n",
        "        }\n",
        "        $line = ($parts -join ' | ') + [Environment]::NewLine\n",
        "        $errDir = Split-Path -Parent $errLog\n",
        "        if (-not [string]::IsNullOrWhiteSpace($errDir) -and -not (Test-Path -LiteralPath $errDir)) {\n",
        "            [void](New-Item -ItemType Directory -Path $errDir -Force)\n",
        "        }\n",
        "        $utf8NoBom = New-Object System.Text.UTF8Encoding($false)\n",
        "        [System.IO.File]::AppendAllText($errLog, $line, $utf8NoBom)\n",
        "    } catch {\n",
        "        [Console]::Error.WriteLine(\"ugm_update_error_log_failed: $($_.Exception.Message)\")\n",
        "    }\n",
        "}\n",
        "\n",
        "if ($waitPid -gt 0) {\n",
        "    for ($i = 0; $i -lt 60; $i++) {\n",
        "        $proc = Get-Process -Id $waitPid -ErrorAction SilentlyContinue\n",
        "        if ($null -eq $proc) { break }\n",
        "        Start-Sleep -Milliseconds 250\n",
        "    }\n",
        "    Start-Sleep -Milliseconds 250\n",
        "}\n",
        "\n",
        "$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)\n",
        "\n",
        "try {\n",
        "    if ($mode -eq 'portable') {\n",
        "        $bak = \"$targetExe.old\"\n",
        "        if (Test-Path -LiteralPath $bak) {\n",
        "            Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue\n",
        "        }\n",
        "        if (Test-Path -LiteralPath $targetExe) {\n",
        "            Move-Item -LiteralPath $targetExe -Destination $bak -Force\n",
        "        }\n",
        "        try {\n",
        "            Copy-Item -LiteralPath $pkg -Destination $targetExe -Force\n",
        "            $srcLen = (Get-Item -LiteralPath $pkg).Length\n",
        "            $dstLen = (Get-Item -LiteralPath $targetExe).Length\n",
        "            if ($srcLen -le 0 -or $dstLen -ne $srcLen) {\n",
        "                throw \"Portable copy size mismatch (staged=$srcLen bytes, target=$dstLen bytes).\"\n",
        "            }\n",
        "            if (Test-Path -LiteralPath $bak) {\n",
        "                Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue\n",
        "            }\n",
        "        } catch {\n",
        "            if (Test-Path -LiteralPath $bak) {\n",
        "                Move-Item -LiteralPath $bak -Destination $targetExe -Force -ErrorAction SilentlyContinue\n",
        "            }\n",
        "            throw\n",
        "        }\n",
        "    } elseif ($mode -eq 'nsis') {\n",
        "        $argStr = \"/S /D=$targetDir\"\n",
        "        $proc = if ($isAdmin) {\n",
        "            Start-Process -FilePath $pkg -ArgumentList $argStr -Wait -PassThru\n",
        "        } else {\n",
        "            Start-Process -FilePath $pkg -ArgumentList $argStr -Verb RunAs -Wait -PassThru\n",
        "        }\n",
        "        if ($null -eq $proc -or $proc.ExitCode -ne 0) {\n",
        "            $code = if ($null -eq $proc) { 'null' } else { [string]$proc.ExitCode }\n",
        "            $script:lastExitCode = $code\n",
        "            throw \"NSIS installer failed with exit code $code.\"\n",
        "        }\n",
        "    } elseif ($mode -eq 'msi') {\n",
        "        $msiExe = Join-Path $env:SystemRoot 'System32\\msiexec.exe'\n",
        "        $proc = if ($isAdmin) {\n",
        "            Start-Process -FilePath $msiExe -ArgumentList @('/i', \"`\"$pkg`\"\", '/qn', 'REBOOT=ReallySuppress') -Wait -PassThru\n",
        "        } else {\n",
        "            Start-Process -FilePath $msiExe -ArgumentList @('/i', \"`\"$pkg`\"\", '/passive', 'REBOOT=ReallySuppress') -Verb RunAs -Wait -PassThru\n",
        "        }\n",
        "        if ($null -eq $proc -or ($proc.ExitCode -notin @(0, 1641, 3010))) {\n",
        "            $code = if ($null -eq $proc) { 'null' } else { [string]$proc.ExitCode }\n",
        "            $script:lastExitCode = $code\n",
        "            throw \"MSI installer failed with exit code $code.\"\n",
        "        }\n",
        "    } else {\n",
        "        throw \"Unknown update mode: $mode\"\n",
        "    }\n",
        "} catch {\n",
        "    Write-UpdateErrorLog -Message $_.Exception.Message -Stack $_.ScriptStackTrace -ExitCode $script:lastExitCode\n",
        "}\n",
        "\n",
        "if ((-not $noRelaunch) -and (Test-Path -LiteralPath $targetExe)) {\n",
        "    try {\n",
        "        [void](Start-Process -FilePath $targetExe -WorkingDirectory $targetDir)\n",
        "    } catch {\n",
        "        Write-UpdateErrorLog -Message \"Relaunch failed: $($_.Exception.Message)\" -Stack $_.ScriptStackTrace\n",
        "    }\n",
        "}\n",
        "\n",
        "if (-not [string]::IsNullOrWhiteSpace($pkg) -and (Test-Path -LiteralPath $pkg)) {\n",
        "    Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue\n",
        "}\n",
        "if (-not [string]::IsNullOrWhiteSpace($stageDir) -and (Test-Path -LiteralPath $stageDir)) {\n",
        "    Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue\n",
        "}\n"
    )
}

pub fn prepare_verified_update_sync_lang<F>(
    cached_info: Option<UpdateInfo>,
    lang: crate::themes::AppLanguage,
    mut on_progress: F,
) -> Result<PreparedUpdate, String>
where
    F: FnMut(&str),
{
    let is_en = lang.is_en();
    let raw_exe = std::env::current_exe().map_err(|e| {
        if is_en {
            format!("Failed to determine current executable path: {}", e)
        } else {
            format!("Не удалось определить путь текущего исполняемого файла: {}", e)
        }
    })?;
    let target_exe = clean_win_path(&raw_exe);
    let kind = detect_install_kind_for_exe(&target_exe);

    if kind == InstallKind::Portable {
        let Some(exe_dir) = target_exe.parent() else {
            return Err(if is_en {
                "Failed to determine application directory.".to_string()
            } else {
                "Не удалось определить каталог установки программы.".to_string()
            });
        };
        if !is_dir_writable(exe_dir) {
            return Err(if is_en {
                "Application folder is not writable. Move UltraGamingMode.exe to a writable folder or run as Administrator."
                    .to_string()
            } else {
                "Папка с программой недоступна для записи. Переместите UltraGamingMode.exe в доступную папку или запустите от имени администратора."
                    .to_string()
            });
        }
    }

    let info = match cached_info.filter(|c| c.has_update && c.checksum_url.is_some()) {
        Some(c) => c,
        None => {
            on_progress(if is_en {
                "Fetching release metadata…"
            } else {
                "Получение метаданных релиза…"
            });
            check_for_updates_sync_lang(lang)?
        }
    };

    if !info.has_update || !is_newer_version(&info.latest_version, APP_VERSION) {
        return Err(if is_en {
            format!("Already up to date (v{}) — no update needed.", APP_VERSION)
        } else {
            format!(
                "Установлена актуальная версия v{} — обновление не требуется.",
                APP_VERSION
            )
        });
    }

    let (asset_url, asset_name, checksum_url, expected_size) =
        select_update_target_for_kind_lang(&info, kind, lang)?;
    validate_release_update_urls_lang(&asset_url, &checksum_url, &asset_name, APP_VERSION, lang)?;

    on_progress(if is_en {
        "Downloading SHA-256 checksums…"
    } else {
        "Загрузка контрольных сумм SHA-256…"
    });
    let manifest_text = http_get_text_github_lang(&checksum_url, "20", lang)?;

    let safe_ver: String = info
        .latest_version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let stage_dir = std::env::temp_dir().join(format!(
        "ugm_update_{}_{}",
        if safe_ver.is_empty() { "next" } else { &safe_ver },
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&stage_dir);
    std::fs::create_dir_all(&stage_dir).map_err(|e| {
        if is_en {
            format!("Failed to create temporary update directory: {}", e)
        } else {
            format!("Не удалось создать временный каталог обновления: {}", e)
        }
    })?;

    let dl_label = match expected_size {
        Some(sz) if sz > 0 => {
            let mb = sz as f64 / (1024.0 * 1024.0);
            if is_en {
                format!("Downloading {} ({:.1} MB)…", asset_name, mb)
            } else {
                format!("Скачивание {} ({:.1} МБ)…", asset_name, mb)
            }
        }
        _ => {
            if is_en {
                format!("Downloading {}…", asset_name)
            } else {
                format!("Скачивание {}…", asset_name)
            }
        }
    };
    on_progress(&dl_label);

    let part_path = stage_dir.join(format!("{}.part", asset_name));
    let dl_res = http_download_file_github_with_progress_lang(
        &asset_url,
        &part_path,
        lang,
        |attempt, total| {
            let retry_msg = if is_en {
                format!(
                    "Retrying GitHub CDN download {} (attempt {}/{})…",
                    asset_name, attempt, total
                )
            } else {
                format!(
                    "Повтор загрузки {} с CDN GitHub (попытка {}/{})…",
                    asset_name, attempt, total
                )
            };
            on_progress(&retry_msg);
        },
    );
    if let Err(e) = dl_res {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(e);
    }

    on_progress(if is_en {
        "Verifying SHA-256 checksum…"
    } else {
        "Проверка контрольной суммы SHA-256…"
    });
    let part_meta = match std::fs::metadata(&part_path) {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(if is_en {
                format!("Failed to read downloaded update package: {}", e)
            } else {
                format!("Не удалось прочитать скачанный пакет обновления: {}", e)
            });
        }
    };
    let file_len = part_meta.len();
    if file_len < 512 * 1024 {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(if is_en {
            "Downloaded update file is corrupt or incomplete (size too small).".to_string()
        } else {
            "Скачанный файл обновления повреждён или неполный (слишком малый размер).".to_string()
        });
    }
    if let Some(exp_sz) = expected_size {
        if exp_sz > 0 && file_len != exp_sz {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(if is_en {
                format!(
                    "Downloaded file size ({} bytes) does not match expected size ({} bytes).",
                    file_len, exp_sz
                )
            } else {
                format!(
                    "Размер скачанного файла ({} байт) не совпадает с ожидаемым ({} байт).",
                    file_len, exp_sz
                )
            });
        }
    }

    let expected_hash = match find_expected_sha256_in_manifest(&manifest_text, &asset_name, lang) {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(e);
        }
    };

    let (actual_hash, hashed_len, magic) = match sha256_file_hex_and_magic(&part_path) {
        Ok(res) => res,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(if is_en {
                format!("Failed to read downloaded update package: {}", e)
            } else {
                format!("Не удалось прочитать скачанный пакет обновления: {}", e)
            });
        }
    };
    if hashed_len < 512 * 1024 || (expected_size.unwrap_or(0) > 0 && hashed_len != expected_size.unwrap_or(0)) {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(if is_en {
            "Downloaded update file size changed during verification.".to_string()
        } else {
            "Размер скачанного файла изменился во время проверки.".to_string()
        });
    }

    let valid_magic = if asset_name.to_ascii_lowercase().ends_with(".msi") {
        magic == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
    } else {
        magic[..2] == *b"MZ"
    };
    if !valid_magic {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(if is_en {
            "Downloaded package failed executable magic header verification.".to_string()
        } else {
            "Скачанный пакет не прошёл проверку сигнатуры исполняемого файла.".to_string()
        });
    }

    if let Err(e) = check_sha256_digest_match(&expected_hash, &actual_hash, &asset_name, lang) {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(e);
    }

    let package_path = stage_dir.join(&asset_name);
    if let Err(e) = std::fs::rename(&part_path, &package_path) {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(if is_en {
            format!("Failed to stage verified update package: {}", e)
        } else {
            format!("Не удалось подготовить проверенный пакет обновления: {}", e)
        });
    }

    Ok(PreparedUpdate {
        latest_version: info.latest_version,
        kind,
        stage_dir,
        package_path,
        target_exe,
    })
}

pub fn prepare_verified_update_sync<F>(
    cached_info: Option<UpdateInfo>,
    on_progress: F,
) -> Result<PreparedUpdate, String>
where
    F: FnMut(&str),
{
    prepare_verified_update_sync_lang(cached_info, crate::themes::AppLanguage::Ru, on_progress)
}

pub fn spawn_detached_update_applier_lang(
    prepared: &PreparedUpdate,
    lang: crate::themes::AppLanguage,
) -> Result<(), String> {
    let script_path = prepared.stage_dir.join("apply_update.ps1");
    std::fs::write(&script_path, build_update_applier_script().as_bytes()).map_err(|e| {
        if lang.is_en() {
            format!("Failed to write update applier script: {}", e)
        } else {
            format!("Не удалось записать сценарий применения обновления: {}", e)
        }
    })?;

    let mode_str = match prepared.kind {
        InstallKind::Portable => "portable",
        InstallKind::NsisSetup => "nsis",
        InstallKind::WixMsi => "msi",
    };

    let root = get_workspace_root();
    let _ = std::fs::create_dir_all(root.join("Backups"));
    let err_log = update_applier_error_log_path(&root);
    let _ = std::fs::remove_file(&err_log);

    let ps_exe = resolve_powershell_exe();
    let mut cmd = Command::new(&ps_exe);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&script_path)
    .env("UGM_UPD_PID", std::process::id().to_string())
    .env("UGM_UPD_MODE", mode_str)
    .env("UGM_UPD_PKG", &prepared.package_path)
    .env("UGM_UPD_TARGET_EXE", &prepared.target_exe)
    .env("UGM_UPD_STAGE_DIR", &prepared.stage_dir)
    .env("UGM_UPD_ERR_LOG", &err_log);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    cmd.spawn().map_err(|e| {
        if lang.is_en() {
            format!("Failed to launch background update applier: {}", e)
        } else {
            format!("Не удалось запустить фоновый процесс обновления: {}", e)
        }
    })?;
    Ok(())
}

pub fn spawn_detached_update_applier(prepared: &PreparedUpdate) -> Result<(), String> {
    spawn_detached_update_applier_lang(prepared, crate::themes::AppLanguage::Ru)
}

pub fn check_for_updates_sync_lang(lang: crate::themes::AppLanguage) -> Result<UpdateInfo, String> {
    let api_url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        GITHUB_REPO
    );
    match http_get_text_github_lang(&api_url, "10", lang)
        .and_then(|body| parse_github_release_json_lang(&body, APP_VERSION, lang))
    {
        Ok(info) => Ok(info),
        Err(api_err) => resolve_latest_release_via_redirect_lang(APP_VERSION, lang)
            .map_err(|redir_err| format!("{redir_err} (API: {api_err})")),
    }
}

pub fn check_for_updates_sync() -> Result<UpdateInfo, String> {
    check_for_updates_sync_lang(crate::themes::AppLanguage::Ru)
}

pub fn open_release_url_sync_lang(url: &str, lang: crate::themes::AppLanguage) -> Result<(), String> {
    let trimmed = url.trim().to_string();
    if !is_allowed_github_url(&trimmed) {
        return Err(match lang {
            crate::themes::AppLanguage::En => {
                "Only official GitHub URLs for this repository are permitted.".to_string()
            }
            crate::themes::AppLanguage::Ru => {
                "Открытие разрешено только для официальных URL GitHub этого репозитория."
                    .to_string()
            }
        });
    }
    let explorer = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");
    Command::new(&explorer)
        .arg(&trimmed)
        .spawn()
        .map_err(|e| match lang {
            crate::themes::AppLanguage::En => format!("Failed to launch browser: {}", e),
            crate::themes::AppLanguage::Ru => format!("Не удалось открыть браузер: {}", e),
        })?;
    Ok(())
}

pub fn open_release_url_sync(url: &str) -> Result<(), String> {
    open_release_url_sync_lang(url, crate::themes::AppLanguage::Ru)
}

#[cfg(test)]
mod tests {
    use super::{sha256_file_hex_and_magic, sha256_hex};

    #[test]
    fn streaming_sha256_matches_in_memory_and_fips_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut payload = Vec::with_capacity(140 * 1024);
        payload.extend_from_slice(b"MZtest12");
        for i in 8..(140 * 1024) {
            payload.push((i % 251) as u8);
        }
        let tmp = std::env::temp_dir().join(format!(
            "ugm_sha256_stream_{}_{:?}.bin",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&tmp, &payload).expect("write temp payload");
        let (digest, len, magic) = sha256_file_hex_and_magic(&tmp).expect("stream hash");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(len, payload.len() as u64);
        assert_eq!(&magic, b"MZtest12");
        assert_eq!(digest, sha256_hex(&payload));
    }

    #[test]
    fn update_applier_script_has_diagnostics_exit_checks_and_no_empty_catches() {
        let script = super::build_update_applier_script();
        assert!(!script.contains("catch {}"));
        // Reject any empty catch { } regardless of inner whitespace/newlines.
        let compact: String = script.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(!compact.contains("catch{}"), "empty catch block found in applier script");

        assert!(script.contains("$errLog"));
        assert!(script.contains("$env:UGM_UPD_ERR_LOG"));
        assert!(script.contains("ugm_apply_update_error.log"));
        assert!(script.contains("ScriptStackTrace"));
        assert!(script.contains("UTF8Encoding($false)"));

        assert!(script.contains("$null -eq $proc -or $proc.ExitCode -ne 0"));
        assert!(script.contains("$null -eq $proc -or ($proc.ExitCode -notin @(0, 1641, 3010))"));
        assert!(script.contains("$dstLen -ne $srcLen"));

        for forbidden in ["-k", "--insecure", "--ssl-no-revoke"] {
            assert!(!script.contains(forbidden));
        }
        for profile in [
            super::CurlTlsProfile::ModernBestEffort,
            super::CurlTlsProfile::ModernLegacyNoFlag,
            super::CurlTlsProfile::Tls12Http11BestEffort,
            super::CurlTlsProfile::Tls12Http11LegacyNoFlag,
        ] {
            let args = super::build_curl_github_args(
                "-sSLI",
                profile,
                "5",
                "12",
                &["-o", "NUL", "-w", "%{http_code}\\n%{url_effective}"],
                "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest",
            );
            for forbidden in ["-k", "--insecure", "--ssl-no-revoke"] {
                assert!(!args.iter().any(|a| a == forbidden));
            }
        }
    }

    #[test]
    fn take_last_update_applier_error_reads_once_and_deletes() {
        let dir = std::env::temp_dir().join(format!(
            "ugm_upd_err_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let backups = dir.join("Backups");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&backups).unwrap();

        assert_eq!(super::take_last_update_applier_error(&dir), None);

        let log_path = super::update_applier_error_log_path(&dir);
        std::fs::write(&log_path, "   \r\n\t  ").unwrap();
        assert_eq!(super::take_last_update_applier_error(&dir), None);
        assert!(!log_path.exists());

        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(b"[2026-12-31T12:00:00Z] mode=msi ExitCode=1603\r\n");
        std::fs::write(&log_path, with_bom).unwrap();
        let taken = super::take_last_update_applier_error(&dir);
        assert_eq!(
            taken.as_deref(),
            Some("[2026-12-31T12:00:00Z] mode=msi ExitCode=1603")
        );
        assert!(!log_path.exists());
        assert_eq!(super::take_last_update_applier_error(&dir), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_curl_redirect_metadata_handles_status_and_effective_url() {
        assert_eq!(
            super::parse_curl_redirect_metadata(
                "200\nhttps://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/tag/v5.2.0\n"
            ),
            Some((
                200,
                "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/tag/v5.2.0"
                    .to_string()
            ))
        );
        assert_eq!(
            super::parse_curl_redirect_metadata(
                "404\r\nhttps://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest\r\n"
            ),
            Some((
                404,
                "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest"
                    .to_string()
            ))
        );
        assert_eq!(super::parse_curl_redirect_metadata("https://github.com/only-url"), None);
        assert_eq!(super::parse_curl_redirect_metadata("abc\nhttps://github.com/bad-status"), None);
        assert_eq!(super::parse_curl_redirect_metadata(""), None);
    }
}
