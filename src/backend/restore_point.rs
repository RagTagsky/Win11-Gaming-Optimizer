//! Точка восстановления Windows перед первым применением игрового режима (best-effort).

/// Создаёт и сразу финализирует точку восстановления Windows (`BEGIN` -> `END`).
/// Ошибки (System Restore выключен, лимит «1 точка в 24 часа», нет прав, нет `srclient.dll`) не критичны.
#[cfg(target_os = "windows")]
pub fn create_restore_point_native(description: &str) -> bool {
    #[repr(C, packed(1))]
    struct RestorePointInfoW {
        event_type: u32,
        restore_point_type: u32,
        sequence_number: i64,
        description: [u16; 256],
    }
    #[repr(C, packed(1))]
    struct StateMgrStatus {
        status: u32,
        sequence_number: i64,
    }
    #[link(name = "kernel32")]
    extern "system" {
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
    }
    type SrSetRestorePointWFn =
        unsafe extern "system" fn(*const RestorePointInfoW, *mut StateMgrStatus) -> i32;

    const BEGIN_SYSTEM_CHANGE: u32 = 100;
    const END_SYSTEM_CHANGE: u32 = 101;
    const MODIFY_SETTINGS: u32 = 12;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    // Динамическая загрузка строго из System32 (без DLL search-order hijacking).
    let dll: Vec<u16> = "srclient.dll\0".encode_utf16().collect();
    let lib = unsafe {
        LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if lib.is_null() {
        return false;
    }
    let proc = unsafe { GetProcAddress(lib, b"SRSetRestorePointW\0".as_ptr()) };
    if proc.is_null() {
        unsafe {
            let _ = FreeLibrary(lib);
        }
        return false;
    }
    // SAFETY: сигнатура `SRSetRestorePointW` совпадает с `srrestoreptapi.h` (`pack(1)`).
    let sr_set: SrSetRestorePointWFn = unsafe { std::mem::transmute(proc) };

    let mut desc = [0u16; 256];
    for (i, c) in description.encode_utf16().take(255).enumerate() {
        desc[i] = c;
    }
    let mut info = RestorePointInfoW {
        event_type: BEGIN_SYSTEM_CHANGE,
        restore_point_type: MODIFY_SETTINGS,
        sequence_number: 0,
        description: desc,
    };
    let mut status = StateMgrStatus {
        status: 0,
        sequence_number: 0,
    };

    // SAFETY: обе структуры живут на стеке на время вызовов `BEGIN` и `END`.
    let begun = unsafe { sr_set(&info, &mut status) != 0 };
    let seq = status.sequence_number;
    let ok = if begun && status.status == 0 {
        info.event_type = END_SYSTEM_CHANGE;
        info.sequence_number = seq;
        let mut end_status = StateMgrStatus {
            status: 0,
            sequence_number: 0,
        };
        unsafe { sr_set(&info, &mut end_status) != 0 && end_status.status == 0 }
    } else {
        false
    };
    unsafe {
        let _ = FreeLibrary(lib);
    }
    ok
}

#[cfg(not(target_os = "windows"))]
pub fn create_restore_point_native(_description: &str) -> bool {
    false
}
