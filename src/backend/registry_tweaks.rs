//! Транзакционный движок расширенных игровых твиков реестра (`ExtendedRegistryConfig`
//! в `active_state.json`): снимок исходных значений, пакетное применение 14 групп
//! оптимизаций (IFEO для 15 игр, ETW, VBS с защитой античитов, AMD/NVIDIA, PCI IRQ,
//! USB HID, AFD/NDIS, Flip Model/VRR, MMCSS Audio) и точный откат с зачисткой пустых веток IFEO.

use crate::backend::types::service_names_match;

#[cfg(target_os = "windows")]
use crate::backend::config::resolve_system32_binary;
#[cfg(target_os = "windows")]
use crate::backend::types::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use crate::backend::win_hw::is_service_registered;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

pub const GAME_IFEO_EXECUTABLES: &[&str] = &[
    "cs2.exe",
    "project8.exe",
    "AtomicHeart-Win64-Shipping.exe",
    "osu!.exe",
    "Cult Of The Lamb.exe",
    "TS4_x64.exe",
    "hl2.exe",
    "dota2.exe",
    "r5apex.exe",
    "Valorant-Win64-Shipping.exe",
    "FortniteClient-Win64-Shipping.exe",
    "RustClient.exe",
    "GTA5.exe",
    "Cyberpunk2077.exe",
    "eldenring.exe",
];

pub const ETW_TELEMETRY_AUTOLOGGERS: &[&str] = &[
    "AutoLogger-Diagtrack-Listener",
    "Diagtrack-Listener",
    "DiagLog",
    "SQMLogger",
    "WiFiSession",
    "RadioMgr",
];

const DISPLAY_CLASS_SUBKEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
const STORAGE_CLASS_GUIDS: &[&str] = &[
    "{4d36e97b-e325-11ce-bfc1-08002be10318}",
    "{4d36e96a-e325-11ce-bfc1-08002be10318}",
];
const USB_GAMING_SERVICES: &[&str] = &["HidUsb", "USBHUB3", "usbhub", "usbccgp"];
const VBS_ANTICHEAT_SERVICES: &[&str] = &["vgk", "vgc", "FACEIT", "FACEITService"];

/// Элемент массива `ExtendedRegistryConfig` в `active_state.json`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct RegistrySnapshotEntry {
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "KeyExisted", default)]
    pub key_existed: bool,
    #[serde(rename = "Exists", default)]
    pub exists: bool,
    #[serde(rename = "Value", default)]
    pub value: serde_json::Value,
    #[serde(rename = "Kind", default)]
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValueData {
    DWord(u32),
    QWord(u64),
    String(String),
    ExpandString(String),
    Binary(Vec<u8>),
    Delete,
}

impl RegValueData {
    pub fn kind_name(&self) -> &'static str {
        match self {
            RegValueData::DWord(_) | RegValueData::Delete => "DWord",
            RegValueData::QWord(_) => "QWord",
            RegValueData::String(_) => "String",
            RegValueData::ExpandString(_) => "ExpandString",
            RegValueData::Binary(_) => "Binary",
        }
    }

    pub fn to_json_value(&self) -> serde_json::Value {
        match self {
            RegValueData::DWord(v) => serde_json::Value::Number((*v).into()),
            RegValueData::QWord(v) => serde_json::Value::Number((*v).into()),
            RegValueData::String(s) | RegValueData::ExpandString(s) => {
                serde_json::Value::String(s.clone())
            }
            RegValueData::Binary(b) => serde_json::Value::Array(
                b.iter()
                    .map(|byte| serde_json::Value::Number((*byte).into()))
                    .collect(),
            ),
            RegValueData::Delete => serde_json::Value::Null,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryTarget {
    pub path: String,
    pub name: String,
    pub data: RegValueData,
    pub group: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuVendorKind {
    Amd,
    Nvidia,
    Intel,
    Unknown,
}

impl GpuVendorKind {
    pub fn from_label(label: &str) -> Self {
        let lower = label.trim().to_ascii_lowercase();
        if lower.contains("amd") || lower.contains("radeon") {
            GpuVendorKind::Amd
        } else if lower.contains("nvidia") || lower.contains("geforce") {
            GpuVendorKind::Nvidia
        } else if lower.contains("intel") {
            GpuVendorKind::Intel
        } else {
            GpuVendorKind::Unknown
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ExtendedTargetsContext {
    pub gpu_vendor: Option<GpuVendorKind>,
    pub low_ram_profile: bool,
    pub vbs_required_by_anticheat: bool,
    pub amd_class_paths: Vec<(String, bool)>,
    pub nvidia_class_paths: Vec<String>,
    pub existing_etw_loggers: Vec<String>,
    pub irq_demote_paths: Vec<String>,
    pub usb_power_targets: Vec<(String, bool, bool)>,
}

/// Разбор пути вида `"HKLM:\\subkey"` -> `Some((true, "subkey"))`, `"HKCU:\\subkey"` -> `Some((false, "subkey"))`.
pub fn split_registry_hive_path(path: &str) -> Option<(bool, &str)> {
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 7 || trimmed.contains("..") {
        return None;
    }
    let is_hklm = if bytes[..6].eq_ignore_ascii_case(b"HKLM:\\") {
        true
    } else if bytes[..6].eq_ignore_ascii_case(b"HKCU:\\") {
        false
    } else {
        return None;
    };
    let rest = trimmed[6..].trim_start_matches('\\');
    if rest.is_empty() {
        return None;
    }
    Some((is_hklm, rest))
}

/// Конвертация значения из `active_state.json` (включая знаковые Int32/Int64 из PowerShell) в `RegValueData`.
pub fn json_to_reg_value_data(val: &serde_json::Value, kind: &str) -> Option<RegValueData> {
    if val.is_null() {
        return None;
    }
    match kind.trim().to_ascii_lowercase().as_str() {
        "dword" => {
            if let Some(u) = val.as_u64() {
                u32::try_from(u).ok().map(RegValueData::DWord)
            } else if let Some(i) = val.as_i64() {
                i32::try_from(i).ok().map(|s| RegValueData::DWord(s as u32))
            } else {
                None
            }
        }
        "qword" => {
            if let Some(u) = val.as_u64() {
                Some(RegValueData::QWord(u))
            } else {
                val.as_i64().map(|i| RegValueData::QWord(i as u64))
            }
        }
        "binary" => {
            let arr = val.as_array()?;
            let mut bytes = Vec::with_capacity(arr.len());
            for item in arr {
                let n = item.as_u64()?;
                let b = u8::try_from(n).ok()?;
                bytes.push(b);
            }
            Some(RegValueData::Binary(bytes))
        }
        "expandstring" => {
            let s = match val {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            Some(RegValueData::ExpandString(s))
        }
        _ => {
            let s = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            Some(RegValueData::String(s))
        }
    }
}

/// Чистый конструктор всех 14 групп `Get-ExtendedGamingTargets` (`Core/SystemOptimizer.ps1`, строки 3339-3486).
pub fn build_extended_gaming_targets(ctx: &ExtendedTargetsContext) -> Vec<RegistryTarget> {
    fn push_dword(
        out: &mut Vec<RegistryTarget>,
        path: &str,
        name: &str,
        v: u32,
        group: &'static str,
    ) {
        out.push(RegistryTarget {
            path: path.to_string(),
            name: name.to_string(),
            data: RegValueData::DWord(v),
            group,
        });
    }
    fn push_str(
        out: &mut Vec<RegistryTarget>,
        path: &str,
        name: &str,
        v: &str,
        group: &'static str,
    ) {
        out.push(RegistryTarget {
            path: path.to_string(),
            name: name.to_string(),
            data: RegValueData::String(v.to_string()),
            group,
        });
    }
    let mut out: Vec<RegistryTarget> = Vec::with_capacity(96);

    // 1. Windows Automatic Maintenance lockout
    push_dword(
        &mut out,
        r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance",
        "MaintenanceDisabled",
        1,
        "Maintenance",
    );

    // 2. ETW telemetry AutoLogger ring buffers
    for logger in &ctx.existing_etw_loggers {
        let lp = format!(r"HKLM:\SYSTEM\CurrentControlSet\Control\WMI\Autologger\{logger}");
        push_dword(&mut out, &lp, "Start", 0, "ETW");
    }

    // 4. VBS / HVCI off when not required by protected kernel anti-cheat
    if !ctx.vbs_required_by_anticheat {
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard",
            "EnableVirtualizationBasedSecurity",
            0,
            "VBS",
        );
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
            "Enabled",
            0,
            "VBS",
        );
    }

    // 5. Ring-0 game process boost via IFEO PerfOptions (15 games)
    for exe in GAME_IFEO_EXECUTABLES {
        let pp = format!(
            r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{exe}\PerfOptions"
        );
        push_dword(&mut out, &pp, "CpuPriorityClass", 3, "IFEO");
        push_dword(&mut out, &pp, "IoPriority", 3, "IFEO");
        push_dword(&mut out, &pp, "PagePriority", 5, "IFEO");
    }

    // 6. AMD RDNA/Polaris driver tweaks
    if ctx.gpu_vendor == Some(GpuVendorKind::Amd) {
        for (kp, umd_exists) in &ctx.amd_class_paths {
            push_dword(&mut out, kp, "EnableAspmL0s", 0, "AMD");
            push_dword(&mut out, kp, "EnableAspmL1", 0, "AMD");
            push_dword(&mut out, kp, "StutterMode", 0, "AMD");
            push_dword(&mut out, kp, "PP_SclkDeepSleepDisable", 1, "AMD");
            if *umd_exists {
                out.push(RegistryTarget {
                    path: format!(r"{kp}\UMD"),
                    name: "ShaderCache".to_string(),
                    data: RegValueData::Binary(vec![0x32, 0x00]),
                    group: "AMD",
                });
            }
        }
    }

    // 6b. NVIDIA GeForce telemetry suppression & per-core DPC distribution
    if ctx.gpu_vendor == Some(GpuVendorKind::Nvidia) {
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Services\nvlddmkm\Global\Startup",
            "SendTelemetryData",
            0,
            "NVIDIA",
        );
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Services\nvlddmkm",
            "RmGpsPsEnablePerCpuCoreDpc",
            1,
            "NVIDIA",
        );
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Services\nvlddmkm\NVAPI",
            "RmGpsPsEnablePerCpuCoreDpc",
            1,
            "NVIDIA",
        );
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Services\nvlddmkm\Global\NVTweak",
            "RmGpsPsEnablePerCpuCoreDpc",
            1,
            "NVIDIA",
        );
        for kp in &ctx.nvidia_class_paths {
            push_dword(&mut out, kp, "RmGpsPsEnablePerCpuCoreDpc", 1, "NVIDIA");
            push_dword(&mut out, kp, "PowerMizerEnable", 1, "NVIDIA");
            push_dword(&mut out, kp, "PowerMizerLevel", 1, "NVIDIA");
            push_dword(&mut out, kp, "PowerMizerLevelAC", 1, "NVIDIA");
            push_dword(&mut out, kp, "PerfLevelSrc", 0x2222, "NVIDIA");
        }
    }

    // 7 & 8. PCI storage IRQ de-contention + USB HID idle-suspend suppression
    for irq_path in &ctx.irq_demote_paths {
        push_dword(&mut out, irq_path, "DevicePriority", 2, "IRQ");
    }
    for (usb_dev_params, disable_epm, disable_idle_irp) in &ctx.usb_power_targets {
        if *disable_epm {
            push_dword(&mut out, usb_dev_params, "EnhancedPowerManagementEnabled", 0, "USB");
        }
        if *disable_idle_irp {
            push_dword(&mut out, usb_dev_params, "AllowIdleIrpInD3", 0, "USB");
        }
    }

    // 9. Winsock AFD Fast-Path & NDIS RSS CPU scaling
    let afd = r"HKLM:\SYSTEM\CurrentControlSet\Services\AFD\Parameters";
    push_dword(&mut out, afd, "FastSendDatagramThreshold", 65536, "Network");
    push_dword(&mut out, afd, "FastCopyReceiveThreshold", 65536, "Network");
    push_dword(&mut out, afd, "DefaultSendWindow", 65536, "Network");
    push_dword(&mut out, afd, "DefaultReceiveWindow", 65536, "Network");
    push_dword(
        &mut out,
        r"HKLM:\SYSTEM\CurrentControlSet\Services\NDIS\Parameters",
        "MaxNumRssCpus",
        4,
        "Network",
    );

    // 10. Kernel Power Energy Estimation Telemetry, Fast Startup & Svchost Consolidation
    let tagged = r"HKLM:\SYSTEM\CurrentControlSet\Control\Power\EnergyEstimation\TaggedEnergy";
    push_dword(&mut out, tagged, "DisableTaggedEnergyLogging", 1, "Kernel");
    push_dword(&mut out, tagged, "TelemetryMaxApplication", 0, "Kernel");
    push_dword(&mut out, tagged, "TelemetryMaxTagPerApplication", 0, "Kernel");
    push_dword(
        &mut out,
        r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
        0,
        "Kernel",
    );
    push_dword(
        &mut out,
        r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager",
        "CoalescingTimerInterval",
        0,
        "Kernel",
    );
    if !ctx.low_ram_profile {
        push_dword(
            &mut out,
            r"HKLM:\SYSTEM\CurrentControlSet\Control",
            "SvcHostSplitThresholdInKB",
            67_108_864,
            "Svchost",
        );
    }

    // 11. DirectX Flip Model, Windowed Optimizations & Desktop/Mouse Input
    push_dword(
        &mut out,
        r"HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
        "PlatformSupportMiracast",
        0,
        "Graphics",
    );
    push_str(&mut out, r"HKCU:\Control Panel\Desktop", "MenuShowDelay", "0", "Desktop");
    push_dword(
        &mut out,
        r"HKCU:\Control Panel\Desktop",
        "LowLevelHooksTimeout",
        5000,
        "Desktop",
    );
    push_str(&mut out, r"HKCU:\Control Panel\Mouse", "MouseHoverTime", "10", "Input");
    push_str(
        &mut out,
        r"HKCU:\Software\Microsoft\DirectX\UserGpuPreferences",
        "DirectXUserGlobalSettings",
        "SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;",
        "Graphics",
    );
    // Game Bar GPU overlay hooks & DWM transparency/Mica/Acrylic suppression
    let game_bar = r"HKCU:\SOFTWARE\Microsoft\GameBar";
    push_dword(&mut out, game_bar, "UseNexusForGameBarEnabled", 0, "Graphics");
    push_dword(&mut out, game_bar, "ShowStartupPanel", 0, "Graphics");
    push_dword(&mut out, game_bar, "AllowAutoGameMode", 1, "Graphics");
    push_dword(&mut out, game_bar, "AutoGameModeEnabled", 1, "Graphics");
    push_dword(
        &mut out,
        r"HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
        0,
        "Graphics",
    );

    // 12. Storage Sense & Reserve Manager I/O Prevention
    push_dword(
        &mut out,
        r"HKCU:\Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy",
        "01",
        0,
        "Storage",
    );
    push_dword(
        &mut out,
        r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\ReserveManager",
        "ShippedWithReserves",
        0,
        "Storage",
    );

    // 13. MMCSS Audio Low-Latency Task Alignment
    let mmcss_audio =
        r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Audio";
    push_str(&mut out, mmcss_audio, "Background Only", "False", "MMCSS");
    push_dword(&mut out, mmcss_audio, "Clock Rate", 10000, "MMCSS");
    push_dword(&mut out, mmcss_audio, "Priority", 6, "MMCSS");
    push_str(&mut out, mmcss_audio, "Scheduling Category", "Medium", "MMCSS");
    push_str(&mut out, mmcss_audio, "SFIO Priority", "High", "MMCSS");

    // 14. DirectX Kernel Preemption, Instant Shell Startup & Hotkey Interception Suppression
    push_dword(
        &mut out,
        r"HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers\Scheduler",
        "EnablePreemption",
        1,
        "Graphics",
    );
    push_dword(
        &mut out,
        r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
        "StartupDelayInMSec",
        0,
        "Desktop",
    );
    push_str(
        &mut out,
        r"HKCU:\Control Panel\Accessibility\StickyKeys",
        "Flags",
        "506",
        "Input",
    );
    push_str(
        &mut out,
        r"HKCU:\Control Panel\Accessibility\ToggleKeys",
        "Flags",
        "58",
        "Input",
    );
    push_str(
        &mut out,
        r"HKCU:\Control Panel\Accessibility\Keyboard Response",
        "Flags",
        "122",
        "Input",
    );

    out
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
    pub const REG_BINARY: u32 = 3;
    pub const REG_DWORD: u32 = 4;
    pub const REG_QWORD: u32 = 11;
    pub const ERROR_MORE_DATA: i32 = 234;
    pub const HWND_BROADCAST: usize = 0xFFFF;
    pub const WM_SETTINGCHANGE: u32 = 0x001A;
    pub const SMTO_ABORTIFHUNG: u32 = 0x0002;

    pub fn to_wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn hive_handle(is_hklm: bool) -> usize {
        if is_hklm {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        }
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
        pub fn RegQueryInfoKeyW(
            hKey: usize,
            lpClass: *mut u16,
            lpcchClass: *mut u32,
            lpReserved: *const u32,
            lpcSubKeys: *mut u32,
            lpcbMaxSubKeyLen: *mut u32,
            lpcbMaxClassLen: *mut u32,
            lpcValues: *mut u32,
            lpcbMaxValueNameLen: *mut u32,
            lpcbMaxValueLen: *mut u32,
            lpcbSecurityDescriptor: *mut u32,
            lpftLastWriteTime: *mut std::ffi::c_void,
        ) -> i32;
        pub fn RegDeleteKeyExW(
            hKey: usize,
            lpSubKey: *const u16,
            samDesired: u32,
            Reserved: u32,
        ) -> i32;
        pub fn RegCloseKey(hKey: usize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetModuleHandleA(lpModuleName: *const u8) -> *mut std::ffi::c_void;
        pub fn GetProcAddress(
            hModule: *mut std::ffi::c_void,
            lpProcName: *const u8,
        ) -> *mut std::ffi::c_void;
    }
}

#[cfg(any(target_os = "windows", test))]
fn is_personalize_subkey(subkey: &str) -> bool {
    subkey
        .trim_end_matches('\\')
        .rsplit('\\')
        .next()
        .map(|last| last.eq_ignore_ascii_case("Personalize"))
        .unwrap_or(false)
}

/// Неблокирующее широковещательное уведомление `WM_SETTINGCHANGE` ("ImmersiveColorSet")
/// для мгновенного применения прозрачности DWM/Mica/Acrylic в текущей пользовательской сессии.
#[cfg(target_os = "windows")]
pub fn broadcast_immersive_color_change_nonblocking(is_system: bool) {
    if is_system {
        return;
    }
    let h_user32 = unsafe { win32::GetModuleHandleA(b"user32.dll\0".as_ptr()) };
    if h_user32.is_null() {
        return;
    }
    let proc = unsafe { win32::GetProcAddress(h_user32, b"SendMessageTimeoutW\0".as_ptr()) };
    if proc.is_null() {
        return;
    }
    type SendMessageTimeoutWFn = unsafe extern "system" fn(
        usize,
        u32,
        usize,
        isize,
        u32,
        u32,
        *mut usize,
    ) -> isize;
    let send_msg: SendMessageTimeoutWFn = unsafe { std::mem::transmute(proc) };
    let param = win32::to_wide("ImmersiveColorSet");
    let mut result: usize = 0;
    unsafe {
        let _ = send_msg(
            win32::HWND_BROADCAST,
            win32::WM_SETTINGCHANGE,
            0,
            param.as_ptr() as isize,
            win32::SMTO_ABORTIFHUNG,
            80,
            &mut result,
        );
    }
}

#[cfg(target_os = "windows")]
fn open_key(is_hklm: bool, subkey: &str, access: u32) -> Option<usize> {
    let w = win32::to_wide(subkey);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            win32::hive_handle(is_hklm),
            w.as_ptr(),
            0,
            access | win32::KEY_WOW64_64KEY,
            &mut h,
        )
    };
    if rc == 0 {
        Some(h)
    } else {
        None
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
        if rc != 0 {
            break;
        }
        let slice_len = (len as usize).min(buf.len());
        out.push(String::from_utf16_lossy(&buf[..slice_len]));
        idx += 1;
    }
    out
}

#[cfg(target_os = "windows")]
fn read_typed_reg_value(hkey: usize, name: &str) -> Option<(String, serde_json::Value)> {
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
    if rc != 0 {
        return None;
    }
    let mut buf = vec![0u8; size.max(1) as usize];
    let mut actual = size;
    let rc = unsafe {
        win32::RegQueryValueExW(
            hkey,
            w.as_ptr(),
            std::ptr::null(),
            &mut rtype,
            buf.as_mut_ptr(),
            &mut actual,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(actual as usize);
    match rtype {
        win32::REG_DWORD if buf.len() >= 4 => {
            let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            Some(("DWord".to_string(), serde_json::Value::Number(v.into())))
        }
        win32::REG_QWORD if buf.len() >= 8 => {
            let v = u64::from_le_bytes([
                buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
            ]);
            Some(("QWord".to_string(), serde_json::Value::Number(v.into())))
        }
        win32::REG_SZ | win32::REG_EXPAND_SZ => {
            let units: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let s = String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string();
            let kind = if rtype == win32::REG_EXPAND_SZ {
                "ExpandString"
            } else {
                "String"
            };
            Some((kind.to_string(), serde_json::Value::String(s)))
        }
        win32::REG_BINARY => {
            let arr = buf
                .into_iter()
                .map(|b| serde_json::Value::Number(b.into()))
                .collect();
            Some(("Binary".to_string(), serde_json::Value::Array(arr)))
        }
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn write_typed_reg_value(is_hklm: bool, subkey: &str, name: &str, data: &RegValueData) -> bool {
    if matches!(data, RegValueData::Delete) {
        if let Some(h) = open_key(is_hklm, subkey, win32::KEY_SET_VALUE) {
            let wn = win32::to_wide(name);
            unsafe {
                win32::RegDeleteValueW(h, wn.as_ptr());
                win32::RegCloseKey(h);
            }
        }
        return true;
    }
    let ws = win32::to_wide(subkey);
    let wn = win32::to_wide(name);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            win32::hive_handle(is_hklm),
            ws.as_ptr(),
            0,
            std::ptr::null(),
            0,
            win32::KEY_SET_VALUE | win32::KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return false;
    }
    let rc = match data {
        RegValueData::DWord(v) => {
            let b = v.to_le_bytes();
            unsafe {
                win32::RegSetValueExW(h, wn.as_ptr(), 0, win32::REG_DWORD, b.as_ptr(), 4)
            }
        }
        RegValueData::QWord(v) => {
            let b = v.to_le_bytes();
            unsafe {
                win32::RegSetValueExW(h, wn.as_ptr(), 0, win32::REG_QWORD, b.as_ptr(), 8)
            }
        }
        RegValueData::String(s) | RegValueData::ExpandString(s) => {
            let wide = win32::to_wide(s);
            let rtype = if matches!(data, RegValueData::ExpandString(_)) {
                win32::REG_EXPAND_SZ
            } else {
                win32::REG_SZ
            };
            unsafe {
                win32::RegSetValueExW(
                    h,
                    wn.as_ptr(),
                    0,
                    rtype,
                    wide.as_ptr().cast::<u8>(),
                    (wide.len() * 2) as u32,
                )
            }
        }
        RegValueData::Binary(bytes) => unsafe {
            win32::RegSetValueExW(
                h,
                wn.as_ptr(),
                0,
                win32::REG_BINARY,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        },
        RegValueData::Delete => 0,
    };
    unsafe {
        win32::RegCloseKey(h);
    }
    rc == 0
}

#[cfg(target_os = "windows")]
fn is_key_completely_empty(is_hklm: bool, subkey: &str) -> bool {
    let Some(h) = open_key(
        is_hklm,
        subkey,
        win32::KEY_QUERY_VALUE | win32::KEY_ENUMERATE_SUB_KEYS,
    ) else {
        return false;
    };
    let mut subkeys = 0u32;
    let mut values = 0u32;
    let rc = unsafe {
        win32::RegQueryInfoKeyW(
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
            &mut subkeys,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut values,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    unsafe {
        win32::RegCloseKey(h);
    }
    rc == 0 && subkeys == 0 && values == 0
}

#[cfg(target_os = "windows")]
fn read_hkey_str(hkey: usize, name: &str) -> Option<String> {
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
    if rc != 0 || (rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ) || size < 2 {
        return None;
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
    if rc != 0 || (rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ) {
        return None;
    }
    let read_words = ((actual as usize) / 2).min(buf.len());
    let slice = &buf[..read_words];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    Some(String::from_utf16_lossy(&slice[..end]))
}

#[cfg(target_os = "windows")]
fn read_hkey_dword(hkey: usize, name: &str) -> Option<u32> {
    let w = win32::to_wide(name);
    let mut rtype = 0u32;
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        win32::RegQueryValueExW(
            hkey,
            w.as_ptr(),
            std::ptr::null(),
            &mut rtype,
            (&mut data as *mut u32).cast::<u8>(),
            &mut size,
        )
    };
    if rc == 0 && rtype == win32::REG_DWORD && size >= 4 {
        Some(data)
    } else {
        None
    }
}

/// Проверка, требует ли защищённый ядерный античит (`vgk`, `vgc`, `FACEIT`) сохранения VBS/HVCI.
/// Зарегистрированные `vgk`/`vgc` всегда требуют VBS/HVCI независимо от содержимого белого списка.
#[cfg(target_os = "windows")]
pub fn anti_cheat_requires_vbs_native(whitelist: &[String]) -> bool {
    for ac in VBS_ANTICHEAT_SERVICES {
        let always_required = matches!(*ac, "vgk" | "vgc");
        if (always_required || whitelist.iter().any(|w| service_names_match(w, ac)))
            && is_service_registered(ac)
        {
            return true;
        }
    }
    false
}

/// Сбор живого аппаратного контекста реестра (ветки драйверов AMD/NVIDIA, логгеры ETW, PCI IRQ, USB HID).
#[cfg(target_os = "windows")]
pub fn probe_extended_targets_context_native(
    gpu_vendor: GpuVendorKind,
    low_ram_profile: bool,
    whitelist: &[String],
) -> ExtendedTargetsContext {
    let mut amd_class_paths = Vec::new();
    let mut nvidia_class_paths = Vec::new();

    if let Some(hbase) = open_key(
        true,
        DISPLAY_CLASS_SUBKEY,
        win32::KEY_QUERY_VALUE | win32::KEY_ENUMERATE_SUB_KEYS,
    ) {
        for sub in enum_subkeys(hbase) {
            if sub.len() != 4 || !sub.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let rel = format!(r"{DISPLAY_CLASS_SUBKEY}\{sub}");
            let Some(hsub) = open_key(true, &rel, win32::KEY_QUERY_VALUE) else {
                continue;
            };
            let desc = read_hkey_str(hsub, "DriverDesc").unwrap_or_default().to_ascii_lowercase();
            let prov = read_hkey_str(hsub, "ProviderName").unwrap_or_default().to_ascii_lowercase();
            let mid = read_hkey_str(hsub, "MatchingDeviceId").unwrap_or_default().to_ascii_lowercase();
            let has_ulps = read_hkey_dword(hsub, "EnableUlps").is_some();
            unsafe {
                win32::RegCloseKey(hsub);
            }

            let full_hklm = format!(r"HKLM:\{rel}");
            if desc.contains("amd")
                || desc.contains("radeon")
                || prov.contains("advanced micro devices")
                || has_ulps
            {
                let umd_rel = format!(r"{rel}\UMD");
                let umd_exists = if let Some(humd) = open_key(true, &umd_rel, win32::KEY_QUERY_VALUE)
                {
                    unsafe {
                        win32::RegCloseKey(humd);
                    }
                    true
                } else {
                    false
                };
                amd_class_paths.push((full_hklm.clone(), umd_exists));
            }
            if prov.contains("nvidia") || desc.contains("nvidia") || mid.contains("ven_10de") {
                nvidia_class_paths.push(full_hklm);
            }
        }
        unsafe {
            win32::RegCloseKey(hbase);
        }
    }

    let mut existing_etw_loggers = Vec::new();
    for logger in ETW_TELEMETRY_AUTOLOGGERS {
        let rel = format!(r"SYSTEM\CurrentControlSet\Control\WMI\Autologger\{logger}");
        if let Some(h) = open_key(true, &rel, win32::KEY_QUERY_VALUE) {
            unsafe {
                win32::RegCloseKey(h);
            }
            existing_etw_loggers.push((*logger).to_string());
        }
    }

    let mut irq_demote_paths = Vec::new();
    let mut usb_power_targets = Vec::new();

    for bus in ["PCI", "USB"] {
        let bus_rel = format!(r"SYSTEM\CurrentControlSet\Enum\{bus}");
        let Some(hbus) = open_key(true, &bus_rel, win32::KEY_ENUMERATE_SUB_KEYS) else {
            continue;
        };
        for dev in enum_subkeys(hbus) {
            let dev_rel = format!(r"{bus_rel}\{dev}");
            let Some(hdev) = open_key(true, &dev_rel, win32::KEY_ENUMERATE_SUB_KEYS) else {
                continue;
            };
            for inst in enum_subkeys(hdev) {
                let inst_rel = format!(r"{dev_rel}\{inst}");
                let Some(hinst) = open_key(true, &inst_rel, win32::KEY_QUERY_VALUE) else {
                    continue;
                };
                if bus == "PCI" {
                    let class_guid = read_hkey_str(hinst, "ClassGUID").unwrap_or_default();
                    if STORAGE_CLASS_GUIDS
                        .iter()
                        .any(|g| g.eq_ignore_ascii_case(&class_guid))
                    {
                        let ap_rel =
                            format!(r"{inst_rel}\Device Parameters\Interrupt Management\Affinity Policy");
                        if let Some(hap) = open_key(true, &ap_rel, win32::KEY_QUERY_VALUE) {
                            if read_hkey_dword(hap, "DevicePriority") == Some(3) {
                                irq_demote_paths.push(format!(r"HKLM:\{ap_rel}"));
                            }
                            unsafe {
                                win32::RegCloseKey(hap);
                            }
                        }
                    }
                } else {
                    let svc = read_hkey_str(hinst, "Service").unwrap_or_default();
                    if USB_GAMING_SERVICES
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&svc))
                    {
                        let dp_rel = format!(r"{inst_rel}\Device Parameters");
                        if let Some(hdp) = open_key(true, &dp_rel, win32::KEY_QUERY_VALUE) {
                            let epm = read_hkey_dword(hdp, "EnhancedPowerManagementEnabled") == Some(1);
                            let idle = read_hkey_dword(hdp, "AllowIdleIrpInD3") == Some(1);
                            unsafe {
                                win32::RegCloseKey(hdp);
                            }
                            if epm || idle {
                                usb_power_targets.push((format!(r"HKLM:\{dp_rel}"), epm, idle));
                            }
                        }
                    }
                }
                unsafe {
                    win32::RegCloseKey(hinst);
                }
            }
            unsafe {
                win32::RegCloseKey(hdev);
            }
        }
        unsafe {
            win32::RegCloseKey(hbus);
        }
    }

    ExtendedTargetsContext {
        gpu_vendor: Some(gpu_vendor),
        low_ram_profile,
        vbs_required_by_anticheat: anti_cheat_requires_vbs_native(whitelist),
        amd_class_paths,
        nvidia_class_paths,
        existing_etw_loggers,
        irq_demote_paths,
        usb_power_targets,
    }
}

/// Снимок текущих значений для переданного списка `RegistryTarget` (аналог `Get-RegistryValueSnapshot`).
#[cfg(target_os = "windows")]
pub fn snapshot_registry_targets_native(
    targets: &[RegistryTarget],
    is_system: bool,
) -> Vec<RegistrySnapshotEntry> {
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let Some((is_hklm, subkey)) = split_registry_hive_path(&t.path) else {
            continue;
        };
        if is_system && !is_hklm {
            continue;
        }
        let mut entry = RegistrySnapshotEntry {
            path: t.path.clone(),
            name: t.name.clone(),
            key_existed: false,
            exists: false,
            value: serde_json::Value::Null,
            kind: t.data.kind_name().to_string(),
        };
        if let Some(hkey) = open_key(is_hklm, subkey, win32::KEY_QUERY_VALUE) {
            entry.key_existed = true;
            if let Some((kind, val)) = read_typed_reg_value(hkey, &t.name) {
                entry.exists = true;
                entry.kind = kind;
                entry.value = val;
            }
            unsafe {
                win32::RegCloseKey(hkey);
            }
        }
        out.push(entry);
    }
    out
}

/// Применение целей реестра + останов активных ETW-сессий через `logman.exe` (аналог `Set-ExtendedGamingOptimizations`).
#[cfg(target_os = "windows")]
pub fn apply_extended_gaming_optimizations_native(
    targets: &[RegistryTarget],
    is_system: bool,
) -> usize {
    let mut applied = 0usize;
    let mut personalize_applied = false;
    for t in targets {
        let Some((is_hklm, subkey)) = split_registry_hive_path(&t.path) else {
            continue;
        };
        if is_system && !is_hklm {
            continue;
        }
        if write_typed_reg_value(is_hklm, subkey, &t.name, &t.data) {
            applied += 1;
            if is_personalize_subkey(subkey) {
                personalize_applied = true;
            }
        }
    }
    if personalize_applied {
        broadcast_immersive_color_change_nonblocking(is_system);
    }
    if let Some(logman) = resolve_system32_binary("logman.exe") {
        for logger in ETW_TELEMETRY_AUTOLOGGERS {
            let mut cmd = Command::new(&logman);
            cmd.args(["stop", logger, "-ets"]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.output();
        }
    }
    applied
}

/// Откат снимка реестра `ExtendedRegistryConfig` с зачисткой созданных веток `IFEO\<exe>\PerfOptions`.
#[cfg(target_os = "windows")]
pub fn restore_registry_snapshot_native(
    snapshot: &[RegistrySnapshotEntry],
    hive_filter: Option<bool>,
    is_system: bool,
) -> usize {
    let mut restored = 0usize;
    let mut personalize_restored = false;
    for e in snapshot {
        let Some((is_hklm, subkey)) = split_registry_hive_path(&e.path) else {
            continue;
        };
        if is_system && !is_hklm {
            continue;
        }
        if let Some(want_hklm) = hive_filter {
            if is_hklm != want_hklm {
                continue;
            }
        }
        if e.exists {
            if let Some(data) = json_to_reg_value_data(&e.value, &e.kind) {
                if write_typed_reg_value(is_hklm, subkey, &e.name, &data) {
                    restored += 1;
                    if is_personalize_subkey(subkey) {
                        personalize_restored = true;
                    }
                }
            }
        } else {
            let _ = write_typed_reg_value(is_hklm, subkey, &e.name, &RegValueData::Delete);
            if !e.key_existed {
                let mut current = subkey.to_string();
                for _ in 0..2 {
                    if !is_key_completely_empty(is_hklm, &current) {
                        break;
                    }
                    let wide = win32::to_wide(&current);
                    unsafe {
                        win32::RegDeleteKeyExW(
                            win32::hive_handle(is_hklm),
                            wide.as_ptr(),
                            win32::KEY_WOW64_64KEY,
                            0,
                        );
                    }
                    let Some((parent, _)) = current.rsplit_once('\\') else {
                        break;
                    };
                    if !parent
                        .to_ascii_lowercase()
                        .contains("image file execution options\\")
                    {
                        break;
                    }
                    current = parent.to_string();
                }
            }
            restored += 1;
            if is_personalize_subkey(subkey) {
                personalize_restored = true;
            }
        }
    }
    if personalize_restored {
        broadcast_immersive_color_change_nonblocking(is_system);
    }
    restored
}

#[cfg(not(target_os = "windows"))]
pub fn anti_cheat_requires_vbs_native(_whitelist: &[String]) -> bool {
    false
}
#[cfg(not(target_os = "windows"))]
pub fn probe_extended_targets_context_native(
    gpu_vendor: GpuVendorKind,
    low_ram_profile: bool,
    _whitelist: &[String],
) -> ExtendedTargetsContext {
    ExtendedTargetsContext {
        gpu_vendor: Some(gpu_vendor),
        low_ram_profile,
        ..Default::default()
    }
}
#[cfg(not(target_os = "windows"))]
pub fn snapshot_registry_targets_native(
    _targets: &[RegistryTarget],
    _is_system: bool,
) -> Vec<RegistrySnapshotEntry> {
    Vec::new()
}
#[cfg(not(target_os = "windows"))]
pub fn broadcast_immersive_color_change_nonblocking(_is_system: bool) {}
#[cfg(not(target_os = "windows"))]
pub fn apply_extended_gaming_optimizations_native(
    _targets: &[RegistryTarget],
    _is_system: bool,
) -> usize {
    0
}
#[cfg(not(target_os = "windows"))]
pub fn restore_registry_snapshot_native(
    _snapshot: &[RegistrySnapshotEntry],
    _hive_filter: Option<bool>,
    _is_system: bool,
) -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_extended_targets_amd_vs_nvidia_and_guards() {
        let amd_ctx = ExtendedTargetsContext {
            gpu_vendor: Some(GpuVendorKind::Amd),
            low_ram_profile: false,
            vbs_required_by_anticheat: false,
            amd_class_paths: vec![(
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000"
                    .to_string(),
                true,
            )],
            nvidia_class_paths: vec![],
            existing_etw_loggers: vec!["DiagLog".to_string()],
            irq_demote_paths: vec![r"HKLM:\SYSTEM\CurrentControlSet\Enum\PCI\VEN_1022\Inst\Device Parameters\Interrupt Management\Affinity Policy".to_string()],
            usb_power_targets: vec![(r"HKLM:\SYSTEM\CurrentControlSet\Enum\USB\VID_1234\Inst\Device Parameters".to_string(), true, true)],
        };
        let targets = build_extended_gaming_targets(&amd_ctx);

        // 15 games * 3 IFEO keys = 45
        assert_eq!(targets.iter().filter(|t| t.group == "IFEO").count(), 45);
        assert_eq!(targets.iter().filter(|t| t.group == "VBS").count(), 2);
        assert_eq!(targets.iter().filter(|t| t.group == "AMD").count(), 5);
        assert_eq!(targets.iter().filter(|t| t.group == "NVIDIA").count(), 0);
        assert!(targets
            .iter()
            .any(|t| t.name == "SvcHostSplitThresholdInKB"
                && t.data == RegValueData::DWord(67_108_864)));
        assert!(targets.iter().any(|t| {
            t.name == "ShaderCache" && t.data == RegValueData::Binary(vec![0x32, 0x00])
        }));
        assert!(targets.iter().any(|t| {
            t.path.eq_ignore_ascii_case(r"HKCU:\SOFTWARE\Microsoft\GameBar")
                && t.name == "UseNexusForGameBarEnabled"
                && t.data == RegValueData::DWord(0)
                && t.group == "Graphics"
        }));
        assert!(targets.iter().any(|t| {
            t.path.eq_ignore_ascii_case(r"HKCU:\SOFTWARE\Microsoft\GameBar")
                && t.name == "ShowStartupPanel"
                && t.data == RegValueData::DWord(0)
                && t.group == "Graphics"
        }));
        assert!(targets.iter().any(|t| {
            t.path.eq_ignore_ascii_case(r"HKCU:\SOFTWARE\Microsoft\GameBar")
                && t.name == "AllowAutoGameMode"
                && t.data == RegValueData::DWord(1)
                && t.group == "Graphics"
        }));
        assert!(targets.iter().any(|t| {
            t.path.eq_ignore_ascii_case(r"HKCU:\SOFTWARE\Microsoft\GameBar")
                && t.name == "AutoGameModeEnabled"
                && t.data == RegValueData::DWord(1)
                && t.group == "Graphics"
        }));
        assert!(targets.iter().any(|t| {
            t.path.eq_ignore_ascii_case(
                r"HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            ) && t.name == "EnableTransparency"
                && t.data == RegValueData::DWord(0)
                && t.group == "Graphics"
        }));
        assert!(!targets
            .iter()
            .any(|t| t.name.starts_with("PowerMizer") || t.name == "PerfLevelSrc"));

        let nv_guarded = ExtendedTargetsContext {
            gpu_vendor: Some(GpuVendorKind::Nvidia),
            low_ram_profile: true,
            vbs_required_by_anticheat: true,
            nvidia_class_paths: vec![
                r"HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0001"
                    .to_string(),
            ],
            ..Default::default()
        };
        let nv_targets = build_extended_gaming_targets(&nv_guarded);
        assert_eq!(nv_targets.iter().filter(|t| t.group == "VBS").count(), 0);
        assert_eq!(nv_targets.iter().filter(|t| t.group == "AMD").count(), 0);
        assert_eq!(nv_targets.iter().filter(|t| t.group == "NVIDIA").count(), 9);
        assert!(!nv_targets
            .iter()
            .any(|t| t.name == "SvcHostSplitThresholdInKB"));
        assert!(nv_targets.iter().any(|t| {
            t.name == "PowerMizerEnable"
                && t.data == RegValueData::DWord(1)
                && t.group == "NVIDIA"
        }));
        assert!(nv_targets.iter().any(|t| {
            t.name == "PowerMizerLevel"
                && t.data == RegValueData::DWord(1)
                && t.group == "NVIDIA"
        }));
        assert!(nv_targets.iter().any(|t| {
            t.name == "PowerMizerLevelAC"
                && t.data == RegValueData::DWord(1)
                && t.group == "NVIDIA"
        }));
        assert!(nv_targets.iter().any(|t| {
            t.name == "PerfLevelSrc"
                && t.data == RegValueData::DWord(0x2222)
                && t.group == "NVIDIA"
        }));

        // Disjoint from DEBLOAT_TARGETS and Personalize subkey helper check.
        for debloat_t in crate::backend::debloat::DEBLOAT_TARGETS {
            let debloat_hklm = matches!(debloat_t.scope, crate::backend::debloat::RegScope::Hklm);
            for ext in &nv_targets {
                if let Some((ext_hklm, ext_subkey)) = split_registry_hive_path(&ext.path) {
                    assert!(
                        !(ext_hklm == debloat_hklm
                            && ext_subkey.eq_ignore_ascii_case(debloat_t.subkey)
                            && ext.name.eq_ignore_ascii_case(debloat_t.value_name)),
                        "Extended target collides with debloat target {}: {}",
                        debloat_t.id,
                        ext.path
                    );
                }
            }
        }
        assert!(is_personalize_subkey(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize"
        ));
        assert!(!is_personalize_subkey(r"SOFTWARE\Microsoft\GameBar"));
        broadcast_immersive_color_change_nonblocking(true);
    }

    #[test]
    fn test_registry_snapshot_powershell_json_compat() {
        let raw = r#"[
            {"Path":"HKLM:\\SYSTEM\\Test","Name":"NegDword","KeyExisted":true,"Exists":true,"Value":-2147483648,"Kind":"DWord"},
            {"Path":"HKLM:\\SYSTEM\\Test","Name":"ShaderCache","KeyExisted":true,"Exists":true,"Value":[50,0],"Kind":"Binary"},
            {"Path":"HKCU:\\Control Panel\\Desktop","Name":"MenuShowDelay","KeyExisted":true,"Exists":true,"Value":"400","Kind":"String"},
            {"Path":"HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\cs2.exe\\PerfOptions","Name":"CpuPriorityClass","KeyExisted":false,"Exists":false,"Value":null,"Kind":"DWord"}
        ]"#;
        let parsed: Vec<RegistrySnapshotEntry> = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.len(), 4);
        assert_eq!(
            json_to_reg_value_data(&parsed[0].value, &parsed[0].kind),
            Some(RegValueData::DWord(0x8000_0000))
        );
        assert_eq!(
            json_to_reg_value_data(&parsed[1].value, &parsed[1].kind),
            Some(RegValueData::Binary(vec![0x32, 0x00]))
        );
        assert_eq!(
            json_to_reg_value_data(&parsed[2].value, &parsed[2].kind),
            Some(RegValueData::String("400".to_string()))
        );
        assert_eq!(
            json_to_reg_value_data(&parsed[3].value, &parsed[3].kind),
            None
        );

        let serialized = serde_json::to_string(&parsed).unwrap();
        let round_trip: Vec<RegistrySnapshotEntry> = serde_json::from_str(&serialized).unwrap();
        assert_eq!(round_trip, parsed);
    }

    #[test]
    fn test_split_registry_hive_path_validation() {
        assert_eq!(
            split_registry_hive_path(r"HKLM:\SYSTEM\CurrentControlSet\Control"),
            Some((true, r"SYSTEM\CurrentControlSet\Control"))
        );
        assert_eq!(
            split_registry_hive_path(r"hkcu:\Control Panel\Desktop"),
            Some((false, r"Control Panel\Desktop"))
        );
        assert_eq!(split_registry_hive_path(r"HKLM:\"), None);
        assert_eq!(split_registry_hive_path(r"HKLM:\SYSTEM\..\SAM"), None);
        assert_eq!(split_registry_hive_path(r"HKCR:\Classes"), None);
        // Non-ASCII UTF-8 paths must never panic on prefix slicing.
        assert_eq!(split_registry_hive_path("€€€"), None);
        assert_eq!(split_registry_hive_path("абвг\\Key"), None);
        assert_eq!(split_registry_hive_path("HKLMé\\SYSTEM"), None);
    }
}
