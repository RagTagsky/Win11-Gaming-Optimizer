use crate::themes::AppLanguage;

const HKEY_CURRENT_USER: usize = 0x80000001;
const HKEY_LOCAL_MACHINE: usize = 0x80000002;
const KEY_READ: u32 = 0x20019;
const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_BINARY: u32 = 3;
const REG_DWORD: u32 = 4;
const ERROR_SUCCESS: i32 = 0;
const ERROR_MORE_DATA: i32 = 234;
const REG_ENUM_MAX_NAME_CHARS: usize = 16384;

#[repr(C)]
struct MEMORYSTATUSEX {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[repr(C)]
#[allow(dead_code)]
struct SystemMemoryListInformation {
    zero_page_count: usize,
    free_page_count: usize,
    modified_page_count: usize,
    modified_no_write_page_count: usize,
    bad_page_count: usize,
    page_count_by_priority: [usize; 8],
    repurposed_pages_by_priority: [usize; 8],
    modified_page_count_page_file: usize,
}

#[repr(C)]
#[allow(dead_code)]
struct PERFORMANCE_INFORMATION {
    cb: u32,
    commit_total: usize,
    commit_limit: usize,
    commit_peak: usize,
    physical_total: usize,
    physical_available: usize,
    system_cache: usize,
    kernel_total: usize,
    kernel_paged: usize,
    kernel_nonpaged: usize,
    page_size: usize,
    handle_count: u32,
    process_count: u32,
    thread_count: u32,
}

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
#[derive(Default)]
struct PROCESS_MEMORY_COUNTERS {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SERVICE_STATUS_PROCESS {
    dw_service_type: u32,
    dw_current_state: u32,
    dw_controls_accepted: u32,
    dw_win32_exit_code: u32,
    dw_service_specific_exit_code: u32,
    dw_check_point: u32,
    dw_wait_hint: u32,
    dw_process_id: u32,
    dw_service_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ENUM_SERVICE_STATUS_PROCESSW {
    lp_service_name: *mut u16,
    lp_display_name: *mut u16,
    service_status_process: SERVICE_STATUS_PROCESS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LUID {
    low_part: u32,
    high_part: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LUID_AND_ATTRIBUTES {
    luid: LUID,
    attributes: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TOKEN_PRIVILEGES {
    privilege_count: u32,
    privileges: [LUID_AND_ATTRIBUTES; 1],
}

#[repr(C)]
struct SERVICE_DESCRIPTIONW {
    lp_description: *mut u16,
}

#[repr(C)]
struct TOKEN_USER {
    sid: *mut std::ffi::c_void,
    attributes: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WLAN_INTERFACE_INFO {
    interface_guid: [u8; 16],
    description: [u16; 256],
    is_state: u32,
}

#[repr(C)]
struct WLAN_INTERFACE_INFO_LIST {
    number_of_items: u32,
    index: u32,
    interface_info: [WLAN_INTERFACE_INFO; 1],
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
    fn RegEnumValueW(
        hKey: usize,
        dwIndex: u32,
        lpValueName: *mut u16,
        lpcchValueName: *mut u32,
        lpReserved: *const u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    fn RegEnumKeyExW(
        hKey: usize,
        dwIndex: u32,
        lpName: *mut u16,
        lpcchName: *mut u32,
        lpReserved: *const u32,
        lpClass: *mut u16,
        lpcchClass: *mut u32,
        lpftLastWriteTime: *mut std::ffi::c_void,
    ) -> i32;
    fn RegCloseKey(hKey: usize) -> i32;
    fn OpenSCManagerW(
        lpMachineName: *const u16,
        lpDatabaseName: *const u16,
        dwDesiredAccess: u32,
    ) -> usize;
    fn OpenServiceW(
        hSCManager: usize,
        lpServiceName: *const u16,
        dwDesiredAccess: u32,
    ) -> usize;
    fn QueryServiceConfig2W(
        hService: usize,
        dwInfoLevel: u32,
        lpBuffer: *mut u8,
        cbBufSize: u32,
        pcbBytesNeeded: *mut u32,
    ) -> i32;
    fn EnumServicesStatusExW(
        hSCManager: usize,
        InfoLevel: u32,
        dwServiceType: u32,
        dwServiceState: u32,
        lpServices: *mut u8,
        cbBufSize: u32,
        pcbBytesNeeded: *mut u32,
        lpServicesReturned: *mut u32,
        lpResumeHandle: *mut u32,
        pszGroupName: *const u16,
    ) -> i32;
    fn CloseServiceHandle(hSCObject: usize) -> i32;
    fn OpenProcessToken(
        ProcessHandle: isize,
        DesiredAccess: u32,
        TokenHandle: *mut isize,
    ) -> i32;
    fn GetTokenInformation(
        TokenHandle: isize,
        TokenInformationClass: u32,
        TokenInformation: *mut std::ffi::c_void,
        TokenInformationLength: u32,
        ReturnLength: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(
        Sid: *mut std::ffi::c_void,
        StringSid: *mut *mut u16,
    ) -> i32;
    fn LookupPrivilegeValueW(
        lpSystemName: *const u16,
        lpName: *const u16,
        lpLuid: *mut LUID,
    ) -> i32;
    fn AdjustTokenPrivileges(
        TokenHandle: isize,
        DisableAllPrivileges: i32,
        NewState: *const TOKEN_PRIVILEGES,
        BufferLength: u32,
        PreviousState: *mut TOKEN_PRIVILEGES,
        ReturnLength: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(lpBuffer: *mut MEMORYSTATUSEX) -> i32;
    fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
    fn Process32FirstW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
    fn Process32NextW(hSnapshot: isize, lppe: *mut PROCESSENTRY32W) -> i32;
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn TerminateProcess(hProcess: isize, uExitCode: u32) -> i32;
    fn CloseHandle(hObject: isize) -> i32;
    fn QueryFullProcessImageNameW(
        hProcess: isize,
        dwFlags: u32,
        lpExeName: *mut u16,
        lpdwSize: *mut u32,
    ) -> i32;
    fn K32GetProcessMemoryInfo(
        Process: isize,
        ppsmemCounters: *mut PROCESS_MEMORY_COUNTERS,
        cb: u32,
    ) -> i32;
    fn K32GetPerformanceInfo(
        pPerformanceInformation: *mut PERFORMANCE_INFORMATION,
        cb: u32,
    ) -> i32;
    fn GetCurrentProcess() -> isize;
    fn GetModuleHandleA(lpModuleName: *const u8) -> *mut std::ffi::c_void;
    fn LoadLibraryExW(
        lpLibFileName: *const u16,
        hFile: *mut std::ffi::c_void,
        dwFlags: u32,
    ) -> *mut std::ffi::c_void;
    fn FreeLibrary(hLibModule: *mut std::ffi::c_void) -> i32;
    fn GetProcAddress(
        hModule: *mut std::ffi::c_void,
        lpProcName: *const u8,
    ) -> *mut std::ffi::c_void;
    fn LocalFree(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
    fn CreateMutexW(
        lpMutexAttributes: *const std::ffi::c_void,
        bInitialOwner: i32,
        lpName: *const u16,
    ) -> isize;
    fn CreateEventW(
        lpEventAttributes: *const std::ffi::c_void,
        bManualReset: i32,
        bInitialState: i32,
        lpName: *const u16,
    ) -> isize;
    fn OpenEventW(
        dwDesiredAccess: u32,
        bInheritHandle: i32,
        lpName: *const u16,
    ) -> isize;
    fn SetEvent(hEvent: isize) -> i32;
    fn WaitForSingleObject(hHandle: isize, dwMilliseconds: u32) -> u32;
    fn ReleaseMutex(hMutex: isize) -> i32;
    fn GetTickCount64() -> u64;
    fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> isize;
    fn GlobalLock(h_mem: isize) -> *mut u16;
    fn GlobalUnlock(h_mem: isize) -> i32;
    fn GlobalFree(h_mem: isize) -> isize;
}

#[link(name = "version")]
extern "system" {
    fn GetFileVersionInfoSizeW(lptstrFilename: *const u16, lpdwHandle: *mut u32) -> u32;
    fn GetFileVersionInfoW(
        lptstrFilename: *const u16,
        dwHandle: u32,
        dwLen: u32,
        lpData: *mut std::ffi::c_void,
    ) -> i32;
    fn VerQueryValueW(
        pBlock: *const std::ffi::c_void,
        lpSubBlock: *const u16,
        lplpBuffer: *mut *const std::ffi::c_void,
        puLen: *mut u32,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(nIndex: i32) -> i32;
    fn IsWindowVisible(hWnd: isize) -> i32;
    fn IsIconic(hWnd: isize) -> i32;
    fn MessageBoxW(
        hWnd: isize,
        lpText: *const u16,
        lpCaption: *const u16,
        uType: u32,
    ) -> i32;
    fn OpenClipboard(h_wnd_new_owner: isize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(u_format: u32, h_mem: isize) -> isize;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: isize,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn read_reg_string_root(hkey_root: usize, subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let mut hkey: usize = 0;
        let subkey_w = to_wide(subkey);
        if RegOpenKeyExW(hkey_root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_w = to_wide(value_name);
        let mut reg_type: u32 = 0;
        let mut data_len: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut data_len,
        );
        if status != 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) || data_len < 2 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf: Vec<u16> = vec![0u16; (data_len as usize) / 2 + 1];
        let status2 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut data_len,
        );
        let _ = RegCloseKey(hkey);
        if status2 != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

pub fn read_reg_string(subkey: &str, value_name: &str) -> Option<String> {
    read_reg_string_root(HKEY_LOCAL_MACHINE, subkey, value_name)
}

pub fn read_reg_dword_root(hkey_root: usize, subkey: &str, value_name: &str) -> Option<u32> {
    unsafe {
        let mut hkey: usize = 0;
        let subkey_w = to_wide(subkey);
        if RegOpenKeyExW(hkey_root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_w = to_wide(value_name);
        let mut reg_type: u32 = 0;
        let mut val: u32 = 0;
        let mut data_len: u32 = 4;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            &mut val as *mut u32 as *mut u8,
            &mut data_len,
        );
        let _ = RegCloseKey(hkey);
        if status == 0 && reg_type == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }
}

pub fn read_reg_dword(subkey: &str, value_name: &str) -> Option<u32> {
    read_reg_dword_root(HKEY_LOCAL_MACHINE, subkey, value_name)
}

pub fn detect_cpu_name() -> Option<String> {
    read_reg_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
}

pub fn detect_gpu_name() -> Option<String> {
    let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut discrete: Option<String> = None;
    let mut integrated: Option<String> = None;
    let mut fallback: Option<String> = None;
    for idx in 0..16 {
        let sub = format!(r"{}\{:04}", base, idx);
        if let Some(desc) = read_reg_string(&sub, "DriverDesc") {
            let lower = desc.to_lowercase();
            if lower.contains("basic")
                || lower.contains("virtual")
                || lower.contains("remote")
                || lower.contains("parsec")
                || lower.contains("indirect")
            {
                continue;
            }
            let is_igpu = lower == "amd radeon(tm) graphics"
                || lower == "amd radeon graphics"
                || lower.contains("uhd graphics")
                || lower.contains("hd graphics")
                || lower.contains("iris");
            if !is_igpu
                && (lower.contains("radeon")
                    || lower.contains("geforce")
                    || lower.contains("rtx")
                    || lower.contains("gtx")
                    || lower.contains("arc"))
            {
                discrete = Some(desc);
                break;
            }
            if is_igpu && integrated.is_none() {
                integrated = Some(desc);
            } else if fallback.is_none() {
                fallback = Some(desc);
            }
        }
    }
    discrete.or(integrated).or(fallback)
}

pub fn detect_os_version_string() -> String {
    let subkey = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build_str = read_reg_string(subkey, "CurrentBuildNumber").unwrap_or_default();
    let build_num = build_str.trim().parse::<u32>().unwrap_or(0);
    let ubr = read_reg_dword(subkey, "UBR");
    let display_ver = read_reg_string(subkey, "DisplayVersion")
        .or_else(|| read_reg_string(subkey, "ReleaseId"))
        .unwrap_or_default();

    let os_family = if build_num >= 22000 {
        "Windows 11"
    } else if build_num > 0 {
        "Windows"
    } else {
        return "Windows 11".to_string();
    };

    let build_part = match ubr {
        Some(u) => format!("Build {}.{}", build_num, u),
        None => format!("Build {}", build_num),
    };

    if display_ver.trim().is_empty() {
        format!("{} ({})", os_family, build_part)
    } else {
        format!("{} {} ({})", os_family, display_ver.trim(), build_part)
    }
}

pub fn total_ram_bytes() -> Option<u64> {
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ull_total_phys > 0 {
            Some(mem.ull_total_phys)
        } else {
            None
        }
    }
}

pub fn detect_ram_gb_lang(lang: AppLanguage) -> Option<String> {
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ull_total_phys > 0 {
            let total_gb = (mem.ull_total_phys as f64) / (1024.0 * 1024.0 * 1024.0);
            let avail_gb = (mem.ull_avail_phys as f64) / (1024.0 * 1024.0 * 1024.0);
            Some(match lang {
                AppLanguage::En => format!(
                    "{:.0} GB RAM ({:.1} GB available)",
                    total_gb.round(),
                    avail_gb
                ),
                AppLanguage::Ru => format!(
                    "{:.0} ГБ ОЗУ (доступно {:.1} ГБ)",
                    total_gb.round(),
                    avail_gb
                ),
            })
        } else {
            None
        }
    }
}

pub fn detect_ram_gb() -> Option<String> {
    detect_ram_gb_lang(AppLanguage::Ru)
}

pub fn query_available_ram_mb() -> Option<u64> {
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ull_total_phys > 0 {
            Some(mem.ull_avail_phys / (1024 * 1024))
        } else {
            None
        }
    }
}

type NtQuerySystemInformationFn =
    unsafe extern "system" fn(u32, *mut std::ffi::c_void, u32, *mut u32) -> i32;

pub fn query_ram_breakdown() -> Option<super::RamBreakdown> {
    static PROFILE_PRIVILEGE_INIT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static NT_QUERY_SYS_INFO: std::sync::OnceLock<Option<NtQuerySystemInformationFn>> =
        std::sync::OnceLock::new();

    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) == 0 || mem.ull_total_phys == 0 {
            return None;
        }

        let total_mb = mem.ull_total_phys / (1024 * 1024);
        let avail_mb = mem.ull_avail_phys / (1024 * 1024);
        if total_mb == 0 {
            return None;
        }

        let _ = *PROFILE_PRIVILEGE_INIT
            .get_or_init(|| enable_privilege("SeProfileSingleProcessPrivilege"));

        let nt_query_opt = *NT_QUERY_SYS_INFO.get_or_init(|| {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
            if ntdll.is_null() {
                return None;
            }
            let fn_ptr = GetProcAddress(ntdll, b"NtQuerySystemInformation\0".as_ptr());
            if fn_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<
                    *mut std::ffi::c_void,
                    NtQuerySystemInformationFn,
                >(fn_ptr))
            }
        });

        if let Some(nt_query) = nt_query_opt {
            let mut info: SystemMemoryListInformation = std::mem::zeroed();
            let mut ret_len: u32 = 0;
            let status = nt_query(
                80,
                &mut info as *mut SystemMemoryListInformation as *mut std::ffi::c_void,
                std::mem::size_of::<SystemMemoryListInformation>() as u32,
                &mut ret_len,
            );
            if status >= 0 {
                let free_pages =
                    (info.zero_page_count as u64).saturating_add(info.free_page_count as u64);
                let free_mb = free_pages.saturating_mul(4096) / (1024 * 1024);
                let standby_pages: u64 =
                    info.page_count_by_priority.iter().map(|&p| p as u64).sum();
                let standby_mb = standby_pages.saturating_mul(4096) / (1024 * 1024);
                return Some(super::RamBreakdown::from_mb(total_mb, standby_mb, free_mb));
            }
        }

        let mut perf: PERFORMANCE_INFORMATION = std::mem::zeroed();
        perf.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        if K32GetPerformanceInfo(&mut perf, perf.cb) != 0 {
            let page_bytes = if perf.page_size > 0 {
                perf.page_size as u64
            } else {
                4096
            };
            let system_cache_mb =
                (perf.system_cache as u64).saturating_mul(page_bytes) / (1024 * 1024);
            let standby_mb = system_cache_mb.min(avail_mb);
            let free_mb = avail_mb.saturating_sub(standby_mb);
            return Some(super::RamBreakdown::from_mb(total_mb, standby_mb, free_mb));
        }

        Some(super::RamBreakdown::from_mb(total_mb, 0, avail_mb))
    }
}

pub fn is_window_visible_non_iconic(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

pub fn detect_display_summary_lang(lang: AppLanguage) -> String {
    unsafe {
        let w = GetSystemMetrics(0);
        let h = GetSystemMetrics(1);
        let mpo_override = read_reg_dword(r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode");
        let mpo_note = if mpo_override == Some(5) {
            match lang {
                AppLanguage::En => "MPO disabled",
                AppLanguage::Ru => "MPO отключён",
            }
        } else {
            match lang {
                AppLanguage::En => "MPO native (anti-flicker)",
                AppLanguage::Ru => "MPO штатный (защита от мерцания)",
            }
        };
        if w > 0 && h > 0 {
            format!("{}×{} ({})", w, h, mpo_note)
        } else {
            match lang {
                AppLanguage::En => format!("Primary display ({})", mpo_note),
                AppLanguage::Ru => format!("Основной дисплей ({})", mpo_note),
            }
        }
    }
}

pub fn detect_display_summary() -> String {
    detect_display_summary_lang(AppLanguage::Ru)
}

pub fn detect_dpc_status_lang(lang: AppLanguage) -> String {
    let threaded = read_reg_dword(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "ThreadDpcEnable",
    );
    let prio = read_reg_dword(
        r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        "Win32PrioritySeparation",
    );
    let dpc_label = match (threaded, lang) {
        (Some(0), AppLanguage::En) => "Direct DPC (not recommended)",
        (Some(0), AppLanguage::Ru) => "Прямой DPC (нерекомендуемо)",
        (_, AppLanguage::En) => "Threaded DPC (optimal)",
        (_, AppLanguage::Ru) => "Потоковый DPC (оптимально)",
    };
    if prio == Some(38) {
        match lang {
            AppLanguage::En => format!("{} · Priority 0x26", dpc_label),
            AppLanguage::Ru => format!("{} · Приоритет 0x26", dpc_label),
        }
    } else {
        dpc_label.to_string()
    }
}

pub fn detect_dpc_status() -> String {
    detect_dpc_status_lang(AppLanguage::Ru)
}

pub fn detect_mpo_status_lang(lang: AppLanguage) -> String {
    let mpo_override = read_reg_dword(r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode");
    if mpo_override == Some(5) {
        match lang {
            AppLanguage::En => "Force-disabled (OverlayTestMode = 5)".to_string(),
            AppLanguage::Ru => "Принудительно отключён (OverlayTestMode = 5)".to_string(),
        }
    } else {
        match lang {
            AppLanguage::En => "Native DWM pipeline (flicker-free)".to_string(),
            AppLanguage::Ru => "Штатный конвейер DWM (без мерцания)".to_string(),
        }
    }
}

pub fn detect_mpo_status() -> String {
    detect_mpo_status_lang(AppLanguage::Ru)
}

unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice).trim().to_string()
}

pub fn enumerate_live_services() -> std::collections::HashMap<String, (String, String, String)> {
    let mut out = std::collections::HashMap::new();
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), 0x0005);
        if scm == 0 {
            return out;
        }
        let mut bytes_needed: u32 = 0;
        let mut services_returned: u32 = 0;
        let mut resume_handle: u32 = 0;
        let _ = EnumServicesStatusExW(
            scm,
            0,
            0x30,
            0x03,
            std::ptr::null_mut(),
            0,
            &mut bytes_needed,
            &mut services_returned,
            &mut resume_handle,
            std::ptr::null(),
        );
        const ERROR_MORE_DATA: u32 = 234;
        if bytes_needed > 0 {
            let mut buf_bytes = (bytes_needed as usize)
                .saturating_add(1024)
                .clamp(4096, 4 * 1024 * 1024);
            let mut buf: Vec<u64> = vec![0u64; buf_bytes.div_ceil(8)];
            resume_handle = 0;
            for _ in 0..32 {
                services_returned = 0;
                bytes_needed = 0;
                let ok = EnumServicesStatusExW(
                    scm,
                    0,
                    0x30,
                    0x03,
                    buf.as_mut_ptr() as *mut u8,
                    (buf.len() * 8) as u32,
                    &mut bytes_needed,
                    &mut services_returned,
                    &mut resume_handle,
                    std::ptr::null(),
                );
                let err = if ok == 0 { GetLastError() } else { 0 };
                if (ok != 0 || err == ERROR_MORE_DATA) && services_returned > 0 {
                    let entries = std::slice::from_raw_parts(
                        buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                        services_returned as usize,
                    );
                    for entry in entries {
                        let name = wide_ptr_to_string(entry.lp_service_name);
                        if name.is_empty() {
                            continue;
                        }
                        let disp = wide_ptr_to_string(entry.lp_display_name);
                        let status = match entry.service_status_process.dw_current_state {
                            4 => "Running",
                            1 => "Stopped",
                            2 => "StartPending",
                            3 => "StopPending",
                            7 => "Paused",
                            _ => "Unknown",
                        }
                        .to_string();
                        out.insert(name.to_lowercase(), (name, status, disp));
                    }
                }
                if ok != 0 || err != ERROR_MORE_DATA {
                    break;
                }
                if services_returned == 0 && (bytes_needed as usize) > buf_bytes {
                    let grown = (bytes_needed as usize)
                        .saturating_add(1024)
                        .min(4 * 1024 * 1024);
                    if grown <= buf_bytes {
                        break;
                    }
                    buf_bytes = grown;
                    buf.resize(buf_bytes.div_ceil(8), 0);
                }
            }
        }
        let _ = CloseServiceHandle(scm);
    }
    out
}

pub fn read_service_start_type(service_name: &str) -> String {
    let subkey = format!(r"SYSTEM\CurrentControlSet\Services\{}", service_name);
    match read_reg_dword(&subkey, "Start") {
        Some(0 | 1 | 2) => "Automatic".to_string(),
        Some(3) => "Manual".to_string(),
        Some(4) => "Disabled".to_string(),
        _ => String::new(),
    }
}

pub fn read_service_scm_descriptions(
    names: &[String],
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if names.is_empty() {
        return out;
    }
    let mut missing: Vec<String> = Vec::new();
    if let Ok(guard) = super::SERVICE_SCM_DESC_CACHE.lock() {
        if let Some(cache) = guard.as_ref() {
            for name in names {
                let key = name.to_lowercase();
                if let Some(cached) = cache.get(&key) {
                    if let Some(text) = cached {
                        out.insert(key, text.clone());
                    }
                } else {
                    missing.push(name.clone());
                }
            }
        } else {
            missing.extend(names.iter().cloned());
        }
    } else {
        missing.extend(names.iter().cloned());
    }

    if missing.is_empty() {
        return out;
    }

    let mut newly_resolved: Vec<(String, Option<String>)> = Vec::with_capacity(missing.len());
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), 0x0001);
        if scm != 0 {
            for name in &missing {
                let key = name.to_lowercase();
                let name_w = to_wide(name);
                let svc = OpenServiceW(scm, name_w.as_ptr(), 0x0001);
                let mut resolved: Option<String> = None;
                if svc != 0 {
                    let mut needed: u32 = 0;
                    let _ = QueryServiceConfig2W(svc, 1, std::ptr::null_mut(), 0, &mut needed);
                    if needed >= std::mem::size_of::<SERVICE_DESCRIPTIONW>() as u32 && needed <= 65536 {
                        let u64_len = (needed as usize).div_ceil(8).max(1);
                        let mut buf: Vec<u64> = vec![0u64; u64_len];
                        if QueryServiceConfig2W(
                            svc,
                            1,
                            buf.as_mut_ptr() as *mut u8,
                            needed,
                            &mut needed,
                        ) != 0
                            && (needed as usize) >= std::mem::size_of::<SERVICE_DESCRIPTIONW>()
                        {
                            let sd = std::ptr::read_unaligned(buf.as_ptr() as *const SERVICE_DESCRIPTIONW);
                            if !sd.lp_description.is_null() {
                                let text = wide_ptr_to_string(sd.lp_description);
                                if !text.is_empty() && !text.starts_with('@') {
                                    resolved = Some(text);
                                }
                            }
                        }
                    }
                    let _ = CloseServiceHandle(svc);
                }
                if let Some(ref text) = resolved {
                    out.insert(key.clone(), text.clone());
                }
                newly_resolved.push((key, resolved));
            }
            let _ = CloseServiceHandle(scm);
        }
    }

    if let Ok(mut guard) = super::SERVICE_SCM_DESC_CACHE.lock() {
        let cache = guard.get_or_insert_with(std::collections::HashMap::new);
        if cache.len() > 2048 {
            cache.clear();
        }
        for (k, v) in newly_resolved {
            cache.insert(k, v);
        }
    }

    out
}

pub fn is_service_registered_in_registry(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let subkey = format!(r"SYSTEM\CurrentControlSet\Services\{}", trimmed);
    unsafe {
        let mut hkey: usize = 0;
        let subkey_w = to_wide(&subkey);
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

pub fn is_hdd_present_probe() -> bool {
    // Read-only registry probe of disk enumerator FriendlyNames (safe without admin privileges).
    let enum_key = r"SYSTEM\CurrentControlSet\Services\disk\Enum";
    if let Some(count) = read_reg_dword(enum_key, "Count") {
        let mut has_any = false;
        let mut has_non_ssd = false;
        for idx in 0..count.min(16) {
            if let Some(pnp_id) = read_reg_string(enum_key, &idx.to_string()) {
                let low = pnp_id.to_ascii_lowercase();
                if low.contains("usb") || low.contains("virtual") || low.contains("msft") {
                    continue;
                }
                has_any = true;
                if !low.contains("nvme") && !low.contains("ssd") {
                    // Check Enum\<pnp_id> FriendlyName
                    let dev_key = format!(r"SYSTEM\CurrentControlSet\Enum\{}", pnp_id);
                    let friendly = read_reg_string(&dev_key, "FriendlyName")
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let is_seagate = friendly.contains("seagate")
                        || friendly.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
                            let b = tok.as_bytes();
                            b.len() >= 4
                                && b[0] == b's'
                                && b[1] == b't'
                                && b[2].is_ascii_digit()
                                && b[3].is_ascii_digit()
                        });
                    if !friendly.contains("nvme")
                        && !friendly.contains("ssd")
                        && !friendly.contains("solid state")
                        && (friendly.contains("hdd")
                            || is_seagate
                            || friendly.contains("wdc")
                            || friendly.contains("toshiba")
                            || friendly.contains("hitachi"))
                    {
                        has_non_ssd = true;
                    }
                }
            }
        }
        return has_any && has_non_ssd;
    }
    false
}

pub fn is_current_process_elevated() -> bool {
    unsafe {
        let mut token: isize = 0;
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
            return false;
        }
        let mut elevation: u32 = 0;
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            20,
            &mut elevation as *mut u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(token);
        ok != 0 && elevation != 0
    }
}

pub fn get_current_user_sid_string() -> Result<String, String> {
    unsafe {
        let mut token: isize = 0;
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
            return Err(format!(
                "OpenProcessToken завершился с ошибкой Win32 {}",
                GetLastError()
            ));
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, 1, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 || needed > 4096 {
            let _ = CloseHandle(token);
            return Err("Не удалось определить размер TokenUser SID".to_string());
        }
        let u64_len = (needed as usize).div_ceil(8).max(1);
        let mut buf: Vec<u64> = vec![0u64; u64_len];
        if GetTokenInformation(
            token,
            1,
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            needed,
            &mut needed,
        ) == 0
        {
            let err = GetLastError();
            let _ = CloseHandle(token);
            return Err(format!("GetTokenInformation(TokenUser) ошибка Win32 {}", err));
        }
        let _ = CloseHandle(token);
        if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
            return Err("Неполный буфер TokenUser SID".to_string());
        }
        let tu = std::ptr::read_unaligned(buf.as_ptr() as *const TOKEN_USER);
        if tu.sid.is_null() {
            return Err("Пустой SID текущего пользователя".to_string());
        }
        let mut str_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(tu.sid, &mut str_ptr) == 0 || str_ptr.is_null() {
            return Err(format!(
                "ConvertSidToStringSidW ошибка Win32 {}",
                GetLastError()
            ));
        }
        let sid = wide_ptr_to_string(str_ptr);
        let _ = LocalFree(str_ptr as *mut std::ffi::c_void);
        if sid.is_empty() {
            Err("Получен пустой строковый SID".to_string())
        } else {
            Ok(sid)
        }
    }
}

pub fn read_exe_metadata(exe_path: &str) -> super::ExeMetadata {
    let trimmed_path = exe_path.trim();
    if trimmed_path.is_empty() {
        return super::ExeMetadata::default();
    }
    let cache_key = trimmed_path.to_ascii_lowercase();
    if let Ok(guard) = super::EXE_METADATA_CACHE.lock() {
        if let Some(map) = guard.as_ref() {
            if let Some(cached) = map.get(&cache_key) {
                return cached.clone();
            }
        }
    }

    let resolved = unsafe {
        let path_w = to_wide(trimmed_path);
        let mut handle: u32 = 0;
        let size = GetFileVersionInfoSizeW(path_w.as_ptr(), &mut handle);
        if size == 0 || size > 16 * 1024 * 1024 {
            super::ExeMetadata::default()
        } else {
            let mut buf: Vec<u64> = vec![0u64; (size as usize).div_ceil(8).max(1)];
            if GetFileVersionInfoW(
                path_w.as_ptr(),
                0,
                size,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
            ) == 0
            {
                super::ExeMetadata::default()
            } else {
                let mut langs: Vec<(u16, u16)> = Vec::new();
                let trans_w = to_wide(r"\VarFileInfo\Translation");
                let mut trans_ptr: *const std::ffi::c_void = std::ptr::null();
                let mut trans_len: u32 = 0;
                if VerQueryValueW(
                    buf.as_ptr() as *const std::ffi::c_void,
                    trans_w.as_ptr(),
                    &mut trans_ptr,
                    &mut trans_len,
                ) != 0
                    && !trans_ptr.is_null()
                    && trans_len >= 4
                {
                    let pair_count = (trans_len as usize / 4).min(8);
                    let base = trans_ptr as *const [u16; 2];
                    for i in 0..pair_count {
                        let [lang, cp] = std::ptr::read_unaligned(base.add(i));
                        langs.push((lang, cp));
                    }
                }
                for fallback in [
                    (0x0409, 0x04B0),
                    (0x0419, 0x04B0),
                    (0x0409, 0x04E4),
                    (0x0000, 0x04B0),
                ] {
                    if !langs.contains(&fallback) {
                        langs.push(fallback);
                    }
                }

                let query_field = |field: &str| -> Option<String> {
                    for &(lang, cp) in &langs {
                        let sub = format!(r"\StringFileInfo\{:04x}{:04x}\{}", lang, cp, field);
                        let sub_w = to_wide(&sub);
                        let mut val_ptr: *const std::ffi::c_void = std::ptr::null();
                        let mut val_len: u32 = 0;
                        if VerQueryValueW(
                            buf.as_ptr() as *const std::ffi::c_void,
                            sub_w.as_ptr(),
                            &mut val_ptr,
                            &mut val_len,
                        ) != 0
                            && !val_ptr.is_null()
                            && val_len > 1
                        {
                            let count = (val_len as usize).min(512);
                            let base = val_ptr as *const u16;
                            let mut units = Vec::with_capacity(count);
                            for i in 0..count {
                                let ch = std::ptr::read_unaligned(base.add(i));
                                if ch == 0 {
                                    break;
                                }
                                units.push(ch);
                            }
                            let s = String::from_utf16_lossy(&units).trim().to_string();
                            if !s.is_empty() {
                                return Some(s);
                            }
                        }
                    }
                    None
                };

                let file_description = query_field("FileDescription");
                let product_name = query_field("ProductName");
                let company_name = query_field("CompanyName");
                let display_name = file_description.clone().or_else(|| product_name.clone());
                super::ExeMetadata {
                    display_name,
                    file_description,
                    product_name,
                    company_name,
                }
            }
        }
    };

    if let Ok(mut guard) = super::EXE_METADATA_CACHE.lock() {
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        if map.len() > 1024 {
            map.clear();
        }
        map.insert(cache_key, resolved.clone());
    }
    resolved
}

pub fn is_wifi_connected() -> bool {
    type WlanOpenHandleFn =
        unsafe extern "system" fn(u32, *mut std::ffi::c_void, *mut u32, *mut isize) -> u32;
    type WlanEnumInterfacesFn = unsafe extern "system" fn(
        isize,
        *mut std::ffi::c_void,
        *mut *mut WLAN_INTERFACE_INFO_LIST,
    ) -> u32;
    type WlanFreeMemoryFn = unsafe extern "system" fn(*mut std::ffi::c_void);
    type WlanCloseHandleFn = unsafe extern "system" fn(isize, *mut std::ffi::c_void) -> u32;

    unsafe {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let dll_w = to_wide("wlanapi.dll");
        let lib = LoadLibraryExW(dll_w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return false;
        }
        let p_open = GetProcAddress(lib, b"WlanOpenHandle\0".as_ptr());
        let p_enum = GetProcAddress(lib, b"WlanEnumInterfaces\0".as_ptr());
        let p_free = GetProcAddress(lib, b"WlanFreeMemory\0".as_ptr());
        let p_close = GetProcAddress(lib, b"WlanCloseHandle\0".as_ptr());
        if p_open.is_null() || p_enum.is_null() || p_free.is_null() || p_close.is_null() {
            let _ = FreeLibrary(lib);
            return false;
        }
        let wlan_open: WlanOpenHandleFn = std::mem::transmute(p_open);
        let wlan_enum: WlanEnumInterfacesFn = std::mem::transmute(p_enum);
        let wlan_free: WlanFreeMemoryFn = std::mem::transmute(p_free);
        let wlan_close: WlanCloseHandleFn = std::mem::transmute(p_close);

        let mut neg_ver: u32 = 0;
        let mut client: isize = 0;
        let mut connected = false;
        if wlan_open(2, std::ptr::null_mut(), &mut neg_ver, &mut client) == 0 && client != 0 {
            let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if wlan_enum(client, std::ptr::null_mut(), &mut list_ptr) == 0
                && !list_ptr.is_null()
            {
                let count = (std::ptr::addr_of!((*list_ptr).number_of_items)
                    .read_unaligned() as usize)
                    .min(64);
                let base = std::ptr::addr_of!((*list_ptr).interface_info)
                    .cast::<WLAN_INTERFACE_INFO>();
                for i in 0..count {
                    let iface = std::ptr::read_unaligned(base.add(i));
                    if iface.is_state == 1 {
                        connected = true;
                        break;
                    }
                }
                wlan_free(list_ptr as *mut std::ffi::c_void);
            }
            let _ = wlan_close(client, std::ptr::null_mut());
        }
        let _ = FreeLibrary(lib);
        connected
    }
}

fn enum_reg_values_with<F>(
    initial_data_bytes: usize,
    max_data_bytes: usize,
    mut call: F,
) -> Vec<(String, u32, Vec<u8>)>
where
    F: FnMut(u32, &mut [u16], &mut u32, &mut u32, &mut [u8], &mut u32) -> i32,
{
    let mut out = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 260];
    let mut data_buf = vec![0u8; initial_data_bytes.max(32)];
    loop {
        let mut name_len: u32 = name_buf.len() as u32;
        let mut reg_type: u32 = 0;
        let mut data_len: u32 = data_buf.len() as u32;
        let res = call(
            index,
            &mut name_buf,
            &mut name_len,
            &mut reg_type,
            &mut data_buf,
            &mut data_len,
        );
        if res == ERROR_MORE_DATA {
            let needed = data_len as usize;
            if needed > max_data_bytes {
                index += 1;
                continue;
            }
            let mut grew = false;
            if needed > data_buf.len() {
                data_buf.resize(needed, 0);
                grew = true;
            }
            if !grew && name_buf.len() < REG_ENUM_MAX_NAME_CHARS {
                name_buf.resize((name_buf.len() * 2).min(REG_ENUM_MAX_NAME_CHARS), 0);
                grew = true;
            }
            if !grew && data_buf.len() < max_data_bytes {
                data_buf.resize((data_buf.len() * 2).min(max_data_bytes), 0);
                grew = true;
            }
            if grew {
                continue;
            }
            index += 1;
            continue;
        }
        if res != ERROR_SUCCESS {
            break;
        }
        index += 1;
        let used_name = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..used_name]);
        let used_data = (data_len as usize).min(data_buf.len());
        out.push((name, reg_type, data_buf[..used_data].to_vec()));
    }
    out
}

fn enum_reg_subkeys_with<F>(mut call: F) -> Vec<String>
where
    F: FnMut(u32, &mut [u16], &mut u32) -> i32,
{
    let mut out = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 260];
    loop {
        let mut name_len: u32 = name_buf.len() as u32;
        let res = call(index, &mut name_buf, &mut name_len);
        if res == ERROR_MORE_DATA {
            if name_buf.len() < REG_ENUM_MAX_NAME_CHARS {
                name_buf.resize((name_buf.len() * 2).min(REG_ENUM_MAX_NAME_CHARS), 0);
                continue;
            }
            index += 1;
            continue;
        }
        if res != ERROR_SUCCESS {
            break;
        }
        index += 1;
        let used = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..used])
            .trim()
            .to_string();
        if !name.is_empty() {
            out.push(name);
        }
    }
    out
}

unsafe fn enum_reg_values(
    hkey: usize,
    initial_data_bytes: usize,
    max_data_bytes: usize,
) -> Vec<(String, u32, Vec<u8>)> {
    enum_reg_values_with(
        initial_data_bytes,
        max_data_bytes,
        |index, name_buf, name_len, reg_type, data_buf, data_len| {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                name_len,
                std::ptr::null(),
                reg_type,
                data_buf.as_mut_ptr(),
                data_len,
            )
        },
    )
}

unsafe fn enum_reg_subkeys(hkey: usize) -> Vec<String> {
    enum_reg_subkeys_with(|index, name_buf, name_len| {
        RegEnumKeyExW(
            hkey,
            index,
            name_buf.as_mut_ptr(),
            name_len,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    })
}

fn read_startup_approved_map(
    hkey_root: usize,
    subkey: &str,
) -> std::collections::HashMap<String, bool> {
    let mut out = std::collections::HashMap::new();
    unsafe {
        let mut hkey: usize = 0;
        let sub_w = to_wide(subkey);
        if RegOpenKeyExW(hkey_root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return out;
        }
        for (raw_name, reg_type, data) in enum_reg_values(hkey, 32, 4096) {
            if reg_type == REG_BINARY && !data.is_empty() {
                let val_name = raw_name.trim().to_lowercase();
                if !val_name.is_empty() {
                    let enabled = (data[0] & 1) == 0;
                    out.insert(val_name, enabled);
                }
            }
        }
        let _ = RegCloseKey(hkey);
    }
    out
}

pub fn enumerate_windows_startup_raw(
) -> Vec<(String, String, String, String, String, String, bool)> {
    let mut out: Vec<(String, String, String, String, String, String, bool)> = Vec::new();

    let hkcu_run_app = read_startup_approved_map(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    );
    let hklm_run_app = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    );
    let hklm32_run_app = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
    );
    let hkcu_folder_app = read_startup_approved_map(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
    );
    let hklm_folder_app = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
    );

    let run_sources = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "hkcu_run",
            "Реестр пользователя",
            &hkcu_run_app,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "hklm_run",
            "Реестр системы",
            &hklm_run_app,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            "hklm32_run",
            "Реестр системы (32-bit)",
            &hklm32_run_app,
        ),
    ];

    for (hive, subkey, source, label, approved) in run_sources {
        unsafe {
            let mut hkey: usize = 0;
            let sub_w = to_wide(subkey);
            if RegOpenKeyExW(hive, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                continue;
            }
            for (raw_name, reg_type, data_bytes) in enum_reg_values(hkey, 2048, 32768) {
                if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
                    continue;
                }
                let name = raw_name.trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let units: Vec<u16> = data_bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                let target = String::from_utf16_lossy(&units[..end]).trim().to_string();
                let enabled = *approved.get(&name.to_lowercase()).unwrap_or(&true);
                out.push((
                    format!("{}:{}", source, name),
                    name.clone(),
                    name,
                    source.to_string(),
                    label.to_string(),
                    target,
                    enabled,
                ));
            }
            let _ = RegCloseKey(hkey);
        }
    }

    let mut folder_sources: Vec<(
        std::path::PathBuf,
        &str,
        &str,
        &std::collections::HashMap<String, bool>,
    )> = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        folder_sources.push((
            std::path::PathBuf::from(appdata)
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "startup_user",
            "Папка автозагрузки",
            &hkcu_folder_app,
        ));
    }
    if let Some(progdata) =
        std::env::var_os("ProgramData").or_else(|| std::env::var_os("ALLUSERSPROFILE"))
    {
        folder_sources.push((
            std::path::PathBuf::from(progdata)
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "startup_common",
            "Общая папка автозагрузки",
            &hklm_folder_app,
        ));
    }
    for (dir, source, label, approved) in folder_sources {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let ext_ok = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"))
                    .unwrap_or(false);
                if !ext_ok {
                    continue;
                }
                let file_name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .trim()
                    .to_string();
                if stem.is_empty() {
                    continue;
                }
                let enabled = *approved.get(&file_name.to_lowercase()).unwrap_or(&true);
                out.push((
                    format!("{}:{}", source, file_name),
                    stem,
                    file_name,
                    source.to_string(),
                    label.to_string(),
                    path.to_string_lossy().into_owned(),
                    enabled,
                ));
            }
        }
    }

    let uwp_root = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
    unsafe {
        let mut h_root: usize = 0;
        let root_w = to_wide(uwp_root);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            root_w.as_ptr(),
            0,
            KEY_READ | KEY_ENUMERATE_SUB_KEYS,
            &mut h_root,
        ) == 0
        {
            for pkg_name in enum_reg_subkeys(h_root) {
                let pkg_sub = format!(r"{}\{}", uwp_root, pkg_name);
                let pkg_sub_w = to_wide(&pkg_sub);
                let mut h_pkg: usize = 0;
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    pkg_sub_w.as_ptr(),
                    0,
                    KEY_READ | KEY_ENUMERATE_SUB_KEYS,
                    &mut h_pkg,
                ) != 0
                {
                    continue;
                }
                for task_name in enum_reg_subkeys(h_pkg) {
                    let task_sub = format!(r"{}\{}", pkg_sub, task_name);
                    if let Some(state) =
                        read_reg_dword_root(HKEY_CURRENT_USER, &task_sub, "State")
                    {
                        let pkg_base = pkg_name
                            .rsplit_once('_')
                            .map(|(prefix, _)| prefix)
                            .unwrap_or(&pkg_name);
                        let short_name = pkg_base
                            .split_once('.')
                            .map(|(_, r)| r)
                            .unwrap_or(pkg_base);
                        let rule_key = if super::is_safe_identifier(pkg_base) {
                            pkg_base.to_string()
                        } else {
                            task_name.clone()
                        };
                        let display_name = if task_name.eq_ignore_ascii_case(short_name) {
                            short_name.to_string()
                        } else {
                            format!("{} ({})", short_name, task_name)
                        };
                        out.push((
                            format!("uwp:{}:{}", pkg_name, task_name),
                            rule_key,
                            display_name,
                            "uwp".to_string(),
                            "Приложение Microsoft Store".to_string(),
                            format!("{}\\{}", pkg_name, task_name),
                            state == 2,
                        ));
                    }
                }
                let _ = RegCloseKey(h_pkg);
            }
            let _ = RegCloseKey(h_root);
        }
    }

    out
}

pub fn enumerate_running_processes_raw() -> Vec<(u32, String, String, f64)> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(0x00000002, 0);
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
                let raw_name = String::from_utf16_lossy(&entry.sz_exe_file[..end]);
                let clean_name = super::strip_exe_suffix(&raw_name).trim().to_string();
                if !clean_name.is_empty() {
                    let mut memory_mb = 0.0;
                    let mut exe_path = String::new();
                    let mut h_proc = OpenProcess(0x1010, 0, pid);
                    if h_proc == 0 {
                        h_proc = OpenProcess(0x1000, 0, pid);
                    }
                    if h_proc != 0 {
                        let mut mem: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                        if K32GetProcessMemoryInfo(h_proc, &mut mem, mem.cb) != 0 {
                            memory_mb =
                                ((mem.working_set_size as f64) / (1024.0 * 1024.0) * 10.0)
                                    .round()
                                    / 10.0;
                        }
                        let mut path_buf = [0u16; 512];
                        let mut path_len = path_buf.len() as u32;
                        if QueryFullProcessImageNameW(
                            h_proc,
                            0,
                            path_buf.as_mut_ptr(),
                            &mut path_len,
                        ) != 0
                            && path_len > 0
                        {
                            exe_path =
                                String::from_utf16_lossy(&path_buf[..(path_len as usize)])
                                    .trim()
                                    .to_string();
                        }
                        let _ = CloseHandle(h_proc);
                    }
                    out.push((pid, clean_name, exe_path, memory_mb));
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

fn enable_privilege(privilege_name: &str) -> bool {
    unsafe {
        let mut token: isize = 0;
        if OpenProcessToken(GetCurrentProcess(), 0x0028, &mut token) == 0 {
            return false;
        }
        let priv_w = to_wide(privilege_name);
        let mut luid = LUID {
            low_part: 0,
            high_part: 0,
        };
        if LookupPrivilegeValueW(std::ptr::null(), priv_w.as_ptr(), &mut luid) == 0 {
            let _ = CloseHandle(token);
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            privilege_count: 1,
            privileges: [LUID_AND_ATTRIBUTES {
                luid,
                attributes: 0x0000_0002,
            }],
        };
        let ok = AdjustTokenPrivileges(
            token,
            0,
            &tp,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let err = GetLastError();
        let _ = CloseHandle(token);
        ok != 0 && err == 0
    }
}

type NtSetSystemInformationFn =
    unsafe extern "system" fn(i32, *mut std::ffi::c_void, i32) -> i32;

pub fn clean_memory_win32_lang(lang: AppLanguage) -> Result<f64, String> {
    unsafe {
        let mut before_mem: MEMORYSTATUSEX = std::mem::zeroed();
        before_mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let before_avail = if GlobalMemoryStatusEx(&mut before_mem) != 0 {
            before_mem.ull_avail_phys
        } else {
            0
        };

        let _ = enable_privilege("SeProfileSingleProcessPrivilege");
        let _ = enable_privilege("SeIncreaseQuotaPrivilege");

        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        if ntdll.is_null() {
            return Err(match lang {
                AppLanguage::En => "Failed to acquire ntdll.dll module handle.".to_string(),
                AppLanguage::Ru => "Не удалось получить дескриптор ntdll.dll".to_string(),
            });
        }
        let fn_ptr = GetProcAddress(ntdll, b"NtSetSystemInformation\0".as_ptr());
        if fn_ptr.is_null() {
            return Err(match lang {
                AppLanguage::En => "NtSetSystemInformation was not found in ntdll.dll.".to_string(),
                AppLanguage::Ru => "Функция NtSetSystemInformation не найдена в ntdll.dll".to_string(),
            });
        }
        let nt_set: NtSetSystemInformationFn = std::mem::transmute(fn_ptr);
        let mut command: i32 = 4; // MemoryPurgeStandbyList
        let status = nt_set(
            80, // SystemMemoryListInformation
            &mut command as *mut i32 as *mut std::ffi::c_void,
            std::mem::size_of::<i32>() as i32,
        );
        if status < 0 {
            return Err(match lang {
                AppLanguage::En => format!(
                    "NtSetSystemInformation(MemoryPurgeStandbyList) rejected: NTSTATUS 0x{:08X} (administrator privileges required).",
                    status
                ),
                AppLanguage::Ru => format!(
                    "NtSetSystemInformation(MemoryPurgeStandbyList) отклонена: NTSTATUS 0x{:08X} (требуются права администратора)",
                    status
                ),
            });
        }

        let mut after_mem: MEMORYSTATUSEX = std::mem::zeroed();
        after_mem.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let after_avail = if GlobalMemoryStatusEx(&mut after_mem) != 0 {
            after_mem.ull_avail_phys
        } else {
            before_avail
        };

        let freed_bytes = after_avail.saturating_sub(before_avail);
        let freed_mb = ((freed_bytes as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
        Ok(freed_mb)
    }
}

pub fn clean_memory_win32() -> Result<f64, String> {
    clean_memory_win32_lang(AppLanguage::Ru)
}

pub fn is_service_registered(service_name: &str) -> bool {
    let subkey = format!(r"SYSTEM\CurrentControlSet\Services\{}", service_name.trim());
    read_reg_dword(&subkey, "Start").is_some()
}

fn find_running_zapret_exes() -> Vec<String> {
    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(0x0000_0002, 0);
        if snap == -1 || snap == 0 {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let raw_name = String::from_utf16_lossy(&entry.sz_exe_file[..end]);
                let name = super::strip_exe_suffix(&raw_name).trim();
                if name.eq_ignore_ascii_case("winws")
                    || name.eq_ignore_ascii_case("winws2")
                    || name.eq_ignore_ascii_case("zapret")
                {
                    let tag = format!("{}.exe", name);
                    if !found.iter().any(|x: &String| x.eq_ignore_ascii_case(&tag)) {
                        found.push(tag);
                    }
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
    found
}

pub fn detect_zapret_windivert_probe() -> (bool, Vec<String>) {
    let mut found = Vec::new();
    for svc in ["zapret", "WinDivert", "WinDivert14"] {
        if is_service_registered(svc) {
            found.push(svc.to_string());
        }
    }
    for tag in find_running_zapret_exes() {
        if !found.iter().any(|x| x.eq_ignore_ascii_case(&tag)) {
            found.push(tag);
        }
    }
    (!found.is_empty(), found)
}

pub fn detect_anticheat_probe() -> (bool, Vec<String>) {
    let mut found = Vec::new();
    for svc in [
        "vgk",
        "vgc",
        "EasyAntiCheat",
        "EasyAntiCheat_EOS",
        "BEService",
        "FACEIT",
        "FACEITService",
    ] {
        if is_service_registered(svc) {
            found.push(svc.to_string());
        }
    }
    let vbs_guard = found.iter().any(|s| {
        s.eq_ignore_ascii_case("vgk")
            || s.eq_ignore_ascii_case("vgc")
            || s.eq_ignore_ascii_case("FACEIT")
            || s.eq_ignore_ascii_case("FACEITService")
    });
    (vbs_guard, found)
}

pub fn confirm_reboot_dialog_win32_lang(lang: AppLanguage) -> bool {
    unsafe {
        let (text_s, cap_s) = match lang {
            AppLanguage::En => (
                "Reboot the computer now?\nUnsaved data in open applications may be lost.",
                "Ultra Gaming Mode — Reboot PC",
            ),
            AppLanguage::Ru => (
                "Перезагрузить компьютер сейчас?\nНесохранённые данные в открытых программах могут быть потеряны.",
                "Ultra Gaming Mode — Перезагрузка ПК",
            ),
        };
        let text = to_wide(text_s);
        let caption = to_wide(cap_s);
        let flags = 0x0004 | 0x0030 | 0x0100 | 0x1_0000 | 0x4_0000;
        MessageBoxW(0, text.as_ptr(), caption.as_ptr(), flags) == 6
    }
}

pub fn confirm_reboot_dialog_win32() -> bool {
    confirm_reboot_dialog_win32_lang(AppLanguage::Ru)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfElevationError {
    Cancelled,
    Failed(String),
}

pub fn build_elevation_arguments(raw_args: &[String]) -> String {
    let mut parts = Vec::with_capacity(raw_args.len());
    for arg in raw_args {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains([' ', '\t', '"']) {
            let escaped = trimmed.replace('"', "\\\"");
            parts.push(format!("\"{}\"", escaped));
        } else {
            parts.push(trimmed.to_string());
        }
    }
    parts.join(" ")
}

pub fn relaunch_self_elevated(
    raw_args: &[String],
    start_in_tray: bool,
    lang: AppLanguage,
) -> Result<(), SelfElevationError> {
    const ERROR_CANCELLED: u32 = 1223;
    let exe = std::env::current_exe().map_err(|e| {
        SelfElevationError::Failed(match lang {
            AppLanguage::En => format!("Failed to locate executable path: {}", e),
            AppLanguage::Ru => format!("Не удалось определить путь к приложению: {}", e),
        })
    })?;
    let cleaned = super::clean_win_path(&exe);
    let exe_str = cleaned.to_string_lossy().into_owned();
    let params = build_elevation_arguments(raw_args);
    let cwd = cleaned
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let op_w = to_wide("runas");
    let file_w = to_wide(&exe_str);
    let params_w = to_wide(&params);
    let dir_w = to_wide(&cwd);
    let show_cmd = if start_in_tray { 0 } else { 1 };

    let hinst = unsafe {
        ShellExecuteW(
            0,
            op_w.as_ptr(),
            file_w.as_ptr(),
            if params.is_empty() {
                std::ptr::null()
            } else {
                params_w.as_ptr()
            },
            if cwd.is_empty() {
                std::ptr::null()
            } else {
                dir_w.as_ptr()
            },
            show_cmd,
        )
    };

    if hinst > 32 {
        Ok(())
    } else {
        let err_code = unsafe { GetLastError() };
        if err_code == ERROR_CANCELLED || (hinst == 5 && err_code == 0) {
            return Err(SelfElevationError::Cancelled);
        }
        Err(SelfElevationError::Failed(match lang {
            AppLanguage::En => format!(
                "Administrator privileges are required to optimize Windows 11 (code {}, Win32 {}).",
                hinst, err_code
            ),
            AppLanguage::Ru => format!(
                "Для работы оптимизации Windows 11 требуются права администратора (код {}, Win32 {}).",
                hinst, err_code
            ),
        }))
    }
}

pub fn show_error_message_box(title: &str, message: &str) {
    unsafe {
        let text = to_wide(message);
        let cap = to_wide(title);
        let flags = 0x0000 | 0x0010 | 0x1_0000;
        let _ = MessageBoxW(0, text.as_ptr(), cap.as_ptr(), flags);
    }
}

pub fn query_installed_msi_product_code() -> Option<String> {
    type MsiEnumRelatedProductsWFn =
        unsafe extern "system" fn(*const u16, u32, u32, *mut u16) -> u32;
    unsafe {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let dll_w = to_wide("msi.dll");
        let h_msi = LoadLibraryExW(dll_w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if h_msi.is_null() {
            return None;
        }
        let proc = GetProcAddress(h_msi, b"MsiEnumRelatedProductsW\0".as_ptr());
        let mut found = None;
        if !proc.is_null() {
            let enum_fn: MsiEnumRelatedProductsWFn = std::mem::transmute(proc);
            let upgrade_code = to_wide("{7630B84C-95F6-58D0-8C30-969D061C38B0}");
            let mut prod_buf = [0u16; 40];
            if enum_fn(upgrade_code.as_ptr(), 0, 0, prod_buf.as_mut_ptr()) == 0 {
                let end = prod_buf.iter().position(|&c| c == 0).unwrap_or(prod_buf.len());
                let code = String::from_utf16_lossy(&prod_buf[..end]).trim().to_string();
                if !code.is_empty() {
                    found = Some(code);
                }
            }
        }
        let _ = FreeLibrary(h_msi);
        found
    }
}

pub fn acquire_single_instance_or_wake_for_mode(
    wake_existing: bool,
    demo_mode: bool,
) -> Option<isize> {
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const EVENT_MODIFY_STATE: u32 = 0x0002;
    let mutex_str = if demo_mode {
        r"Local\UltraGamingMode_Demo_v3"
    } else {
        r"Local\UltraGamingMode_SingleInstance_v3"
    };
    unsafe {
        let mutex_name = to_wide(mutex_str);
        let h_mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if h_mutex == 0 {
            let err = GetLastError();
            eprintln!("CreateMutexW failed for single-instance guard (Win32 {err})");
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h_mutex);
            if wake_existing && !demo_mode {
                let wake_name = to_wide(r"Local\UltraGamingMode_WakeWindow_v3");
                let h_wake = OpenEventW(EVENT_MODIFY_STATE, 0, wake_name.as_ptr());
                if h_wake != 0 {
                    let _ = SetEvent(h_wake);
                    let _ = CloseHandle(h_wake);
                }
            }
            return None;
        }
        Some(h_mutex)
    }
}

pub fn acquire_single_instance_or_wake(wake_existing: bool) -> Option<isize> {
    acquire_single_instance_or_wake_for_mode(wake_existing, false)
}

pub fn create_wake_event() -> isize {
    unsafe {
        let wake_name = to_wide(r"Local\UltraGamingMode_WakeWindow_v3");
        CreateEventW(std::ptr::null(), 0, 0, wake_name.as_ptr())
    }
}

pub fn wait_wake_event_ms(handle: isize, timeout_ms: u32) -> bool {
    if handle == 0 {
        std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
        return false;
    }
    unsafe { WaitForSingleObject(handle, timeout_ms) == 0 }
}

pub fn set_clipboard_unicode_text_lang(text: &str, lang: AppLanguage) -> Result<(), String> {
    const GMEM_MOVEABLE: u32 = 0x0002;
    const CF_UNICODETEXT: u32 = 13;

    unsafe {
        let mut opened = false;
        for attempt in 0..5 {
            if OpenClipboard(0) != 0 {
                opened = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
        if !opened {
            return Err(match lang {
                AppLanguage::En => "Failed to open Windows clipboard.".to_string(),
                AppLanguage::Ru => "Не удалось открыть буфер обмена Windows.".to_string(),
            });
        }

        let _ = EmptyClipboard();
        let utf16 = text
            .encode_utf16()
            .chain(std::iter::once(0u16))
            .collect::<Vec<u16>>();
        let h_mem = GlobalAlloc(GMEM_MOVEABLE, utf16.len() * std::mem::size_of::<u16>());
        if h_mem == 0 {
            let _ = CloseClipboard();
            return Err(match lang {
                AppLanguage::En => "Failed to allocate Windows clipboard memory.".to_string(),
                AppLanguage::Ru => "Не удалось выделить память для буфера обмена Windows.".to_string(),
            });
        }

        let ptr = GlobalLock(h_mem);
        if ptr.is_null() {
            let _ = GlobalFree(h_mem);
            let _ = CloseClipboard();
            return Err(match lang {
                AppLanguage::En => "Failed to lock Windows clipboard memory.".to_string(),
                AppLanguage::Ru => "Не удалось заблокировать память буфера обмена Windows.".to_string(),
            });
        }

        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(h_mem);

        if SetClipboardData(CF_UNICODETEXT, h_mem) == 0 {
            let _ = GlobalFree(h_mem);
            let _ = CloseClipboard();
            return Err(match lang {
                AppLanguage::En => "Failed to write text to Windows clipboard.".to_string(),
                AppLanguage::Ru => "Не удалось записать данные в буфер обмена Windows.".to_string(),
            });
        }

        let _ = CloseClipboard();
        Ok(())
    }
}

pub fn set_clipboard_unicode_text(text: &str) -> Result<(), String> {
    set_clipboard_unicode_text_lang(text, AppLanguage::Ru)
}

/// Returns a deterministic identifier for the current Windows boot session combining
/// kernel `PrefetchParameters\BootId` (if available) with the kernel boot Unix epoch.
pub fn current_boot_token() -> String {
    let uptime_secs = unsafe { GetTickCount64() / 1000 };
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(uptime_secs);
    let boot_epoch = now_secs.saturating_sub(uptime_secs);
    if let Some(boot_id) = read_reg_dword(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters",
        "BootId",
    ) {
        format!("boot:{boot_id}:epoch:{boot_epoch}")
    } else {
        format!("epoch:{boot_epoch}")
    }
}

/// Serializes cross-process boot/watchdog state transitions across logon triggers and GUI startup.
/// Fails closed without running `f` if the mutex cannot be created or acquired.
pub fn try_with_watchdog_boot_mutex<R, F: FnOnce() -> R>(f: F) -> Result<R, String> {
    const WAIT_OBJECT_0: u32 = 0x0000_0000;
    const WAIT_ABANDONED: u32 = 0x0000_0080;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;
    const WAIT_FAILED: u32 = 0xFFFF_FFFF;

    struct WatchdogMutexGuard {
        handle: isize,
        owned: bool,
    }
    impl Drop for WatchdogMutexGuard {
        fn drop(&mut self) {
            unsafe {
                if self.owned {
                    let _ = ReleaseMutex(self.handle);
                }
                let _ = CloseHandle(self.handle);
            }
        }
    }

    let name: Vec<u16> = "Local\\UltraGamingMode_BootWatchdog\0".encode_utf16().collect();
    unsafe {
        let h_mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h_mutex == 0 {
            return Err(format!(
                "CreateMutexW failed for watchdog boot mutex (Win32 {})",
                GetLastError()
            ));
        }
        let wait_rc = WaitForSingleObject(h_mutex, 15_000);
        if wait_rc != WAIT_OBJECT_0 && wait_rc != WAIT_ABANDONED {
            let err = if wait_rc == WAIT_FAILED {
                Some(GetLastError())
            } else {
                None
            };
            let _ = CloseHandle(h_mutex);
            return Err(match (wait_rc, err) {
                (WAIT_TIMEOUT, _) => "Timed out waiting for watchdog boot mutex".to_string(),
                (WAIT_FAILED, Some(code)) => {
                    format!("WaitForSingleObject failed for watchdog boot mutex (Win32 {code})")
                }
                _ => format!("Unexpected wait status for watchdog boot mutex: {wait_rc}"),
            });
        }
        let _guard = WatchdogMutexGuard {
            handle: h_mutex,
            owned: true,
        };
        Ok(f())
    }
}

/// Terminates running processes matching `blacklist_procs` while unconditionally protecting
/// PID <= 4, current PID, `is_protected_process_name` (OS core, shell, anti-cheats, Zapret),
/// and user `protected_procs`.
pub fn terminate_blacklisted_processes_win32(
    blacklist_procs: &[String],
    protected_procs: &[String],
) -> usize {
    use super::{is_protected_process_name, strip_exe_suffix};

    let targets: Vec<String> = blacklist_procs
        .iter()
        .map(|s| strip_exe_suffix(s).trim().to_ascii_lowercase())
        .filter(|s| {
            !s.is_empty()
                && !is_protected_process_name(s)
                && !protected_procs
                    .iter()
                    .any(|p| strip_exe_suffix(p).trim().eq_ignore_ascii_case(s))
        })
        .collect();
    if targets.is_empty() {
        return 0;
    }

    let self_pid = std::process::id();
    unsafe {
        let snap = CreateToolhelp32Snapshot(0x0000_0002, 0);
        if snap == -1 || snap == 0 {
            return 0;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut terminated = 0usize;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let pid = entry.th32_process_id;
                if pid > 4 && pid != self_pid {
                    let len = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let exe_raw = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
                    let stem = strip_exe_suffix(exe_raw.trim()).trim();
                    if !stem.is_empty()
                        && !is_protected_process_name(stem)
                        && !protected_procs
                            .iter()
                            .any(|p| strip_exe_suffix(p).trim().eq_ignore_ascii_case(stem))
                        && targets.iter().any(|t| t.eq_ignore_ascii_case(stem))
                    {
                        let h_proc = OpenProcess(0x0001, 0, pid); // PROCESS_TERMINATE
                        if h_proc != 0 {
                            if TerminateProcess(h_proc, 0) != 0 {
                                terminated += 1;
                            }
                            let _ = CloseHandle(h_proc);
                        }
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        terminated
    }
}

#[cfg(test)]
mod tests {
    use super::{enum_reg_subkeys_with, enum_reg_values_with, ERROR_MORE_DATA, ERROR_SUCCESS};

    #[test]
    fn enum_reg_subkeys_retries_same_index_on_error_more_data_and_skips_oversized() {
        const ERROR_NO_MORE_ITEMS: i32 = 259;
        let long_name: String = "K".repeat(320);
        let entries = [long_name.as_str(), "ValidAfterLong", "OversizedSentinel", "TailKey"];
        let mut seen_calls = Vec::new();

        let keys = enum_reg_subkeys_with(|index, name_buf, name_len| {
            seen_calls.push((index, name_buf.len()));
            let Some(&entry) = entries.get(index as usize) else {
                return ERROR_NO_MORE_ITEMS;
            };
            if entry == "OversizedSentinel" {
                return ERROR_MORE_DATA;
            }
            let units: Vec<u16> = entry.encode_utf16().collect();
            if name_buf.len() <= units.len() {
                return ERROR_MORE_DATA;
            }
            name_buf[..units.len()].copy_from_slice(&units);
            name_buf[units.len()] = 0;
            *name_len = units.len() as u32;
            ERROR_SUCCESS
        });

        assert_eq!(keys, vec![long_name, "ValidAfterLong".to_string(), "TailKey".to_string()]);
        assert!(seen_calls.iter().any(|&(idx, len)| idx == 0 && len == 260));
        assert!(seen_calls.iter().any(|&(idx, len)| idx == 0 && len == 520));
    }

    #[test]
    fn enum_reg_values_retries_same_index_on_error_more_data_for_name_and_data() {
        const ERROR_NO_MORE_ITEMS: i32 = 259;
        let long_name = "Val_".to_string() + &"N".repeat(300);
        let long_data = vec![0xAAu8; 900];
        let mut retries_idx0 = 0usize;

        let vals = enum_reg_values_with(32, 2048, |index, name_buf, name_len, reg_type, data_buf, data_len| {
            match index {
                0 => {
                    retries_idx0 += 1;
                    let name_u16: Vec<u16> = long_name.encode_utf16().collect();
                    if data_buf.len() < long_data.len() {
                        *data_len = long_data.len() as u32;
                        return ERROR_MORE_DATA;
                    }
                    if name_buf.len() <= name_u16.len() {
                        *data_len = data_buf.len() as u32;
                        return ERROR_MORE_DATA;
                    }
                    name_buf[..name_u16.len()].copy_from_slice(&name_u16);
                    name_buf[name_u16.len()] = 0;
                    *name_len = name_u16.len() as u32;
                    data_buf[..long_data.len()].copy_from_slice(&long_data);
                    *data_len = long_data.len() as u32;
                    *reg_type = 3;
                    ERROR_SUCCESS
                }
                1 => {
                    // Exceeds max_data_bytes (2048): skipped without blocking index 2.
                    *data_len = 8192;
                    ERROR_MORE_DATA
                }
                2 => {
                    let ok_u16: Vec<u16> = "Trailing".encode_utf16().collect();
                    name_buf[..ok_u16.len()].copy_from_slice(&ok_u16);
                    *name_len = ok_u16.len() as u32;
                    data_buf[0] = 0;
                    *data_len = 1;
                    *reg_type = 3;
                    ERROR_SUCCESS
                }
                _ => ERROR_NO_MORE_ITEMS,
            }
        });

        assert_eq!(retries_idx0, 3);
        assert_eq!(vals.len(), 2);
        assert_eq!(vals[0].0, long_name);
        assert_eq!(vals[0].2, long_data);
        assert_eq!(vals[1].0, "Trailing");
        assert_eq!(vals[1].2, vec![0]);
    }
}
