//! Детерминированное распределение аппаратных прерываний PCI (MSI/MSI-X) по физическим
//! ядрам вне Ядра 0 (`DevicePolicy = 4` / `IrqPolicySpecifiedProcessors` + `AssignmentSetOverride`)
//! с полным транзакционным снимком и откатом через `active_state.json`.

use crate::backend::net_stack::is_protected_or_virtual_adapter;
use crate::backend::types::{is_demo_mode, tr, ActionResult};
use crate::themes::AppLanguage;

/// `IRQ_DEVICE_POLICY::IrqPolicySpecifiedProcessors` (`DevicePolicy = 4`).
pub const IRQ_DEVICE_POLICY_SPECIFIED_PROCESSORS: u32 = 4;

pub const PCI_DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
pub const PCI_USB_CLASS_GUID: &str = "{36fc9e60-c465-11cf-8056-444553540000}";
pub const PCI_NET_CLASS_GUID: &str = "{4d36e972-e325-11ce-bfc1-08002be10318}";
pub const PCI_STORAGE_CLASS_GUID: &str = "{4d36e97b-e325-11ce-bfc1-08002be10318}";

const PCI_ENUM_PREFIX: &str = r"SYSTEM\CurrentControlSet\Enum\PCI\";
const MAX_PCI_INSTANCE_PATH_LEN: usize = 320;
const NVME_DRIVER_SERVICES: &[&str] = &["stornvme", "secnvme", "nvme"];
const VIRTUAL_DISPLAY_SERVICES: &[&str] = &[
    "BasicDisplay",
    "BasicRender",
    "HyperVideo",
    "IndirectKmd",
    "ParsecVDA",
    "iddsampledriver",
];

/// Роль PCI-устройства для разведения прерываний по разным физическим ядрам.
#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
)]
pub enum IrqDeviceRole {
    Gpu,
    UsbXhci,
    NetworkNic,
    NvmeStorage,
}

impl IrqDeviceRole {
    pub const fn as_str(&self) -> &'static str {
        match self {
            IrqDeviceRole::Gpu => "Gpu",
            IrqDeviceRole::UsbXhci => "UsbXhci",
            IrqDeviceRole::NetworkNic => "NetworkNic",
            IrqDeviceRole::NvmeStorage => "NvmeStorage",
        }
    }

    pub fn from_role_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gpu" => Some(IrqDeviceRole::Gpu),
            "usbxhci" | "usb_xhci" | "usb" => Some(IrqDeviceRole::UsbXhci),
            "networknic" | "network_nic" | "nic" => Some(IrqDeviceRole::NetworkNic),
            "nvmestorage" | "nvme_storage" | "nvme" => Some(IrqDeviceRole::NvmeStorage),
            _ => None,
        }
    }

    pub const fn short_label(&self, lang: AppLanguage) -> &'static str {
        match self {
            IrqDeviceRole::Gpu => "GPU",
            IrqDeviceRole::UsbXhci => "USB xHCI",
            IrqDeviceRole::NetworkNic => tr(lang, "NIC", "NIC"),
            IrqDeviceRole::NvmeStorage => "NVMe",
        }
    }
}

/// Запись снимка `Affinity Policy` конкретного PCI-устройства для `active_state.json`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct IrqAffinitySnapshotEntry {
    #[serde(rename = "DeviceInstancePath")]
    pub device_instance_path: String,
    #[serde(rename = "DeviceDesc", default)]
    pub device_desc: String,
    #[serde(rename = "Role", default)]
    pub role: String,
    #[serde(rename = "AssignedMaskHex", default)]
    pub assigned_mask_hex: String,
    #[serde(rename = "HadAffinityPolicyKey", default)]
    pub had_affinity_policy_key: bool,
    #[serde(rename = "PrevDevicePolicy", default)]
    pub prev_device_policy: Option<u32>,
    #[serde(rename = "PrevAssignmentSetOverride", default)]
    pub prev_assignment_set_override: Option<Vec<u8>>,
}

/// Вычисляет запись снимка `Affinity Policy` для целевого PCI-устройства,
/// строго сохраняя предзахваченный baseline (`had_affinity_policy_key`, `prev_device_policy`,
/// `prev_assignment_set_override`), если устройство уже есть в `baseline`.
pub fn resolve_irq_entry_with_baseline(
    baseline: &[IrqAffinitySnapshotEntry],
    live_entry: IrqAffinitySnapshotEntry,
) -> IrqAffinitySnapshotEntry {
    if let Some(existing) = baseline.iter().find(|entry| {
        entry
            .device_instance_path
            .eq_ignore_ascii_case(&live_entry.device_instance_path)
    }) {
        let mut preserved = existing.clone();
        if !live_entry.assigned_mask_hex.is_empty() {
            preserved.assigned_mask_hex = live_entry.assigned_mask_hex;
        }
        if preserved.device_desc.is_empty() {
            preserved.device_desc = live_entry.device_desc;
        }
        if preserved.role.is_empty() {
            preserved.role = live_entry.role;
        }
        preserved
    } else {
        live_entry
    }
}

/// Объединяет предзахваченный `baseline` с записями, применёнными в текущей сессии:
/// все существующие записи `baseline` сохраняют свои исходные `prev_*` / `had_*` поля
/// и никогда не перезаписываются пост-мутационными значениями.
pub fn merge_irq_affinity_with_baseline(
    baseline: &[IrqAffinitySnapshotEntry],
    live_entries: Vec<IrqAffinitySnapshotEntry>,
) -> Vec<IrqAffinitySnapshotEntry> {
    if baseline.is_empty() {
        return live_entries;
    }
    let mut merged: Vec<IrqAffinitySnapshotEntry> = baseline
        .iter()
        .map(|base| {
            let mut out = base.clone();
            if let Some(live) = live_entries.iter().find(|l| {
                l.device_instance_path
                    .eq_ignore_ascii_case(&base.device_instance_path)
            }) {
                if !live.assigned_mask_hex.is_empty() {
                    out.assigned_mask_hex = live.assigned_mask_hex.clone();
                }
                if out.device_desc.is_empty() {
                    out.device_desc = live.device_desc.clone();
                }
                if out.role.is_empty() {
                    out.role = live.role.clone();
                }
            }
            out
        })
        .collect();

    for live in live_entries {
        if !merged.iter().any(|m| {
            m.device_instance_path
                .eq_ignore_ascii_case(&live.device_instance_path)
        }) {
            merged.push(live);
        }
    }
    merged
}

/// Рассчитанный план масок первичных (без SMT-сиблингов) потоков физических ядер вне Ядра 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrqCorePlan {
    pub physical_core_count: usize,
    pub excluded_core0_mask: u64,
    pub gpu_mask: u64,
    pub usb_xhci_mask: u64,
    pub nic_mask: u64,
    pub nvme_mask: Option<u64>,
}

impl IrqCorePlan {
    pub const fn mask_for_role(&self, role: IrqDeviceRole) -> Option<u64> {
        match role {
            IrqDeviceRole::Gpu => Some(self.gpu_mask),
            IrqDeviceRole::UsbXhci => Some(self.usb_xhci_mask),
            IrqDeviceRole::NetworkNic => Some(self.nic_mask),
            IrqDeviceRole::NvmeStorage => self.nvme_mask,
        }
    }
}

/// Активное PCI-устройство, обнаруженное в `HKLM\SYSTEM\CurrentControlSet\Enum\PCI`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredIrqPciDevice {
    pub device_instance_path: String,
    pub hardware_id_key: String,
    pub device_desc: String,
    pub service: String,
    pub role: IrqDeviceRole,
}

/// Извлекает младший установленный бит (первичный поток физического ядра без SMT-сиблинга)
/// из каждой ненулевой маски `RelationProcessorCore`, сортируя по возрастанию индекса логического CPU.
pub fn extract_primary_thread_masks(raw_core_masks: &[u64]) -> Vec<u64> {
    let mut primary: Vec<u64> = raw_core_masks
        .iter()
        .copied()
        .filter(|&m| m != 0)
        .map(|m| m & m.wrapping_neg())
        .collect();
    primary.sort_unstable();
    primary.dedup();
    primary
}

/// Чистый планировщик распределения IRQ по физическим ядрам вне Ядра 0.
///
/// - При `< 4` физических ядер возвращает `None` (пропуск привязки, чтобы не создавать конкуренцию).
/// - Никогда не назначает Ядро 0 (`cores[0]`), где концентрируются системный таймер и DPC ядра.
/// - На 4 физических ядрах выделяет по эксклюзивному ядру под GPU (Core 1), USB xHCI (Core 2)
///   и сетевой адаптер (Core 3), пропуская NVMe (`nvme_mask = None`).
/// - На `>= 5` физических ядрах (включая 6C/12T и 8C/16T) назначает NVMe на Core 4 (`cores[4]`).
pub fn plan_irq_core_masks(physical_core_primary_masks: &[u64]) -> Option<IrqCorePlan> {
    let cores = extract_primary_thread_masks(physical_core_primary_masks);
    if cores.len() < 4 {
        return None;
    }
    Some(IrqCorePlan {
        physical_core_count: cores.len(),
        excluded_core0_mask: cores[0],
        gpu_mask: cores[1],
        usb_xhci_mask: cores[2],
        nic_mask: cores[3],
        nvme_mask: if cores.len() >= 5 {
            Some(cores[4])
        } else {
            None
        },
    })
}

/// Кодирует маску CPU в little-endian байты `KAFFINITY` (`sizeof(usize)`: 8 байт на x86_64)
/// для параметра реестра `REG_BINARY` `AssignmentSetOverride`.
pub fn encode_kaffinity_le_bytes(mask: u64) -> Vec<u8> {
    (mask as usize).to_le_bytes().to_vec()
}

/// Декодирует little-endian `REG_BINARY` `AssignmentSetOverride` обратно в `u64` маску.
pub fn decode_kaffinity_le_bytes(bytes: &[u8]) -> u64 {
    let mut buf = [0u8; 8];
    let copy_len = bytes.len().min(8);
    buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
    u64::from_le_bytes(buf)
}

/// Форматирует ненулевую маску в компактный шестнадцатеричный вид (`0x4`, `0x10`, `0x100`).
pub fn format_mask_hex(mask: u64) -> String {
    format!("0x{:X}", mask)
}

/// Строгая проверка безопасности пути экземпляра PCI-устройства перед записью/удалением в `HKLM`.
///
/// Разрешает исключительно пути вида `SYSTEM\CurrentControlSet\Enum\PCI\<HardwareKey>\<InstanceKey>`
/// без `..`, `/`, управляющих символов и лишних вложенных сегментов.
pub fn is_safe_pci_instance_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_PCI_INSTANCE_PATH_LEN || path != path.trim() {
        return false;
    }
    if path.contains("..") || path.contains('/') || path.chars().any(|c| c.is_control()) {
        return false;
    }
    let bytes = path.as_bytes();
    let prefix_bytes = PCI_ENUM_PREFIX.as_bytes();
    if bytes.len() <= prefix_bytes.len()
        || !bytes[..prefix_bytes.len()].eq_ignore_ascii_case(prefix_bytes)
    {
        return false;
    }
    let tail = &path[prefix_bytes.len()..];
    if tail.starts_with('\\') || tail.ends_with('\\') {
        return false;
    }
    let mut segments = tail.split('\\');
    let Some(hw_seg) = segments.next() else {
        return false;
    };
    let Some(inst_seg) = segments.next() else {
        return false;
    };
    if segments.next().is_some() {
        return false;
    }
    !hw_seg.is_empty()
        && !inst_seg.is_empty()
        && hw_seg != "."
        && inst_seg != "."
}

/// Очищает INF-префикс вида `@oem42.inf,%nvidia_dev.2786%;NVIDIA GeForce RTX 4070` до читаемого имени.
pub fn clean_pnp_device_desc(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('@') {
        if let Some((_, friendly)) = trimmed.split_once(';') {
            let clean = friendly.trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Приоритет выбора основной игровой видеокарты (`NVIDIA VEN_10DE` > `AMD VEN_1002` > `Intel VEN_8086`,
/// с бонусом дискретным GPU перед встроенной графикой).
pub fn score_primary_gpu_candidate(
    hardware_id_key: &str,
    device_desc: &str,
    service: &str,
) -> Option<u32> {
    let svc = service.trim();
    if svc.is_empty()
        || VIRTUAL_DISPLAY_SERVICES
            .iter()
            .any(|v| v.eq_ignore_ascii_case(svc))
    {
        return None;
    }
    let desc_lower = device_desc.to_ascii_lowercase();
    if desc_lower.contains("microsoft basic display")
        || desc_lower.contains("hyper-v")
        || desc_lower.contains("parsec virtual")
        || desc_lower.contains("virtual display")
    {
        return None;
    }

    let hw_upper = hardware_id_key.to_ascii_uppercase();
    let vendor_score = if hw_upper.contains("VEN_10DE") {
        300u32
    } else if hw_upper.contains("VEN_1002") {
        200u32
    } else if hw_upper.contains("VEN_8086") {
        100u32
    } else {
        50u32
    };

    let is_generic_igpu = desc_lower == "amd radeon(tm) graphics"
        || desc_lower.contains("intel(r) uhd")
        || desc_lower.contains("intel(r) hd graphics")
        || desc_lower.contains("intel(r) iris");
    let has_discrete_marker = !is_generic_igpu
        && [
            "rtx",
            "gtx",
            "radeon rx",
            " rx ",
            "arc a",
            "arc b",
            "xt",
            "super",
            " ti",
        ]
        .iter()
        .any(|m| desc_lower.contains(m));

    let discrete_bonus = if has_discrete_marker {
        25
    } else if is_generic_igpu {
        0
    } else {
        10
    };
    Some(vendor_score + discrete_bonus)
}

pub fn is_matching_usb_xhci(service: &str, compatible_ids: &[String], hardware_ids: &[String]) -> bool {
    if service.trim().eq_ignore_ascii_case("USBXHCI") {
        return true;
    }
    compatible_ids
        .iter()
        .chain(hardware_ids.iter())
        .any(|id| id.to_ascii_uppercase().contains(r"PCI\CC_0C0330"))
}

pub fn is_matching_nvme_service(service: &str) -> bool {
    let trimmed = service.trim();
    NVME_DRIVER_SERVICES
        .iter()
        .any(|s| s.eq_ignore_ascii_case(trimmed))
}

pub fn is_matching_physical_gaming_nic(
    service: &str,
    device_desc: &str,
    raw_friendly_name: &str,
) -> bool {
    let svc = service.trim();
    if svc.is_empty() || svc.eq_ignore_ascii_case("kdnic") {
        return false;
    }
    if is_protected_or_virtual_adapter("", device_desc) {
        return false;
    }
    if !raw_friendly_name.trim().is_empty()
        && is_protected_or_virtual_adapter("", raw_friendly_name)
    {
        return false;
    }
    true
}

/// Безопасный разбор буфера `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` (группа 0).
/// Возвращает `Err("multi_group")`, если система имеет `> 1` активных процессорных групп (`> 64` потоков).
pub fn parse_logical_processor_info_ex_group0(
    raw: &[u8],
    ptr_size: usize,
) -> Result<Vec<u64>, &'static str> {
    if ptr_size != 4 && ptr_size != 8 {
        return Err("unsupported_ptr_size");
    }
    if raw.is_empty() {
        return Err("empty_buffer");
    }

    let mut offset = 0usize;
    let mut raw_core_masks = Vec::new();
    let group_affinity_size = ptr_size + 8;

    while offset + 8 <= raw.len() {
        let rel = u32::from_le_bytes([
            raw[offset],
            raw[offset + 1],
            raw[offset + 2],
            raw[offset + 3],
        ]);
        let size = u32::from_le_bytes([
            raw[offset + 4],
            raw[offset + 5],
            raw[offset + 6],
            raw[offset + 7],
        ]) as usize;

        if size < 8 || offset + size > raw.len() {
            return Err("corrupt_record_size");
        }
        let rec = &raw[offset..offset + size];

        if rel == 4 {
            // RelationGroup -> GROUP_RELATIONSHIP (ActiveGroupCount at record offset 10..12)
            if rec.len() < 12 {
                return Err("corrupt_group_record");
            }
            let active_groups = u16::from_le_bytes([rec[10], rec[11]]);
            if active_groups > 1 {
                return Err("multi_group");
            }
        } else if rel == 0 {
            // RelationProcessorCore -> PROCESSOR_RELATIONSHIP (GroupCount at 30..32, GroupMask[0] at 32..)
            if rec.len() < 32 + group_affinity_size {
                return Err("corrupt_core_record");
            }
            let group_count = u16::from_le_bytes([rec[30], rec[31]]);
            if group_count == 0 {
                offset += size;
                continue;
            }
            if group_count > 1 {
                return Err("multi_group");
            }
            let mask = if ptr_size == 8 {
                u64::from_le_bytes([
                    rec[32], rec[33], rec[34], rec[35], rec[36], rec[37], rec[38], rec[39],
                ])
            } else {
                u32::from_le_bytes([rec[32], rec[33], rec[34], rec[35]]) as u64
            };
            let group = u16::from_le_bytes([rec[32 + ptr_size], rec[32 + ptr_size + 1]]);
            if group != 0 {
                return Err("multi_group");
            }
            if mask != 0 {
                raw_core_masks.push(mask);
            }
        }

        offset += size;
    }

    let primary = extract_primary_thread_masks(&raw_core_masks);
    if primary.is_empty() {
        return Err("no_cores_detected");
    }
    Ok(primary)
}

/// Форматирует человекочитаемую сводку распределения IRQ по ядрам для интерфейса `FPS Lab`.
pub fn format_irq_plan_summary(
    plan: &IrqCorePlan,
    pinned_devices: Option<usize>,
    lang: AppLanguage,
) -> String {
    let gpu_hex = format_mask_hex(plan.gpu_mask);
    let usb_hex = format_mask_hex(plan.usb_xhci_mask);
    let nic_hex = format_mask_hex(plan.nic_mask);

    let nvme_part = match (plan.nvme_mask, lang) {
        (Some(m), AppLanguage::Ru) => format!("NVMe → Ядро 4 ({})", format_mask_hex(m)),
        (Some(m), AppLanguage::En) => format!("NVMe → Core 4 ({})", format_mask_hex(m)),
        (None, AppLanguage::Ru) => "NVMe: пропуск (4 ядра)".to_string(),
        (None, AppLanguage::En) => "NVMe: skipped (4 cores)".to_string(),
    };

    let dev_suffix = match (pinned_devices, lang) {
        (Some(n), AppLanguage::Ru) if n > 0 => format!(" · {n} PCI-устр."),
        (Some(n), AppLanguage::En) if n > 0 => format!(" · {n} PCI dev."),
        _ => String::new(),
    };

    match lang {
        AppLanguage::Ru => format!(
            "Ядро 0 свободно ({cores}C) · GPU → Ядро 1 ({gpu_hex}) · USB xHCI → Ядро 2 ({usb_hex}) · NIC → Ядро 3 ({nic_hex}) · {nvme_part}{dev_suffix}",
            cores = plan.physical_core_count,
        ),
        AppLanguage::En => format!(
            "Core 0 isolated ({cores}C) · GPU → Core 1 ({gpu_hex}) · USB xHCI → Core 2 ({usb_hex}) · NIC → Core 3 ({nic_hex}) · {nvme_part}{dev_suffix}",
            cores = plan.physical_core_count,
        ),
    }
}

/// Демонстрационная сводка плана IRQ Affinity для `--demo-mode` (8C/16T Ryzen 7 7800X3D + RTX 4080 SUPER).
pub fn build_demo_irq_layout_summary(lang: AppLanguage) -> String {
    let demo_masks = [0x1u64, 0x4, 0x10, 0x40, 0x100, 0x400, 0x1000, 0x4000];
    if let Some(plan) = plan_irq_core_masks(&demo_masks) {
        format_irq_plan_summary(&plan, Some(4), lang)
    } else {
        String::new()
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
    pub const KEY_QUERY_VALUE: u32 = 0x0001;
    pub const KEY_SET_VALUE: u32 = 0x0002;
    pub const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
    pub const KEY_WOW64_64KEY: u32 = 0x0100;

    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_BINARY: u32 = 3;
    pub const REG_DWORD: u32 = 4;
    pub const REG_MULTI_SZ: u32 = 7;
    pub const REG_QWORD: u32 = 11;

    pub const ERROR_FILE_NOT_FOUND: i32 = 2;
    pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    pub const ERROR_MORE_DATA: i32 = 234;
    pub const RELATION_ALL: u32 = 0xFFFF;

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
        pub fn GetLastError() -> u32;
    }
}

#[cfg(target_os = "windows")]
fn open_hklm_key_rc(subkey: &str, access: u32) -> Result<usize, i32> {
    let w = win32::to_wide(subkey);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegOpenKeyExW(
            win32::HKEY_LOCAL_MACHINE,
            w.as_ptr(),
            0,
            access | win32::KEY_WOW64_64KEY,
            &mut h,
        )
    };
    if rc == 0 {
        Ok(h)
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn open_hklm_key(subkey: &str, access: u32) -> Option<usize> {
    open_hklm_key_rc(subkey, access).ok()
}

#[cfg(target_os = "windows")]
fn create_hklm_key(subkey: &str, access: u32) -> Result<usize, i32> {
    let w = win32::to_wide(subkey);
    let mut h = 0usize;
    let rc = unsafe {
        win32::RegCreateKeyExW(
            win32::HKEY_LOCAL_MACHINE,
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
    if rc == 0 {
        Ok(h)
    } else {
        Err(rc)
    }
}

#[cfg(target_os = "windows")]
fn enum_hkey_subkeys(hkey: usize) -> Vec<String> {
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
fn read_hkey_multi_sz(hkey: usize, name: &str) -> Vec<String> {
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
    if rc != 0
        || (rtype != win32::REG_MULTI_SZ && rtype != win32::REG_SZ && rtype != win32::REG_EXPAND_SZ)
        || size < 2
    {
        return Vec::new();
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
    if rc != 0 {
        return Vec::new();
    }
    let read_words = ((actual as usize) / 2).min(buf.len());
    buf[..read_words]
        .split(|&c| c == 0)
        .filter(|seg| !seg.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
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

#[cfg(target_os = "windows")]
fn read_hkey_binary(hkey: usize, name: &str) -> Option<Vec<u8>> {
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
    if rc != 0
        || (rtype != win32::REG_BINARY && rtype != win32::REG_DWORD && rtype != win32::REG_QWORD)
    {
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
    Some(buf)
}

#[cfg(target_os = "windows")]
fn write_hkey_dword(hkey: usize, name: &str, val: u32) -> bool {
    let w = win32::to_wide(name);
    let bytes = val.to_le_bytes();
    let rc = unsafe {
        win32::RegSetValueExW(hkey, w.as_ptr(), 0, win32::REG_DWORD, bytes.as_ptr(), 4)
    };
    rc == 0
}

#[cfg(target_os = "windows")]
fn write_hkey_binary(hkey: usize, name: &str, bytes: &[u8]) -> bool {
    let w = win32::to_wide(name);
    let rc = unsafe {
        win32::RegSetValueExW(
            hkey,
            w.as_ptr(),
            0,
            win32::REG_BINARY,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    rc == 0
}

#[cfg(target_os = "windows")]
fn delete_hkey_value(hkey: usize, name: &str) {
    let w = win32::to_wide(name);
    unsafe {
        let _ = win32::RegDeleteValueW(hkey, w.as_ptr());
    }
}

#[cfg(target_os = "windows")]
fn is_hklm_subkey_completely_empty(subkey: &str) -> bool {
    let Some(h) = open_hklm_key(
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
fn affinity_policy_subkey(device_instance_path: &str) -> String {
    format!(
        r"{}\Device Parameters\Interrupt Management\Affinity Policy",
        device_instance_path.trim()
    )
}

#[cfg(target_os = "windows")]
fn snapshot_single_device_affinity(
    dev: &DiscoveredIrqPciDevice,
    assigned_mask: u64,
) -> IrqAffinitySnapshotEntry {
    let ap_rel = affinity_policy_subkey(&dev.device_instance_path);
    let mut had_key = false;
    let mut prev_policy = None;
    let mut prev_override = None;

    if let Some(hap) = open_hklm_key(&ap_rel, win32::KEY_QUERY_VALUE) {
        had_key = true;
        prev_policy = read_hkey_dword(hap, "DevicePolicy");
        prev_override = read_hkey_binary(hap, "AssignmentSetOverride");
        unsafe {
            win32::RegCloseKey(hap);
        }
    }

    IrqAffinitySnapshotEntry {
        device_instance_path: dev.device_instance_path.clone(),
        device_desc: dev.device_desc.clone(),
        role: dev.role.as_str().to_string(),
        assigned_mask_hex: format_mask_hex(assigned_mask),
        had_affinity_policy_key: had_key,
        prev_device_policy: prev_policy,
        prev_assignment_set_override: prev_override,
    }
}

/// Динамически загружает `GetLogicalProcessorInformationEx` из `kernel32.dll` и возвращает
/// отсортированные первичные маски физических ядер группы 0 (либо `Err("multi_group")` на `> 64` потоках).
#[cfg(target_os = "windows")]
pub fn detect_group0_physical_core_masks_native() -> Result<Vec<u64>, String> {
    type FnGetLogicalProcessorInformationEx = unsafe extern "system" fn(
        relationship_type: u32,
        buffer: *mut u8,
        returned_length: *mut u32,
    ) -> i32;

    let hmod = unsafe { win32::GetModuleHandleA(b"kernel32.dll\0".as_ptr()) };
    if hmod.is_null() {
        return Err("kernel32_not_loaded".to_string());
    }
    let proc_addr = unsafe {
        win32::GetProcAddress(hmod, b"GetLogicalProcessorInformationEx\0".as_ptr())
    };
    if proc_addr.is_null() {
        return Err("GetLogicalProcessorInformationEx_missing".to_string());
    }
    let get_info_ex: FnGetLogicalProcessorInformationEx =
        unsafe { std::mem::transmute(proc_addr) };

    let mut byte_len = 0u32;
    let first_rc =
        unsafe { get_info_ex(win32::RELATION_ALL, std::ptr::null_mut(), &mut byte_len) };
    let first_err = unsafe { win32::GetLastError() };
    if first_rc != 0 || byte_len == 0 || first_err != win32::ERROR_INSUFFICIENT_BUFFER {
        if byte_len == 0 {
            return Err(format!("probe_len_failed:{first_err}"));
        }
    }

    // Выделяем выровненный по 8 байт буфер (Vec<u64>).
    let u64_words = (byte_len as usize).div_ceil(8) + 8;
    let mut aligned_buf = vec![0u64; u64_words];
    let mut actual_len = (u64_words * 8) as u32;
    let ok = unsafe {
        get_info_ex(
            win32::RELATION_ALL,
            aligned_buf.as_mut_ptr().cast::<u8>(),
            &mut actual_len,
        )
    };
    if ok == 0 {
        let err = unsafe { win32::GetLastError() };
        return Err(format!("query_failed:{err}"));
    }

    let raw_bytes = unsafe {
        std::slice::from_raw_parts(
            aligned_buf.as_ptr().cast::<u8>(),
            (actual_len as usize).min(u64_words * 8),
        )
    };
    parse_logical_processor_info_ex_group0(raw_bytes, std::mem::size_of::<usize>())
        .map_err(str::to_string)
}

/// Сканирует `HKLM\SYSTEM\CurrentControlSet\Enum\PCI\<HardwareKey>\<InstanceKey>` и отбирает
/// физически присутствующие на шине (`\Control` существует, активный драйвер `Service`) устройства:
/// основную GPU, контроллеры USB xHCI, физические игровые NIC и контроллеры NVMe.
#[cfg(target_os = "windows")]
pub fn discover_irq_pci_devices_native() -> Vec<DiscoveredIrqPciDevice> {
    let Some(hpci) = open_hklm_key(
        r"SYSTEM\CurrentControlSet\Enum\PCI",
        win32::KEY_ENUMERATE_SUB_KEYS,
    ) else {
        return Vec::new();
    };

    let mut best_gpu: Option<(u32, DiscoveredIrqPciDevice)> = None;
    let mut usb_devices = Vec::new();
    let mut nic_devices = Vec::new();
    let mut nvme_devices = Vec::new();

    let mut hw_keys = enum_hkey_subkeys(hpci);
    hw_keys.sort_by_key(|s| s.to_ascii_uppercase());

    for hw_key in hw_keys {
        let hw_rel = format!(r"SYSTEM\CurrentControlSet\Enum\PCI\{hw_key}");
        let Some(hhw) = open_hklm_key(&hw_rel, win32::KEY_ENUMERATE_SUB_KEYS) else {
            continue;
        };
        let mut inst_keys = enum_hkey_subkeys(hhw);
        inst_keys.sort_by_key(|s| s.to_ascii_uppercase());

        for inst_key in inst_keys {
            let inst_rel = format!(r"{hw_rel}\{inst_key}");
            if !is_safe_pci_instance_path(&inst_rel) {
                continue;
            }

            // Волатильная подключ `\Control` создаётся ядром PnP только для реально подключённых устройств.
            let ctrl_rel = format!(r"{inst_rel}\Control");
            let active_service_from_ctrl = if let Some(hctrl) =
                open_hklm_key(&ctrl_rel, win32::KEY_QUERY_VALUE)
            {
                let active_svc = read_hkey_str(hctrl, "ActiveService");
                unsafe {
                    win32::RegCloseKey(hctrl);
                }
                active_svc
            } else {
                continue;
            };

            let Some(hinst) = open_hklm_key(&inst_rel, win32::KEY_QUERY_VALUE) else {
                continue;
            };

            let class_guid = read_hkey_str(hinst, "ClassGUID")
                .unwrap_or_default()
                .trim()
                .to_string();
            let service = read_hkey_str(hinst, "Service")
                .filter(|s| !s.trim().is_empty())
                .or(active_service_from_ctrl)
                .unwrap_or_default()
                .trim()
                .to_string();

            if class_guid.is_empty() || service.is_empty() {
                unsafe {
                    win32::RegCloseKey(hinst);
                }
                continue;
            }

            let raw_friendly = read_hkey_str(hinst, "FriendlyName").unwrap_or_default();
            let raw_desc = read_hkey_str(hinst, "DeviceDesc").unwrap_or_default();
            let chosen_raw = if !raw_friendly.trim().is_empty() {
                &raw_friendly
            } else if !raw_desc.trim().is_empty() {
                &raw_desc
            } else {
                &hw_key
            };
            let clean_desc = clean_pnp_device_desc(chosen_raw);

            if class_guid.eq_ignore_ascii_case(PCI_DISPLAY_CLASS_GUID) {
                if let Some(score) = score_primary_gpu_candidate(&hw_key, &clean_desc, &service) {
                    let cand = DiscoveredIrqPciDevice {
                        device_instance_path: inst_rel.clone(),
                        hardware_id_key: hw_key.clone(),
                        device_desc: clean_desc,
                        service,
                        role: IrqDeviceRole::Gpu,
                    };
                    let replace = match &best_gpu {
                        None => true,
                        Some((best_score, _)) => score > *best_score,
                    };
                    if replace {
                        best_gpu = Some((score, cand));
                    }
                }
            } else if class_guid.eq_ignore_ascii_case(PCI_USB_CLASS_GUID) {
                let compat_ids = read_hkey_multi_sz(hinst, "CompatibleIDs");
                let hw_ids = read_hkey_multi_sz(hinst, "HardwareID");
                if is_matching_usb_xhci(&service, &compat_ids, &hw_ids) {
                    usb_devices.push(DiscoveredIrqPciDevice {
                        device_instance_path: inst_rel.clone(),
                        hardware_id_key: hw_key.clone(),
                        device_desc: clean_desc,
                        service,
                        role: IrqDeviceRole::UsbXhci,
                    });
                }
            } else if class_guid.eq_ignore_ascii_case(PCI_NET_CLASS_GUID) {
                let clean_raw_desc = clean_pnp_device_desc(&raw_desc);
                if is_matching_physical_gaming_nic(&service, &clean_desc, &clean_raw_desc) {
                    nic_devices.push(DiscoveredIrqPciDevice {
                        device_instance_path: inst_rel.clone(),
                        hardware_id_key: hw_key.clone(),
                        device_desc: clean_desc,
                        service,
                        role: IrqDeviceRole::NetworkNic,
                    });
                }
            } else if class_guid.eq_ignore_ascii_case(PCI_STORAGE_CLASS_GUID)
                && is_matching_nvme_service(&service)
            {
                nvme_devices.push(DiscoveredIrqPciDevice {
                    device_instance_path: inst_rel.clone(),
                    hardware_id_key: hw_key.clone(),
                    device_desc: clean_desc,
                    service,
                    role: IrqDeviceRole::NvmeStorage,
                });
            }

            unsafe {
                win32::RegCloseKey(hinst);
            }
        }

        unsafe {
            win32::RegCloseKey(hhw);
        }
    }

    unsafe {
        win32::RegCloseKey(hpci);
    }

    let mut out = Vec::new();
    if let Some((_, gpu)) = best_gpu {
        out.push(gpu);
    }
    out.extend(usb_devices);
    out.extend(nic_devices);
    out.extend(nvme_devices);
    out
}

/// Читает снимок текущих настроек `Interrupt Management\Affinity Policy` для целевых PCI-устройств
/// без внесения изменений в реестр.
#[cfg(target_os = "windows")]
pub fn snapshot_irq_affinity_native() -> Vec<IrqAffinitySnapshotEntry> {
    let Ok(core_masks) = detect_group0_physical_core_masks_native() else {
        return Vec::new();
    };
    let Some(plan) = plan_irq_core_masks(&core_masks) else {
        return Vec::new();
    };
    let devices = discover_irq_pci_devices_native();
    let mut out = Vec::with_capacity(devices.len());
    for dev in &devices {
        let Some(mask) = plan.mask_for_role(dev.role) else {
            continue;
        };
        out.push(snapshot_single_device_affinity(dev, mask));
    }
    out
}

/// Снимает исходные значения `Affinity Policy` и применяет `DevicePolicy = 4`
/// (`IrqPolicySpecifiedProcessors`) + `AssignmentSetOverride` к целевым PCI-устройствам.
#[cfg(target_os = "windows")]
pub fn apply_irq_affinity_gaming_native(
    lang: AppLanguage,
) -> (Vec<IrqAffinitySnapshotEntry>, ActionResult) {
    apply_irq_affinity_with_baseline_native(&[], lang)
}

/// Применяет `DevicePolicy = 4` + `AssignmentSetOverride` к целевым PCI-устройствам,
/// строго сохраняя предзахваченный `baseline` (`had_affinity_policy_key`, `prev_device_policy`,
/// `prev_assignment_set_override`), чтобы промежуточные мутации (`kernel_power_gpu` и др.)
/// или повторный вызов `Enable` не отравляли исходный снимок отката.
#[cfg(target_os = "windows")]
pub fn apply_irq_affinity_with_baseline_native(
    baseline: &[IrqAffinitySnapshotEntry],
    lang: AppLanguage,
) -> (Vec<IrqAffinitySnapshotEntry>, ActionResult) {
    let core_masks = match detect_group0_physical_core_masks_native() {
        Ok(masks) => masks,
        Err(reason) if reason == "multi_group" => {
            let msg = tr(
                lang,
                "IRQ affinity pinning skipped: multi-group (>64 threads) CPU topology keeps default Windows routing.",
                "Привязка IRQ пропущена: на мульти-групповом CPU (>64 потоков) сохранена штатная маршрутизация Windows.",
            )
            .to_string();
            return (
                baseline.to_vec(),
                ActionResult {
                    success: true,
                    message: msg.clone(),
                    log_entries: vec![("info".to_string(), msg)],
                },
            );
        }
        Err(err) => {
            let msg = match lang {
                AppLanguage::En => format!("Unable to query CPU core topology for IRQ pinning ({err})."),
                AppLanguage::Ru => format!("Не удалось определить топологию ядер CPU для IRQ Affinity ({err})."),
            };
            return (
                baseline.to_vec(),
                ActionResult {
                    success: false,
                    message: msg.clone(),
                    log_entries: vec![("warn".to_string(), msg)],
                },
            );
        }
    };

    let Some(plan) = plan_irq_core_masks(&core_masks) else {
        let msg = tr(
            lang,
            "IRQ affinity pinning skipped: fewer than 4 physical cores detected.",
            "Привязка IRQ пропущена: обнаружено менее 4 физических ядер.",
        )
        .to_string();
        return (
            baseline.to_vec(),
            ActionResult {
                success: true,
                message: msg.clone(),
                log_entries: vec![("info".to_string(), msg)],
            },
        );
    };

    let devices = discover_irq_pci_devices_native();
    let targets: Vec<(DiscoveredIrqPciDevice, u64)> = devices
        .into_iter()
        .filter_map(|d| plan.mask_for_role(d.role).map(|m| (d, m)))
        .collect();

    if targets.is_empty() {
        let msg = tr(
            lang,
            "No eligible PCI GPU/xHCI/NIC/NVMe devices found for IRQ pinning.",
            "Не найдено подходящих PCI-устройств (GPU/xHCI/NIC/NVMe) для привязки IRQ.",
        )
        .to_string();
        return (
            baseline.to_vec(),
            ActionResult {
                success: true,
                message: msg.clone(),
                log_entries: vec![("warn".to_string(), msg)],
            },
        );
    }

    let mut snapshots = Vec::with_capacity(targets.len());
    let mut logs = Vec::new();
    let mut applied_count = 0usize;
    let mut failed_count = 0usize;

    for (dev, mask) in &targets {
        if !is_safe_pci_instance_path(&dev.device_instance_path) {
            continue;
        }
        // Если устройство уже есть в предзахваченном baseline, строго сохраняем его исходные поля;
        // снимок с живого реестра снимается только для новых устройств и строго ДО записи.
        let snap_entry = if let Some(existing) = baseline.iter().find(|entry| {
            entry
                .device_instance_path
                .eq_ignore_ascii_case(&dev.device_instance_path)
        }) {
            resolve_irq_entry_with_baseline(
                baseline,
                IrqAffinitySnapshotEntry {
                    device_instance_path: dev.device_instance_path.clone(),
                    device_desc: dev.device_desc.clone(),
                    role: dev.role.as_str().to_string(),
                    assigned_mask_hex: format_mask_hex(*mask),
                    had_affinity_policy_key: existing.had_affinity_policy_key,
                    prev_device_policy: existing.prev_device_policy,
                    prev_assignment_set_override: existing.prev_assignment_set_override.clone(),
                },
            )
        } else {
            snapshot_single_device_affinity(dev, *mask)
        };
        let ap_rel = affinity_policy_subkey(&dev.device_instance_path);

        let hap = match create_hklm_key(&ap_rel, win32::KEY_SET_VALUE | win32::KEY_QUERY_VALUE) {
            Ok(h) => h,
            Err(rc) => {
                failed_count += 1;
                let warn_msg = match lang {
                    AppLanguage::En => format!(
                        "IRQ Affinity: access denied or error ({rc}) opening [{}] {}.",
                        dev.role.short_label(lang),
                        dev.device_desc
                    ),
                    AppLanguage::Ru => format!(
                        "IRQ Affinity: ошибка доступа ({rc}) к [{}] {}.",
                        dev.role.short_label(lang),
                        dev.device_desc
                    ),
                };
                logs.push(("warn".to_string(), warn_msg));
                continue;
            }
        };

        // Подключ открыт/создан — фиксируем снимок в списке отката до записи параметров.
        snapshots.push(snap_entry);

        let override_bytes = encode_kaffinity_le_bytes(*mask);
        let ok_pol = write_hkey_dword(hap, "DevicePolicy", IRQ_DEVICE_POLICY_SPECIFIED_PROCESSORS);
        let ok_mask = write_hkey_binary(hap, "AssignmentSetOverride", &override_bytes);
        unsafe {
            win32::RegCloseKey(hap);
        }

        if ok_pol && ok_mask {
            applied_count += 1;
            let info_msg = match lang {
                AppLanguage::En => format!(
                    "IRQ Affinity pinned [{}] {} -> mask {} (DevicePolicy=4).",
                    dev.role.short_label(lang),
                    dev.device_desc,
                    format_mask_hex(*mask)
                ),
                AppLanguage::Ru => format!(
                    "IRQ Affinity назначен [{}] {} -> маска {} (DevicePolicy=4).",
                    dev.role.short_label(lang),
                    dev.device_desc,
                    format_mask_hex(*mask)
                ),
            };
            logs.push(("info".to_string(), info_msg));
        } else {
            failed_count += 1;
            let err_msg = match lang {
                AppLanguage::En => format!(
                    "IRQ Affinity partial write failure on [{}] {}.",
                    dev.role.short_label(lang),
                    dev.device_desc
                ),
                AppLanguage::Ru => format!(
                    "IRQ Affinity: не удалось записать параметры для [{}] {}.",
                    dev.role.short_label(lang),
                    dev.device_desc
                ),
            };
            logs.push(("warn".to_string(), err_msg));
        }
    }

    let merged_snapshots = merge_irq_affinity_with_baseline(baseline, snapshots);

    if applied_count == 0 && failed_count > 0 {
        let msg = tr(
            lang,
            "Failed to apply PCI IRQ affinity policy (Administrator elevation required).",
            "Не удалось применить политику IRQ Affinity (требуются права Администратора).",
        )
        .to_string();
        logs.push(("error".to_string(), msg.clone()));
        return (
            merged_snapshots,
            ActionResult {
                success: false,
                message: msg,
                log_entries: logs,
            },
        );
    }

    let summary = match lang {
        AppLanguage::En => format!(
            "Pinned IRQ affinity (DevicePolicy=4) across distinct non-Core-0 cores for {applied_count} PCI device(s) (effective after driver reload/reboot)."
        ),
        AppLanguage::Ru => format!(
            "Назначена привязка прерываний (DevicePolicy=4) вне Ядра 0 для {applied_count} PCI-устройств (вступает в силу после перезагрузки/перезапуска драйвера)."
        ),
    };
    logs.push(("success".to_string(), summary.clone()));
    (
        merged_snapshots,
        ActionResult {
            success: true,
            message: summary,
            log_entries: logs,
        },
    )
}

/// Восстанавливает исходное состояние `Interrupt Management\Affinity Policy` по снимку из `active_state.json`.
#[cfg(target_os = "windows")]
pub fn restore_irq_affinity_native(
    entries: &[IrqAffinitySnapshotEntry],
    lang: AppLanguage,
) -> ActionResult {
    if entries.is_empty() {
        return ActionResult {
            success: true,
            message: tr(
                lang,
                "No PCI IRQ affinity overrides to restore.",
                "Нет переопределений IRQ Affinity для восстановления.",
            )
            .to_string(),
            log_entries: Vec::new(),
        };
    }

    let mut restored_count = 0usize;
    let mut skipped_invalid = 0usize;
    let mut failed_count = 0usize;
    let mut logs = Vec::new();

    for entry in entries {
        if !is_safe_pci_instance_path(&entry.device_instance_path) {
            skipped_invalid += 1;
            let warn_msg = match lang {
                AppLanguage::En => format!(
                    "Skipped unsafe PCI device path during IRQ restore: {}",
                    entry.device_instance_path
                ),
                AppLanguage::Ru => format!(
                    "Пропущен небезопасный путь PCI-устройства при откате IRQ: {}",
                    entry.device_instance_path
                ),
            };
            logs.push(("warn".to_string(), warn_msg));
            continue;
        }

        let ap_rel = affinity_policy_subkey(&entry.device_instance_path);

        if entry.had_affinity_policy_key {
            let hap = match create_hklm_key(&ap_rel, win32::KEY_SET_VALUE) {
                Ok(h) => h,
                Err(_) => {
                    failed_count += 1;
                    continue;
                }
            };
            let ok_pol = if let Some(prev_pol) = entry.prev_device_policy {
                write_hkey_dword(hap, "DevicePolicy", prev_pol)
            } else {
                delete_hkey_value(hap, "DevicePolicy");
                true
            };
            let ok_mask = if let Some(ref prev_bytes) = entry.prev_assignment_set_override {
                write_hkey_binary(hap, "AssignmentSetOverride", prev_bytes)
            } else {
                delete_hkey_value(hap, "AssignmentSetOverride");
                true
            };
            unsafe {
                win32::RegCloseKey(hap);
            }
            if ok_pol && ok_mask {
                restored_count += 1;
            } else {
                failed_count += 1;
            }
        } else {
            match open_hklm_key_rc(&ap_rel, win32::KEY_SET_VALUE) {
                Ok(hap) => {
                    let ok_pol = if let Some(prev_pol) = entry.prev_device_policy {
                        write_hkey_dword(hap, "DevicePolicy", prev_pol)
                    } else {
                        delete_hkey_value(hap, "DevicePolicy");
                        true
                    };
                    let ok_mask = if let Some(ref prev_bytes) = entry.prev_assignment_set_override {
                        write_hkey_binary(hap, "AssignmentSetOverride", prev_bytes)
                    } else {
                        delete_hkey_value(hap, "AssignmentSetOverride");
                        true
                    };
                    unsafe {
                        win32::RegCloseKey(hap);
                    }
                    if !ok_pol || !ok_mask {
                        failed_count += 1;
                        continue;
                    }
                    if entry.prev_device_policy.is_none()
                        && entry.prev_assignment_set_override.is_none()
                        && is_hklm_subkey_completely_empty(&ap_rel)
                    {
                        let wide = win32::to_wide(&ap_rel);
                        unsafe {
                            let _ = win32::RegDeleteKeyExW(
                                win32::HKEY_LOCAL_MACHINE,
                                wide.as_ptr(),
                                win32::KEY_WOW64_64KEY,
                                0,
                            );
                        }
                    }
                    restored_count += 1;
                }
                Err(rc) if rc == win32::ERROR_FILE_NOT_FOUND => {
                    restored_count += 1;
                }
                Err(rc) => {
                    failed_count += 1;
                    logs.push((
                        "warn".to_string(),
                        match lang {
                            AppLanguage::En => format!(
                                "Failed to open IRQ Affinity Policy for {} (Win32 error {rc}).",
                                entry.device_desc
                            ),
                            AppLanguage::Ru => format!(
                                "Не удалось открыть Affinity Policy для {} (ошибка Win32 {rc}).",
                                entry.device_desc
                            ),
                        },
                    ));
                }
            }
        }
    }

    let ok = failed_count == 0;
    let message = match lang {
        AppLanguage::En => {
            if ok {
                format!(
                    "Restored default PCI IRQ affinity policy for {restored_count} device(s){}.",
                    if skipped_invalid > 0 {
                        format!(" ({skipped_invalid} invalid skipped)")
                    } else {
                        String::new()
                    }
                )
            } else {
                format!(
                    "PCI IRQ affinity restore completed with {failed_count} error(s) ({restored_count} restored)."
                )
            }
        }
        AppLanguage::Ru => {
            if ok {
                format!(
                    "Восстановлена штатная политика IRQ Affinity для {restored_count} PCI-устройств{}.",
                    if skipped_invalid > 0 {
                        format!(" (пропущено некорректных: {skipped_invalid})")
                    } else {
                        String::new()
                    }
                )
            } else {
                format!(
                    "Откат IRQ Affinity завершён с ошибками: {failed_count} (восстановлено: {restored_count})."
                )
            }
        }
    };
    logs.push((
        if ok {
            "success".to_string()
        } else {
            "warn".to_string()
        },
        message.clone(),
    ));
    ActionResult {
        success: ok,
        message,
        log_entries: logs,
    }
}

/// Строит живую сводку плана распределения IRQ по физическим ядрам текущей машины (или демо-стенда).
#[cfg(target_os = "windows")]
pub fn preview_irq_layout_summary(lang: AppLanguage) -> String {
    if is_demo_mode() {
        return build_demo_irq_layout_summary(lang);
    }
    match detect_group0_physical_core_masks_native() {
        Ok(masks) => {
            let Some(plan) = plan_irq_core_masks(&masks) else {
                return tr(
                    lang,
                    "Skipped (< 4 physical cores — keeping default Windows IRQ routing)",
                    "Пропущено (< 4 физических ядер — сохранена штатная маршрутизация IRQ)",
                )
                .to_string();
            };
            let pinned_count = discover_irq_pci_devices_native()
                .into_iter()
                .filter(|d| plan.mask_for_role(d.role).is_some())
                .count();
            format_irq_plan_summary(&plan, Some(pinned_count), lang)
        }
        Err(reason) if reason == "multi_group" => tr(
            lang,
            "Skipped (> 64 threads multi-group topology — keeping default IRQ routing)",
            "Пропущено (> 64 потоков / мульти-группа — сохранена штатная маршрутизация IRQ)",
        )
        .to_string(),
        Err(_) => tr(
            lang,
            "CPU topology unavailable — keeping default Windows IRQ routing",
            "Топология CPU недоступна — сохранена штатная маршрутизация IRQ",
        )
        .to_string(),
    }
}

// ---------------------------------------------------------------------------
// Non-Windows stubs
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
pub fn detect_group0_physical_core_masks_native() -> Result<Vec<u64>, String> {
    Err("unsupported_platform".to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn discover_irq_pci_devices_native() -> Vec<DiscoveredIrqPciDevice> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_irq_affinity_native() -> Vec<IrqAffinitySnapshotEntry> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn apply_irq_affinity_with_baseline_native(
    baseline: &[IrqAffinitySnapshotEntry],
    lang: AppLanguage,
) -> (Vec<IrqAffinitySnapshotEntry>, ActionResult) {
    let msg = tr(
        lang,
        "PCI IRQ affinity pinning is only supported on Windows.",
        "Привязка прерываний PCI IRQ поддерживается только в Windows.",
    )
    .to_string();
    (
        baseline.to_vec(),
        ActionResult {
            success: false,
            message: msg,
            log_entries: Vec::new(),
        },
    )
}

#[cfg(not(target_os = "windows"))]
pub fn apply_irq_affinity_gaming_native(
    lang: AppLanguage,
) -> (Vec<IrqAffinitySnapshotEntry>, ActionResult) {
    apply_irq_affinity_with_baseline_native(&[], lang)
}

#[cfg(not(target_os = "windows"))]
pub fn restore_irq_affinity_native(
    _entries: &[IrqAffinitySnapshotEntry],
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: true,
        message: tr(
            lang,
            "No PCI IRQ affinity changes on non-Windows host.",
            "На не-Windows платформе изменения IRQ Affinity отсутствуют.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn preview_irq_layout_summary(lang: AppLanguage) -> String {
    build_demo_irq_layout_summary(lang)
}

// ---------------------------------------------------------------------------
// Pure-logic & read-only native unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_irq_planner_across_core_counts_and_core0_exclusion() {
        // < 4 physical cores -> safely skipped (None)
        assert_eq!(plan_irq_core_masks(&[]), None);
        assert_eq!(plan_irq_core_masks(&[0x1]), None);
        assert_eq!(plan_irq_core_masks(&[0x1, 0x4]), None);
        assert_eq!(plan_irq_core_masks(&[0x1, 0x4, 0x10]), None);

        // 4C/8T (SMT masks stripped, NVMe skipped so GPU/USB/NIC keep exclusive physical cores)
        let plan_4c = plan_irq_core_masks(&[0x1, 0x4, 0x10, 0x40]).expect("4-core plan");
        assert_eq!(plan_4c.physical_core_count, 4);
        assert_eq!(plan_4c.excluded_core0_mask, 0x1);
        assert_eq!(plan_4c.gpu_mask, 0x4);
        assert_eq!(plan_4c.usb_xhci_mask, 0x10);
        assert_eq!(plan_4c.nic_mask, 0x40);
        assert_eq!(plan_4c.nvme_mask, None);
        assert_eq!(plan_4c.mask_for_role(IrqDeviceRole::NvmeStorage), None);

        // 5 physical cores -> NVMe gets Core 4
        let plan_5c = plan_irq_core_masks(&[0x1, 0x4, 0x10, 0x40, 0x100]).expect("5-core plan");
        assert_eq!(plan_5c.nvme_mask, Some(0x100));

        // 6C/12T Ryzen 5 5600X primary masks: [0x1, 0x4, 0x10, 0x40, 0x100, 0x400]
        let plan_5600x =
            plan_irq_core_masks(&[0x1, 0x4, 0x10, 0x40, 0x100, 0x400]).expect("6-core 5600X plan");
        assert_eq!(plan_5600x.physical_core_count, 6);
        assert_eq!(plan_5600x.gpu_mask, 0x4);
        assert_eq!(plan_5600x.usb_xhci_mask, 0x10);
        assert_eq!(plan_5600x.nic_mask, 0x40);
        assert_eq!(plan_5600x.nvme_mask, Some(0x100));

        // 8C/16T Ryzen 7 7800X3D primary masks
        let plan_8c = plan_irq_core_masks(&[0x1, 0x4, 0x10, 0x40, 0x100, 0x400, 0x1000, 0x4000])
            .expect("8-core plan");
        assert_eq!(plan_8c.physical_core_count, 8);
        assert_eq!(plan_8c.gpu_mask, 0x4);
        assert_eq!(plan_8c.usb_xhci_mask, 0x10);
        assert_eq!(plan_8c.nic_mask, 0x40);
        assert_eq!(plan_8c.nvme_mask, Some(0x100));

        // Invariant: Core 0 never used, every assigned mask is single-thread (non-SMT) and distinct
        let assigned = [
            plan_5600x.gpu_mask,
            plan_5600x.usb_xhci_mask,
            plan_5600x.nic_mask,
            plan_5600x.nvme_mask.unwrap(),
        ];
        for (i, &m) in assigned.iter().enumerate() {
            assert_eq!(m.count_ones(), 1, "must pin to single primary thread");
            assert_eq!(m & plan_5600x.excluded_core0_mask, 0, "must never touch Core 0");
            for &other in &assigned[i + 1..] {
                assert_ne!(m, other, "roles must not share the same physical core");
            }
        }
    }

    #[test]
    fn test_smt_bit_stripping_kaffinity_encoding_and_raw_proc_info_parser() {
        // Unsorted raw SMT pairs for 6C/12T (0x3, 0xC, 0x30, 0xC0, 0x300, 0xC00) + zero/duplicates
        let raw_smt = [0xC00u64, 0x0, 0x030, 0x003, 0x300, 0x00C, 0x0C0, 0x003];
        let stripped = extract_primary_thread_masks(&raw_smt);
        assert_eq!(stripped, vec![0x1, 0x4, 0x10, 0x40, 0x100, 0x400]);

        let plan = plan_irq_core_masks(&raw_smt).expect("plan directly from raw SMT masks");
        assert_eq!(plan.gpu_mask, 0x4);
        assert_eq!(plan.usb_xhci_mask, 0x10);
        assert_eq!(plan.nic_mask, 0x40);
        assert_eq!(plan.nvme_mask, Some(0x100));

        // Duplicate SMT masks representing only 3 unique physical cores -> None
        assert_eq!(plan_irq_core_masks(&[0x3, 0x3, 0xC, 0x30]), None);

        // KAFFINITY little-endian REG_BINARY encoding
        let bytes = encode_kaffinity_le_bytes(0x100);
        assert_eq!(bytes.len(), std::mem::size_of::<usize>());
        assert_eq!(bytes[0], 0x00);
        assert_eq!(bytes[1], 0x01);
        assert!(bytes[2..].iter().all(|&b| b == 0));
        assert_eq!(decode_kaffinity_le_bytes(&bytes), 0x100);

        // Synthetic SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX binary buffer (64-bit layout: 48-byte core records)
        let build_core_rec_64 = |mask: u64, group: u16, group_count: u16| -> Vec<u8> {
            let mut rec = vec![0u8; 48];
            rec[0..4].copy_from_slice(&0u32.to_le_bytes()); // RelationProcessorCore = 0
            rec[4..8].copy_from_slice(&48u32.to_le_bytes()); // Size = 48
            rec[8] = 1; // LTP_PC_SMT
            rec[30..32].copy_from_slice(&group_count.to_le_bytes());
            rec[32..40].copy_from_slice(&mask.to_le_bytes());
            rec[40..42].copy_from_slice(&group.to_le_bytes());
            rec
        };
        let mut buf = Vec::new();
        for m in [0x3u64, 0xC, 0x30, 0xC0, 0x300, 0xC00] {
            buf.extend_from_slice(&build_core_rec_64(m, 0, 1));
        }
        assert_eq!(
            parse_logical_processor_info_ex_group0(&buf, 8),
            Ok(vec![0x1, 0x4, 0x10, 0x40, 0x100, 0x400])
        );

        // Multi-group RelationGroup record (ActiveGroupCount = 2) -> rejected safely
        let mut mg_rec = vec![0u8; 32];
        mg_rec[0..4].copy_from_slice(&4u32.to_le_bytes()); // RelationGroup = 4
        mg_rec[4..8].copy_from_slice(&32u32.to_le_bytes());
        mg_rec[8..10].copy_from_slice(&2u16.to_le_bytes());
        mg_rec[10..12].copy_from_slice(&2u16.to_le_bytes()); // ActiveGroupCount = 2
        mg_rec.extend_from_slice(&buf);
        assert_eq!(
            parse_logical_processor_info_ex_group0(&mg_rec, 8),
            Err("multi_group")
        );
    }

    #[test]
    fn test_pci_instance_path_guard_and_device_classification() {
        assert!(is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2782&SUBSYS_40D21458&REV_A1\4&1a2b3c4d&0&0008"
        ));
        assert!(is_safe_pci_instance_path(
            r"system\currentcontrolset\enum\pci\VEN_1022&DEV_149C\0000"
        ));

        // Traversal, wrong hive/bus, incomplete or extra-deep subkeys, control chars, non-ASCII prefix
        assert!(!is_safe_pci_instance_path(""));
        assert!(!is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE\..\SAM"
        ));
        assert!(!is_safe_pci_instance_path(
            r"HKLM:\SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE\Inst"
        ));
        assert!(!is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\USB\VID_1234&PID_5678\Inst"
        ));
        assert!(!is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE"
        ));
        assert!(!is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE\Inst\Device Parameters"
        ));
        assert!(!is_safe_pci_instance_path(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE/Inst"
        ));
        assert!(!is_safe_pci_instance_path(
            "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10DE\\Inst\0"
        ));
        assert!(!is_safe_pci_instance_path("€€€\\PCI\\VEN_10DE\\Inst"));
        let overlong = format!(
            r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE\{}",
            "A".repeat(320)
        );
        assert!(!is_safe_pci_instance_path(&overlong));

        // INF description cleaner
        assert_eq!(
            clean_pnp_device_desc("@oem42.inf,%nvidia_dev.2786%;NVIDIA GeForce RTX 4070 SUPER"),
            "NVIDIA GeForce RTX 4070 SUPER"
        );
        assert_eq!(
            clean_pnp_device_desc("Realtek Gaming 2.5GbE Family Controller"),
            "Realtek Gaming 2.5GbE Family Controller"
        );

        // Primary GPU scoring: discrete NVIDIA > discrete AMD > AMD iGPU > Intel iGPU; BasicDisplay rejected
        let nv_score = score_primary_gpu_candidate(
            "VEN_10DE&DEV_2786",
            "NVIDIA GeForce RTX 4070 SUPER",
            "nvlddmkm",
        )
        .unwrap();
        let amd_dgpu = score_primary_gpu_candidate(
            "VEN_1002&DEV_747E",
            "AMD Radeon RX 7800 XT",
            "amdwddmg",
        )
        .unwrap();
        let amd_igpu = score_primary_gpu_candidate(
            "VEN_1002&DEV_164E",
            "AMD Radeon(TM) Graphics",
            "amdwddmg",
        )
        .unwrap();
        let intel_igpu = score_primary_gpu_candidate(
            "VEN_8086&DEV_A780",
            "Intel(R) UHD Graphics 770",
            "igfxn",
        )
        .unwrap();
        assert!(nv_score > amd_dgpu);
        assert!(amd_dgpu > amd_igpu);
        assert!(amd_igpu > intel_igpu);
        assert_eq!(
            score_primary_gpu_candidate(
                "VEN_1414&DEV_008E",
                "Microsoft Basic Display Adapter",
                "BasicDisplay"
            ),
            None
        );

        // xHCI / NVMe / Physical NIC filters
        assert!(is_matching_usb_xhci("usbxhci", &[], &[]));
        assert!(is_matching_usb_xhci(
            "amdxhc",
            &[r"PCI\CC_0C0330".to_string()],
            &[]
        ));
        assert!(!is_matching_usb_xhci(
            "usbehci",
            &[r"PCI\CC_0C0320".to_string()],
            &[]
        ));
        assert!(is_matching_nvme_service("stornvme"));
        assert!(is_matching_nvme_service("SecNVMe"));
        assert!(!is_matching_nvme_service("storahci"));
        assert!(is_matching_physical_gaming_nic(
            "rtcx21x64",
            "Realtek Gaming 2.5GbE Family Controller",
            ""
        ));
        assert!(!is_matching_physical_gaming_nic(
            "wintun",
            "Wintun Userspace Tunnel",
            ""
        ));
        assert!(!is_matching_physical_gaming_nic(
            "vmsmp",
            "Hyper-V Virtual Ethernet Adapter",
            ""
        ));
    }

    #[test]
    fn test_snapshot_json_schema_roundtrip_and_bilingual_summaries() {
        let entries = vec![
            IrqAffinitySnapshotEntry {
                device_instance_path: r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2684\4&1a2b3c4d&0&0008"
                    .to_string(),
                device_desc: "NVIDIA GeForce RTX 4090".to_string(),
                role: IrqDeviceRole::Gpu.as_str().to_string(),
                assigned_mask_hex: "0x4".to_string(),
                had_affinity_policy_key: false,
                prev_device_policy: None,
                prev_assignment_set_override: None,
            },
            IrqAffinitySnapshotEntry {
                device_instance_path: r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_1022&DEV_149C\0001"
                    .to_string(),
                device_desc: "AMD USB 3.10 eXtensible Host Controller".to_string(),
                role: IrqDeviceRole::UsbXhci.as_str().to_string(),
                assigned_mask_hex: "0x10".to_string(),
                had_affinity_policy_key: true,
                prev_device_policy: Some(5),
                prev_assignment_set_override: Some(vec![0x02, 0, 0, 0, 0, 0, 0, 0]),
            },
        ];

        let json = serde_json::to_string_pretty(&entries).expect("serialize IRQ snapshot");
        assert!(json.contains("\"DeviceInstancePath\""));
        assert!(json.contains("\"DeviceDesc\""));
        assert!(json.contains("\"Role\""));
        assert!(json.contains("\"AssignedMaskHex\""));
        assert!(json.contains("\"HadAffinityPolicyKey\""));
        assert!(json.contains("\"PrevDevicePolicy\""));
        assert!(json.contains("\"PrevAssignmentSetOverride\""));

        let parsed: Vec<IrqAffinitySnapshotEntry> =
            serde_json::from_str(&json).expect("deserialize IRQ snapshot");
        assert_eq!(parsed, entries);
        assert_eq!(
            IrqDeviceRole::from_role_str(&parsed[0].role),
            Some(IrqDeviceRole::Gpu)
        );
        assert_eq!(
            IrqDeviceRole::from_role_str(&parsed[1].role),
            Some(IrqDeviceRole::UsbXhci)
        );

        // Minimal partial JSON resilience (missing optional fields / nulls)
        let minimal = r#"[{"DeviceInstancePath":"SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_8086&DEV_15F3\\0000","Role":"NetworkNic"}]"#;
        let min_parsed: Vec<IrqAffinitySnapshotEntry> =
            serde_json::from_str(minimal).expect("minimal JSON compat");
        assert_eq!(min_parsed.len(), 1);
        assert!(!min_parsed[0].had_affinity_policy_key);
        assert_eq!(min_parsed[0].prev_device_policy, None);
        assert_eq!(min_parsed[0].prev_assignment_set_override, None);

        let demo_ru = build_demo_irq_layout_summary(AppLanguage::Ru);
        let demo_en = build_demo_irq_layout_summary(AppLanguage::En);
        assert_ne!(demo_ru, demo_en);
        assert!(demo_ru.contains("0x4") && demo_ru.contains("0x10") && demo_ru.contains("0x40") && demo_ru.contains("0x100"));
        assert!(demo_en.contains("0x4") && demo_en.contains("0x10") && demo_en.contains("0x40") && demo_en.contains("0x100"));

        #[cfg(target_os = "windows")]
        {
            // Read-only live Windows verification: never mutates registry
            let live_summary_ru = preview_irq_layout_summary(AppLanguage::Ru);
            let live_summary_en = preview_irq_layout_summary(AppLanguage::En);
            assert!(!live_summary_ru.trim().is_empty());
            assert!(!live_summary_en.trim().is_empty());
            for snap in snapshot_irq_affinity_native() {
                assert!(is_safe_pci_instance_path(&snap.device_instance_path));
                assert!(IrqDeviceRole::from_role_str(&snap.role).is_some());
            }
        }
    }

    #[test]
    fn test_irq_baseline_preservation_temp_dir() {
        let gpu_path = r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_10DE&DEV_2782\4&1a2b&0&0008";
        let usb_path = r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_1022&DEV_149C\0001";
        let nic_path = r"SYSTEM\CurrentControlSet\Enum\PCI\VEN_8086&DEV_15F3\0002";

        // Pre-mutation baseline captured before kernel_power_gpu set GPU DevicePriority=3.
        let pre_baseline = vec![
            IrqAffinitySnapshotEntry {
                device_instance_path: gpu_path.to_string(),
                device_desc: "NVIDIA GeForce RTX 4070".to_string(),
                role: IrqDeviceRole::Gpu.as_str().to_string(),
                assigned_mask_hex: "0x4".to_string(),
                had_affinity_policy_key: false,
                prev_device_policy: None,
                prev_assignment_set_override: None,
            },
            IrqAffinitySnapshotEntry {
                device_instance_path: usb_path.to_string(),
                device_desc: "AMD USB 3.10 eXtensible Host Controller".to_string(),
                role: IrqDeviceRole::UsbXhci.as_str().to_string(),
                assigned_mask_hex: "0x10".to_string(),
                had_affinity_policy_key: true,
                prev_device_policy: Some(2),
                prev_assignment_set_override: Some(vec![0x01, 0, 0, 0, 0, 0, 0, 0]),
            },
        ];

        // Poisoned post-mutation live snapshot (kernel_power_gpu created key & wrote DevicePriority=3;
        // double-Enable also sees DevicePolicy=4 on USB).
        let poisoned_live = vec![
            IrqAffinitySnapshotEntry {
                device_instance_path: gpu_path.to_string(),
                device_desc: "NVIDIA GeForce RTX 4070".to_string(),
                role: IrqDeviceRole::Gpu.as_str().to_string(),
                assigned_mask_hex: "0x4".to_string(),
                had_affinity_policy_key: true,
                prev_device_policy: Some(3),
                prev_assignment_set_override: None,
            },
            IrqAffinitySnapshotEntry {
                device_instance_path: usb_path.to_string(),
                device_desc: "AMD USB 3.10 eXtensible Host Controller".to_string(),
                role: IrqDeviceRole::UsbXhci.as_str().to_string(),
                assigned_mask_hex: "0x10".to_string(),
                had_affinity_policy_key: true,
                prev_device_policy: Some(4),
                prev_assignment_set_override: Some(vec![0x10, 0, 0, 0, 0, 0, 0, 0]),
            },
            IrqAffinitySnapshotEntry {
                device_instance_path: nic_path.to_string(),
                device_desc: "Intel Ethernet Controller I225-V".to_string(),
                role: IrqDeviceRole::NetworkNic.as_str().to_string(),
                assigned_mask_hex: "0x40".to_string(),
                had_affinity_policy_key: false,
                prev_device_policy: None,
                prev_assignment_set_override: None,
            },
        ];

        let merged = merge_irq_affinity_with_baseline(&pre_baseline, poisoned_live);
        assert_eq!(merged.len(), 3);
        assert!(!merged[0].had_affinity_policy_key);
        assert_eq!(merged[0].prev_device_policy, None);
        assert_eq!(merged[0].prev_assignment_set_override, None);
        assert_eq!(merged[1].prev_device_policy, Some(2));
        assert_eq!(
            merged[1].prev_assignment_set_override.as_deref(),
            Some(&[0x01u8, 0, 0, 0, 0, 0, 0, 0][..])
        );
        assert_eq!(merged[2].device_instance_path, nic_path);

        // Temp-dir persistence roundtrip preserves clean baseline fields.
        let dir = std::env::temp_dir().join(format!(
            "ugm_irq_baseline_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir created");
        let snap_file = dir.join("irq_baseline.json");
        crate::backend::types::write_json_no_bom(&snap_file, &merged).expect("write json");
        let reloaded: Vec<IrqAffinitySnapshotEntry> =
            serde_json::from_str(&std::fs::read_to_string(&snap_file).expect("read json"))
                .expect("parse json");
        assert_eq!(reloaded, merged);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
