//! Native AMD ADLX runtime GPU tuning engine.
//!
//! Dynamically loads `C:\Windows\System32\amdadlx64.dll` via `LoadLibraryExW`
//! with `LOAD_LIBRARY_SEARCH_SYSTEM32` and interacts directly through ADLX C
//! vtables. In Gaming Mode, enables Radeon Anti-Lag, disables Chill / FRTC /
//! MLAA, and raises the discrete RDNA minimum GPU clock floor to `Max - 150 MHz`
//! when safely supported. Never modifies max GPU clock, voltage, or factory
//! presets.

use std::ffi::c_void;

use serde::{Deserialize, Serialize};

use crate::backend::types::{tr, ActionResult};
use crate::themes::AppLanguage;

#[allow(non_camel_case_types)]
pub type adlx_int = i32;
#[allow(non_camel_case_types)]
pub type adlx_uint = u32;
#[allow(non_camel_case_types)]
pub type adlx_long = i32;
#[allow(non_camel_case_types)]
pub type adlx_bool = u8;

pub const GPUTYPE_DISCRETE: i32 = 2;

#[inline]
pub const fn adlx_succeeded(rc: i32) -> bool {
    matches!(rc, 0..=2)
}

#[allow(non_camel_case_types)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ADLX_IntRange {
    pub min_value: i32,
    pub max_value: i32,
    pub step: i32,
}

// ---------------------------------------------------------------------------
// AMD ADLX C ABI interfaces & vtables
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct IADLXInterface {
    pub p_vtbl: *const IADLXInterfaceVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXInterfaceVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLXInterface) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLXInterface) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXInterface,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
}

#[repr(C)]
pub struct IADLXSystem {
    pub p_vtbl: *const IADLXSystemVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXSystemVtbl {
    pub GetHybridGraphicsType:
        unsafe extern "system" fn(this: *mut IADLXSystem, hg_type: *mut i32) -> i32,
    pub GetGPUs:
        unsafe extern "system" fn(this: *mut IADLXSystem, pp_gpus: *mut *mut IADLXGPUList) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXSystem,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub GetDisplaysServices: usize,
    pub GetDesktopsServices: usize,
    pub GetGPUsChangedHandling: usize,
    pub EnableLog: usize,
    pub Get3DSettingsServices: unsafe extern "system" fn(
        this: *mut IADLXSystem,
        pp_3d_settings_services: *mut *mut IADLX3DSettingsServices,
    ) -> i32,
    pub GetGPUTuningServices: unsafe extern "system" fn(
        this: *mut IADLXSystem,
        pp_gpu_tuning_services: *mut *mut IADLXGPUTuningServices,
    ) -> i32,
    pub GetPerformanceMonitoringServices: usize,
    pub TotalSystemRAM: usize,
    pub GetI2C: usize,
}

#[repr(C)]
pub struct IADLXGPUList {
    pub p_vtbl: *const IADLXGPUListVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXGPUListVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLXGPUList) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLXGPUList) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXGPUList,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub Size: unsafe extern "system" fn(this: *mut IADLXGPUList) -> u32,
    pub Empty: unsafe extern "system" fn(this: *mut IADLXGPUList) -> u8,
    pub Begin: unsafe extern "system" fn(this: *mut IADLXGPUList) -> u32,
    pub End: unsafe extern "system" fn(this: *mut IADLXGPUList) -> u32,
    pub At: usize,
    pub Clear: usize,
    pub Remove_Back: usize,
    pub Add_Back: usize,
    pub At_GPUList: unsafe extern "system" fn(
        this: *mut IADLXGPUList,
        location: u32,
        pp_item: *mut *mut IADLXGPU,
    ) -> i32,
    pub Add_Back_GPUList: usize,
}

#[repr(C)]
pub struct IADLXGPU {
    pub p_vtbl: *const IADLXGPUVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXGPUVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLXGPU) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLXGPU) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXGPU,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub VendorId:
        unsafe extern "system" fn(this: *mut IADLXGPU, pp_vendor_id: *mut *const i8) -> i32,
    pub ASICFamilyType: usize,
    pub Type: unsafe extern "system" fn(this: *mut IADLXGPU, gpu_type: *mut i32) -> i32,
    pub IsExternal: usize,
    pub Name: unsafe extern "system" fn(this: *mut IADLXGPU, pp_name: *mut *const i8) -> i32,
    pub DriverPath: usize,
    pub PNPString:
        unsafe extern "system" fn(this: *mut IADLXGPU, pp_pnp_string: *mut *const i8) -> i32,
    pub HasDesktops: usize,
    pub TotalVRAM: usize,
    pub VRAMType: usize,
    pub BIOSInfo: usize,
    pub DeviceId: usize,
    pub RevisionId: usize,
    pub SubSystemId: usize,
    pub SubSystemVendorId: usize,
    pub UniqueId: unsafe extern "system" fn(this: *mut IADLXGPU, unique_id: *mut i32) -> i32,
}

#[repr(C)]
pub struct IADLX3DSettingsServices {
    pub p_vtbl: *const IADLX3DSettingsServicesVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLX3DSettingsServicesVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLX3DSettingsServices) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLX3DSettingsServices) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLX3DSettingsServices,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub GetAntiLag: unsafe extern "system" fn(
        this: *mut IADLX3DSettingsServices,
        gpu: *mut IADLXGPU,
        pp_anti_lag: *mut *mut IADLX3DAntiLag,
    ) -> i32,
    pub GetChill: unsafe extern "system" fn(
        this: *mut IADLX3DSettingsServices,
        gpu: *mut IADLXGPU,
        pp_chill: *mut *mut IADLX3DChill,
    ) -> i32,
    pub GetBoost: usize,
    pub GetImageSharpening: usize,
    pub GetEnhancedSync: usize,
    pub GetWaitForVerticalRefresh: usize,
    pub GetFrameRateTargetControl: unsafe extern "system" fn(
        this: *mut IADLX3DSettingsServices,
        gpu: *mut IADLXGPU,
        pp_frtc: *mut *mut IADLX3DFrameRateTargetControl,
    ) -> i32,
    pub GetAntiAliasing: usize,
    pub GetMorphologicalAntiAliasing: unsafe extern "system" fn(
        this: *mut IADLX3DSettingsServices,
        gpu: *mut IADLXGPU,
        pp_mlaa: *mut *mut IADLX3DMorphologicalAntiAliasing,
    ) -> i32,
    pub GetAnisotropicFiltering: usize,
    pub GetTessellation: usize,
    pub GetRadeonSuperResolution: usize,
    pub GetResetShaderCache: usize,
    pub Get3DSettingsChangedHandling: usize,
}

#[repr(C)]
pub struct IADLX3DAntiLag {
    pub p_vtbl: *const IADLX3DAntiLagVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLX3DAntiLagVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLX3DAntiLag) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLX3DAntiLag) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLX3DAntiLag,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub IsSupported:
        unsafe extern "system" fn(this: *mut IADLX3DAntiLag, supported: *mut u8) -> i32,
    pub IsEnabled: unsafe extern "system" fn(this: *mut IADLX3DAntiLag, enabled: *mut u8) -> i32,
    pub SetEnabled: unsafe extern "system" fn(this: *mut IADLX3DAntiLag, enable: u8) -> i32,
}

#[repr(C)]
pub struct IADLX3DMorphologicalAntiAliasing {
    pub p_vtbl: *const IADLX3DMorphologicalAntiAliasingVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLX3DMorphologicalAntiAliasingVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLX3DMorphologicalAntiAliasing) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLX3DMorphologicalAntiAliasing) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLX3DMorphologicalAntiAliasing,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub IsSupported: unsafe extern "system" fn(
        this: *mut IADLX3DMorphologicalAntiAliasing,
        supported: *mut u8,
    ) -> i32,
    pub IsEnabled: unsafe extern "system" fn(
        this: *mut IADLX3DMorphologicalAntiAliasing,
        enabled: *mut u8,
    ) -> i32,
    pub SetEnabled: unsafe extern "system" fn(
        this: *mut IADLX3DMorphologicalAntiAliasing,
        enable: u8,
    ) -> i32,
}

#[repr(C)]
pub struct IADLX3DChill {
    pub p_vtbl: *const IADLX3DChillVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLX3DChillVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLX3DChill) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLX3DChill) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLX3DChill,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub IsSupported: unsafe extern "system" fn(this: *mut IADLX3DChill, supported: *mut u8) -> i32,
    pub IsEnabled: unsafe extern "system" fn(this: *mut IADLX3DChill, enabled: *mut u8) -> i32,
    pub GetFPSRange: usize,
    pub GetMinFPS: usize,
    pub GetMaxFPS: usize,
    pub SetEnabled: unsafe extern "system" fn(this: *mut IADLX3DChill, enable: u8) -> i32,
    pub SetMinFPS: usize,
    pub SetMaxFPS: usize,
}

#[repr(C)]
pub struct IADLX3DFrameRateTargetControl {
    pub p_vtbl: *const IADLX3DFrameRateTargetControlVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLX3DFrameRateTargetControlVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLX3DFrameRateTargetControl) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLX3DFrameRateTargetControl) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLX3DFrameRateTargetControl,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub IsSupported: unsafe extern "system" fn(
        this: *mut IADLX3DFrameRateTargetControl,
        supported: *mut u8,
    ) -> i32,
    pub IsEnabled: unsafe extern "system" fn(
        this: *mut IADLX3DFrameRateTargetControl,
        enabled: *mut u8,
    ) -> i32,
    pub GetFPSRange: usize,
    pub GetFPS: usize,
    pub SetEnabled:
        unsafe extern "system" fn(this: *mut IADLX3DFrameRateTargetControl, enable: u8) -> i32,
    pub SetFPS: usize,
}

#[repr(C)]
pub struct IADLXGPUTuningServices {
    pub p_vtbl: *const IADLXGPUTuningServicesVtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXGPUTuningServicesVtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLXGPUTuningServices) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLXGPUTuningServices) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXGPUTuningServices,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub GetGPUTuningChangedHandling: usize,
    pub IsAtFactory: usize,
    pub ResetToFactory: usize,
    pub IsSupportedAutoTuning: usize,
    pub IsSupportedPresetTuning: usize,
    pub IsSupportedManualGFXTuning: unsafe extern "system" fn(
        this: *mut IADLXGPUTuningServices,
        gpu: *mut IADLXGPU,
        supported: *mut u8,
    ) -> i32,
    pub IsSupportedManualVRAMTuning: usize,
    pub IsSupportedManualFanTuning: usize,
    pub IsSupportedManualPowerTuning: usize,
    pub GetAutoTuning: usize,
    pub GetPresetTuning: usize,
    pub GetManualGFXTuning: unsafe extern "system" fn(
        this: *mut IADLXGPUTuningServices,
        gpu: *mut IADLXGPU,
        pp_manual_gfx_tuning: *mut *mut IADLXInterface,
    ) -> i32,
    pub GetManualVRAMTuning: usize,
    pub GetManualFanTuning: usize,
    pub GetManualPowerTuning: usize,
}

#[repr(C)]
pub struct IADLXManualGraphicsTuning2 {
    pub p_vtbl: *const IADLXManualGraphicsTuning2Vtbl,
}

#[allow(non_snake_case)]
#[repr(C)]
pub struct IADLXManualGraphicsTuning2Vtbl {
    pub Acquire: unsafe extern "system" fn(this: *mut IADLXManualGraphicsTuning2) -> i32,
    pub Release: unsafe extern "system" fn(this: *mut IADLXManualGraphicsTuning2) -> i32,
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut IADLXManualGraphicsTuning2,
        interface_id: *const u16,
        pp_interface: *mut *mut c_void,
    ) -> i32,
    pub GetGPUMinFrequencyRange: unsafe extern "system" fn(
        this: *mut IADLXManualGraphicsTuning2,
        lp_val: *mut ADLX_IntRange,
    ) -> i32,
    pub GetGPUMinFrequency: unsafe extern "system" fn(
        this: *mut IADLXManualGraphicsTuning2,
        lp_val: *mut i32,
    ) -> i32,
    pub SetGPUMinFrequency:
        unsafe extern "system" fn(this: *mut IADLXManualGraphicsTuning2, val: i32) -> i32,
    pub GetGPUMaxFrequencyRange: unsafe extern "system" fn(
        this: *mut IADLXManualGraphicsTuning2,
        lp_val: *mut ADLX_IntRange,
    ) -> i32,
    pub GetGPUMaxFrequency: unsafe extern "system" fn(
        this: *mut IADLXManualGraphicsTuning2,
        lp_val: *mut i32,
    ) -> i32,
    pub SetGPUMaxFrequency: usize,
    pub GetGPUVoltageRange: usize,
    pub GetGPUVoltage: usize,
    pub SetGPUVoltage: usize,
}

// ---------------------------------------------------------------------------
// Serde snapshot structs (active_state.json compatible)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AmdAdlxGpuSnapshotEntry {
    #[serde(rename = "UniqueId")]
    pub unique_id: i32,
    #[serde(rename = "PnpString")]
    pub pnp_string: String,
    #[serde(rename = "GpuName")]
    pub gpu_name: String,
    #[serde(rename = "OrigAntiLag")]
    pub orig_anti_lag: Option<bool>,
    #[serde(rename = "OrigChill")]
    pub orig_chill: Option<bool>,
    #[serde(rename = "OrigFrtc")]
    pub orig_frtc: Option<bool>,
    #[serde(rename = "OrigMlaa")]
    pub orig_mlaa: Option<bool>,
    #[serde(rename = "OrigMinFreqMhz")]
    pub orig_min_freq_mhz: Option<i32>,
    #[serde(rename = "TargetMinFreqMhz")]
    pub target_min_freq_mhz: Option<i32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AmdAdlxSnapshot {
    #[serde(rename = "Gpus")]
    pub gpus: Vec<AmdAdlxGpuSnapshotEntry>,
}

impl AmdAdlxSnapshot {
    pub fn is_empty(&self) -> bool {
        self.gpus.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Pure clock floor & matching logic
// ---------------------------------------------------------------------------

/// Computes a conservative discrete RDNA minimum GPU clock floor (`Max - 150 MHz`),
/// strictly aligned to `min_range.step` and returned only when it raises `orig_min`.
pub fn compute_target_min_clock_mhz(
    orig_min: i32,
    cur_max: i32,
    min_range: ADLX_IntRange,
) -> Option<i32> {
    clamp_target_min_clock_mhz(cur_max.saturating_sub(150), Some(orig_min), cur_max, min_range)
}

#[allow(dead_code)]
fn clamp_target_min_clock_mhz(
    desired_target: i32,
    orig_min: Option<i32>,
    cur_max: i32,
    min_range: ADLX_IntRange,
) -> Option<i32> {
    if !(1000..=5000).contains(&cur_max)
        || min_range.min_value < 100
        || min_range.max_value < min_range.min_value
    {
        return None;
    }
    let step = min_range.step.max(1);
    let upper = min_range.max_value.min(cur_max - 100);
    if upper < min_range.min_value {
        return None;
    }
    let desired = desired_target.clamp(min_range.min_value, upper);
    let aligned = min_range.min_value + ((desired - min_range.min_value) / step) * step;
    let raises_orig = orig_min.map(|orig| aligned > orig).unwrap_or(true);
    if raises_orig {
        Some(aligned)
    } else {
        None
    }
}

/// Clamps and step-aligns a saved `OrigMinFreqMhz` value into the live GPU's
/// `GetGPUMinFrequencyRange` bounds before restore.
pub fn clamp_restore_min_clock_mhz(orig_min: i32, min_range: ADLX_IntRange) -> Option<i32> {
    if min_range.min_value < 100 || min_range.max_value < min_range.min_value {
        return None;
    }
    let clamped = orig_min.clamp(min_range.min_value, min_range.max_value);
    let step = min_range.step.max(1);
    let aligned = min_range.min_value + ((clamped - min_range.min_value) / step) * step;
    Some(aligned.clamp(min_range.min_value, min_range.max_value))
}

#[allow(dead_code)]
fn is_amd_vendor_id(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    lower == "1002"
        || lower == "0x1002"
        || lower.contains("1002")
        || lower.contains("amd")
        || lower.contains("ati")
}

#[allow(dead_code)]
fn match_snapshot_gpu_index(
    entries: &[AmdAdlxGpuSnapshotEntry],
    unique_id: i32,
    pnp_string: &str,
    live_discrete_count: usize,
) -> Option<usize> {
    let pnp = pnp_string.trim();
    if !pnp.is_empty() {
        if let Some(idx) = entries.iter().position(|e| {
            e.unique_id == unique_id
                && !e.pnp_string.trim().is_empty()
                && e.pnp_string.trim().eq_ignore_ascii_case(pnp)
        }) {
            return Some(idx);
        }
    }
    if unique_id != 0 {
        if let Some(idx) = entries.iter().position(|e| e.unique_id == unique_id) {
            return Some(idx);
        }
    }
    if !pnp.is_empty() {
        if let Some(idx) = entries
            .iter()
            .position(|e| !e.pnp_string.trim().is_empty() && e.pnp_string.trim().eq_ignore_ascii_case(pnp))
        {
            return Some(idx);
        }
    }
    if unique_id == 0 && live_discrete_count == 1 && entries.len() == 1 && entries[0].unique_id == 0
    {
        return Some(0);
    }
    None
}

// ---------------------------------------------------------------------------
// Windows FFI + RAII ADLX session implementation
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::CStr;
    use std::marker::PhantomData;
    use std::ptr::null_mut;
    use std::sync::Mutex;

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0800;

    static ADLX_MUTEX: Mutex<()> = Mutex::new(());

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            lpLibFileName: *const u16,
            hFile: *mut c_void,
            dwFlags: u32,
        ) -> *mut c_void;
        fn FreeLibrary(hLibModule: *mut c_void) -> i32;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
    }

    type AdlxQueryFullVersionFn = unsafe extern "C" fn(full_ver: *mut u64) -> i32;
    type AdlxInitializeFn =
        unsafe extern "C" fn(version: u64, pp_system: *mut *mut IADLXSystem) -> i32;
    type AdlxTerminateFn = unsafe extern "C" fn() -> i32;

    const fn ascii_to_wide_array<const N: usize>(s: &str) -> [u16; N] {
        let bytes = s.as_bytes();
        assert!(bytes.len() + 1 == N);
        let mut out = [0u16; N];
        let mut i = 0;
        while i < bytes.len() {
            assert!(bytes[i] < 0x80);
            out[i] = bytes[i] as u16;
            i += 1;
        }
        out
    }

    macro_rules! w {
        ($s:literal) => {{
            const LEN: usize = $s.len() + 1;
            const WIDE: [u16; LEN] = ascii_to_wide_array::<LEN>($s);
            WIDE.as_ptr()
        }};
    }

    struct DllGuard {
        hmod: *mut c_void,
    }

    impl Drop for DllGuard {
        fn drop(&mut self) {
            if !self.hmod.is_null() {
                unsafe {
                    let _ = FreeLibrary(self.hmod);
                }
            }
        }
    }

    struct AdlxSession {
        sys: *mut IADLXSystem,
        terminate_fn: AdlxTerminateFn,
        // Dropped AFTER `ADLXTerminate()` runs in `AdlxSession::drop`.
        _dll: DllGuard,
    }

    impl Drop for AdlxSession {
        fn drop(&mut self) {
            // `IADLXSystem` does not inherit `IADLXInterface`; `ADLXTerminate` tears it down.
            unsafe {
                let _ = (self.terminate_fn)();
            }
        }
    }

    impl AdlxSession {
        fn open() -> Option<Self> {
            unsafe {
                let hmod = LoadLibraryExW(
                    w!("amdadlx64.dll"),
                    null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
                if hmod.is_null() {
                    return None;
                }
                let dll = DllGuard { hmod };

                let p_query = GetProcAddress(hmod, b"ADLXQueryFullVersion\0".as_ptr());
                let p_init = GetProcAddress(hmod, b"ADLXInitialize\0".as_ptr());
                let p_term = GetProcAddress(hmod, b"ADLXTerminate\0".as_ptr());
                if p_query.is_null() || p_init.is_null() || p_term.is_null() {
                    return None;
                }

                let query_full_version: AdlxQueryFullVersionFn = std::mem::transmute(p_query);
                let initialize: AdlxInitializeFn = std::mem::transmute(p_init);
                let terminate_fn: AdlxTerminateFn = std::mem::transmute(p_term);

                let mut full_ver: u64 = 0;
                let rc_ver = query_full_version(&mut full_ver);
                if !adlx_succeeded(rc_ver) {
                    return None;
                }

                let mut sys: *mut IADLXSystem = null_mut();
                let rc_init = initialize(full_ver, &mut sys);
                if !adlx_succeeded(rc_init) || sys.is_null() {
                    return None;
                }

                Some(Self {
                    sys,
                    terminate_fn,
                    _dll: dll,
                })
            }
        }

        fn system(&self) -> &IADLXSystem {
            unsafe { &*self.sys }
        }

        fn system_vtbl(&self) -> &IADLXSystemVtbl {
            unsafe { &*self.system().p_vtbl }
        }

        fn get_gpus(&self) -> Option<AdlxPtr<'_, IADLXGPUList>> {
            let mut list: *mut IADLXGPUList = null_mut();
            let rc = unsafe { (self.system_vtbl().GetGPUs)(self.sys, &mut list) };
            if adlx_succeeded(rc) {
                AdlxPtr::from_raw(list)
            } else {
                None
            }
        }

        fn get_3d_settings_services(&self) -> Option<AdlxPtr<'_, IADLX3DSettingsServices>> {
            let mut svc: *mut IADLX3DSettingsServices = null_mut();
            let rc = unsafe { (self.system_vtbl().Get3DSettingsServices)(self.sys, &mut svc) };
            if adlx_succeeded(rc) {
                AdlxPtr::from_raw(svc)
            } else {
                None
            }
        }

        fn get_gpu_tuning_services(&self) -> Option<AdlxPtr<'_, IADLXGPUTuningServices>> {
            let mut svc: *mut IADLXGPUTuningServices = null_mut();
            let rc = unsafe { (self.system_vtbl().GetGPUTuningServices)(self.sys, &mut svc) };
            if adlx_succeeded(rc) {
                AdlxPtr::from_raw(svc)
            } else {
                None
            }
        }
    }

    trait AdlxReleasable: Sized {
        unsafe fn release_ptr(ptr: *mut Self);
    }

    macro_rules! impl_adlx_releasable {
        ($($ty:ty),+ $(,)?) => {
            $(
                impl AdlxReleasable for $ty {
                    unsafe fn release_ptr(ptr: *mut Self) {
                        if !ptr.is_null() {
                            let vtbl = (*ptr).p_vtbl;
                            if !vtbl.is_null() {
                                let _ = ((*vtbl).Release)(ptr);
                            }
                        }
                    }
                }
            )+
        };
    }

    impl_adlx_releasable!(
        IADLXInterface,
        IADLXGPUList,
        IADLXGPU,
        IADLX3DSettingsServices,
        IADLX3DAntiLag,
        IADLX3DMorphologicalAntiAliasing,
        IADLX3DChill,
        IADLX3DFrameRateTargetControl,
        IADLXGPUTuningServices,
        IADLXManualGraphicsTuning2,
    );

    struct AdlxPtr<'sess, T: AdlxReleasable> {
        ptr: *mut T,
        _session: PhantomData<&'sess AdlxSession>,
    }

    impl<'sess, T: AdlxReleasable> AdlxPtr<'sess, T> {
        fn from_raw(ptr: *mut T) -> Option<Self> {
            if ptr.is_null() {
                None
            } else {
                Some(Self {
                    ptr,
                    _session: PhantomData,
                })
            }
        }

        fn as_ptr(&self) -> *mut T {
            self.ptr
        }
    }

    impl<'sess, T: AdlxReleasable> Drop for AdlxPtr<'sess, T> {
        fn drop(&mut self) {
            unsafe {
                T::release_ptr(self.ptr);
            }
        }
    }

    trait AdlxToggle: AdlxReleasable {
        unsafe fn is_supported(&self, out: *mut u8) -> i32;
        unsafe fn is_enabled(&self, out: *mut u8) -> i32;
        unsafe fn set_enabled(&self, enable: u8) -> i32;
    }

    impl AdlxToggle for IADLX3DAntiLag {
        unsafe fn is_supported(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsSupported)(self as *const Self as *mut Self, out)
        }
        unsafe fn is_enabled(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsEnabled)(self as *const Self as *mut Self, out)
        }
        unsafe fn set_enabled(&self, enable: u8) -> i32 {
            ((*self.p_vtbl).SetEnabled)(self as *const Self as *mut Self, enable)
        }
    }

    impl AdlxToggle for IADLX3DMorphologicalAntiAliasing {
        unsafe fn is_supported(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsSupported)(self as *const Self as *mut Self, out)
        }
        unsafe fn is_enabled(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsEnabled)(self as *const Self as *mut Self, out)
        }
        unsafe fn set_enabled(&self, enable: u8) -> i32 {
            ((*self.p_vtbl).SetEnabled)(self as *const Self as *mut Self, enable)
        }
    }

    impl AdlxToggle for IADLX3DChill {
        unsafe fn is_supported(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsSupported)(self as *const Self as *mut Self, out)
        }
        unsafe fn is_enabled(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsEnabled)(self as *const Self as *mut Self, out)
        }
        unsafe fn set_enabled(&self, enable: u8) -> i32 {
            ((*self.p_vtbl).SetEnabled)(self as *const Self as *mut Self, enable)
        }
    }

    impl AdlxToggle for IADLX3DFrameRateTargetControl {
        unsafe fn is_supported(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsSupported)(self as *const Self as *mut Self, out)
        }
        unsafe fn is_enabled(&self, out: *mut u8) -> i32 {
            ((*self.p_vtbl).IsEnabled)(self as *const Self as *mut Self, out)
        }
        unsafe fn set_enabled(&self, enable: u8) -> i32 {
            ((*self.p_vtbl).SetEnabled)(self as *const Self as *mut Self, enable)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ToggleWriteOutcome {
        Unsupported,
        AlreadySet,
        Updated,
        Failed(i32),
    }

    fn read_toggle_state<T: AdlxToggle>(obj: Option<&AdlxPtr<'_, T>>) -> Option<bool> {
        let obj = obj?;
        unsafe {
            let iface = &*obj.as_ptr();
            let mut supported: u8 = 0;
            if !adlx_succeeded(iface.is_supported(&mut supported)) || supported == 0 {
                return None;
            }
            let mut enabled: u8 = 0;
            if !adlx_succeeded(iface.is_enabled(&mut enabled)) {
                return None;
            }
            Some(enabled != 0)
        }
    }

    fn write_toggle_state<T: AdlxToggle>(
        obj: Option<&AdlxPtr<'_, T>>,
        target: bool,
    ) -> (Option<bool>, ToggleWriteOutcome) {
        let Some(obj) = obj else {
            return (None, ToggleWriteOutcome::Unsupported);
        };
        let Some(orig) = read_toggle_state(Some(obj)) else {
            return (None, ToggleWriteOutcome::Unsupported);
        };
        if orig == target {
            return (Some(orig), ToggleWriteOutcome::AlreadySet);
        }
        let rc = unsafe { (&*obj.as_ptr()).set_enabled(u8::from(target)) };
        if adlx_succeeded(rc) {
            (Some(orig), ToggleWriteOutcome::Updated)
        } else {
            (Some(orig), ToggleWriteOutcome::Failed(rc))
        }
    }

    unsafe fn cstr_ptr_to_string(ptr: *const i8) -> String {
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().trim().to_string()
        }
    }

    struct DiscreteGpuHandle<'sess> {
        gpu: AdlxPtr<'sess, IADLXGPU>,
        unique_id: i32,
        pnp_string: String,
        gpu_name: String,
    }

    fn collect_discrete_amd_gpus<'sess>(session: &'sess AdlxSession) -> Vec<DiscreteGpuHandle<'sess>> {
        let Some(list) = session.get_gpus() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        unsafe {
            let lv = &*(*list.as_ptr()).p_vtbl;
            if (lv.Empty)(list.as_ptr()) != 0 {
                return out;
            }
            let begin = (lv.Begin)(list.as_ptr());
            let end = (lv.End)(list.as_ptr());
            for idx in begin..end {
                let mut raw_gpu: *mut IADLXGPU = null_mut();
                let rc = (lv.At_GPUList)(list.as_ptr(), idx, &mut raw_gpu);
                let Some(gpu) = (if adlx_succeeded(rc) {
                    AdlxPtr::from_raw(raw_gpu)
                } else {
                    None
                }) else {
                    continue;
                };
                let gv = &*(*gpu.as_ptr()).p_vtbl;

                let mut gpu_type: i32 = 0;
                if !adlx_succeeded((gv.Type)(gpu.as_ptr(), &mut gpu_type))
                    || gpu_type != GPUTYPE_DISCRETE
                {
                    continue;
                }

                let mut vendor_ptr: *const i8 = null_mut();
                if adlx_succeeded((gv.VendorId)(gpu.as_ptr(), &mut vendor_ptr)) {
                    let vendor = cstr_ptr_to_string(vendor_ptr);
                    if !is_amd_vendor_id(&vendor) {
                        continue;
                    }
                }

                let mut unique_id: i32 = 0;
                let _ = (gv.UniqueId)(gpu.as_ptr(), &mut unique_id);

                let mut pnp_ptr: *const i8 = null_mut();
                let pnp_string = if adlx_succeeded((gv.PNPString)(gpu.as_ptr(), &mut pnp_ptr)) {
                    cstr_ptr_to_string(pnp_ptr)
                } else {
                    String::new()
                };

                let mut name_ptr: *const i8 = null_mut();
                let gpu_name = if adlx_succeeded((gv.Name)(gpu.as_ptr(), &mut name_ptr)) {
                    let s = cstr_ptr_to_string(name_ptr);
                    if s.is_empty() {
                        "AMD Radeon GPU".to_string()
                    } else {
                        s
                    }
                } else {
                    "AMD Radeon GPU".to_string()
                };

                out.push(DiscreteGpuHandle {
                    gpu,
                    unique_id,
                    pnp_string,
                    gpu_name,
                });
            }
        }
        out
    }

    fn get_3d_toggles<'sess>(
        svc_3d: Option<&AdlxPtr<'sess, IADLX3DSettingsServices>>,
        gpu: *mut IADLXGPU,
    ) -> (
        Option<AdlxPtr<'sess, IADLX3DAntiLag>>,
        Option<AdlxPtr<'sess, IADLX3DChill>>,
        Option<AdlxPtr<'sess, IADLX3DFrameRateTargetControl>>,
        Option<AdlxPtr<'sess, IADLX3DMorphologicalAntiAliasing>>,
    ) {
        let Some(svc) = svc_3d else {
            return (None, None, None, None);
        };
        unsafe {
            let v = &*(*svc.as_ptr()).p_vtbl;

            let mut p_al: *mut IADLX3DAntiLag = null_mut();
            let anti_lag = if adlx_succeeded((v.GetAntiLag)(svc.as_ptr(), gpu, &mut p_al)) {
                AdlxPtr::from_raw(p_al)
            } else {
                None
            };

            let mut p_ch: *mut IADLX3DChill = null_mut();
            let chill = if adlx_succeeded((v.GetChill)(svc.as_ptr(), gpu, &mut p_ch)) {
                AdlxPtr::from_raw(p_ch)
            } else {
                None
            };

            let mut p_fr: *mut IADLX3DFrameRateTargetControl = null_mut();
            let frtc = if adlx_succeeded((v.GetFrameRateTargetControl)(
                svc.as_ptr(),
                gpu,
                &mut p_fr,
            )) {
                AdlxPtr::from_raw(p_fr)
            } else {
                None
            };

            let mut p_ml: *mut IADLX3DMorphologicalAntiAliasing = null_mut();
            let mlaa = if adlx_succeeded((v.GetMorphologicalAntiAliasing)(
                svc.as_ptr(),
                gpu,
                &mut p_ml,
            )) {
                AdlxPtr::from_raw(p_ml)
            } else {
                None
            };

            (anti_lag, chill, frtc, mlaa)
        }
    }

    fn query_manual_gfx_tuning2<'sess>(
        tuning_svc: Option<&AdlxPtr<'sess, IADLXGPUTuningServices>>,
        gpu: *mut IADLXGPU,
    ) -> Option<AdlxPtr<'sess, IADLXManualGraphicsTuning2>> {
        let svc = tuning_svc?;
        unsafe {
            let tv = &*(*svc.as_ptr()).p_vtbl;
            let mut supported: u8 = 0;
            if !adlx_succeeded((tv.IsSupportedManualGFXTuning)(
                svc.as_ptr(),
                gpu,
                &mut supported,
            )) || supported == 0
            {
                return None;
            }
            let mut raw_iface: *mut IADLXInterface = null_mut();
            if !adlx_succeeded((tv.GetManualGFXTuning)(svc.as_ptr(), gpu, &mut raw_iface)) {
                return None;
            }
            let iface = AdlxPtr::from_raw(raw_iface)?;
            let iv = &*(*iface.as_ptr()).p_vtbl;
            let mut raw_tuning2: *mut c_void = null_mut();
            let rc = (iv.QueryInterface)(
                iface.as_ptr(),
                w!("IADLXManualGraphicsTuning2"),
                &mut raw_tuning2,
            );
            if adlx_succeeded(rc) {
                AdlxPtr::from_raw(raw_tuning2 as *mut IADLXManualGraphicsTuning2)
            } else {
                None
            }
        }
    }

    fn read_min_max_clock(
        tuning2: &AdlxPtr<'_, IADLXManualGraphicsTuning2>,
    ) -> Option<(i32, i32, ADLX_IntRange)> {
        unsafe {
            let tv = &*(*tuning2.as_ptr()).p_vtbl;
            let mut orig_min: i32 = 0;
            let mut cur_max: i32 = 0;
            let mut min_range = ADLX_IntRange::default();
            if !adlx_succeeded((tv.GetGPUMinFrequency)(tuning2.as_ptr(), &mut orig_min)) {
                return None;
            }
            if !adlx_succeeded((tv.GetGPUMinFrequencyRange)(
                tuning2.as_ptr(),
                &mut min_range,
            )) {
                return None;
            }
            if !adlx_succeeded((tv.GetGPUMaxFrequency)(tuning2.as_ptr(), &mut cur_max)) {
                return None;
            }
            Some((orig_min, cur_max, min_range))
        }
    }

    fn apply_gaming_toggles_ordered<'sess>(
        anti_lag: Option<&AdlxPtr<'sess, IADLX3DAntiLag>>,
        chill: Option<&AdlxPtr<'sess, IADLX3DChill>>,
        frtc: Option<&AdlxPtr<'sess, IADLX3DFrameRateTargetControl>>,
        mlaa: Option<&AdlxPtr<'sess, IADLX3DMorphologicalAntiAliasing>>,
    ) -> (
        (Option<bool>, ToggleWriteOutcome),
        (Option<bool>, ToggleWriteOutcome),
        (Option<bool>, ToggleWriteOutcome),
        (Option<bool>, ToggleWriteOutcome),
    ) {
        // Disable Chill/FRTC/MLAA before enabling Anti-Lag because Chill and Anti-Lag
        // are mutually exclusive in AMD Adrenalin.
        let chill_res = write_toggle_state(chill, false);
        let frtc_res = write_toggle_state(frtc, false);
        let mlaa_res = write_toggle_state(mlaa, false);
        let anti_lag_res = write_toggle_state(anti_lag, true);
        (anti_lag_res, chill_res, frtc_res, mlaa_res)
    }

    fn apply_min_clock_floor(
        tuning2: &AdlxPtr<'_, IADLXManualGraphicsTuning2>,
        target_mhz: i32,
    ) -> bool {
        unsafe {
            let tv = &*(*tuning2.as_ptr()).p_vtbl;
            let mut cur_min: i32 = 0;
            if adlx_succeeded((tv.GetGPUMinFrequency)(tuning2.as_ptr(), &mut cur_min))
                && cur_min >= target_mhz
            {
                return true;
            }
            adlx_succeeded((tv.SetGPUMinFrequency)(tuning2.as_ptr(), target_mhz))
        }
    }

    pub fn snapshot_amd_adlx_native(is_system: bool) -> Option<AmdAdlxSnapshot> {
        if is_system {
            return None;
        }
        let _guard = ADLX_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let session = AdlxSession::open()?;
        let gpus = collect_discrete_amd_gpus(&session);
        if gpus.is_empty() {
            return None;
        }
        let svc_3d = session.get_3d_settings_services();
        let svc_tuning = session.get_gpu_tuning_services();

        let mut entries = Vec::with_capacity(gpus.len());
        for g in &gpus {
            let (al, ch, fr, ml) = get_3d_toggles(svc_3d.as_ref(), g.gpu.as_ptr());
            let orig_anti_lag = read_toggle_state(al.as_ref());
            let orig_chill = read_toggle_state(ch.as_ref());
            let orig_frtc = read_toggle_state(fr.as_ref());
            let orig_mlaa = read_toggle_state(ml.as_ref());

            let (orig_min_freq_mhz, target_min_freq_mhz) =
                if let Some(t2) = query_manual_gfx_tuning2(svc_tuning.as_ref(), g.gpu.as_ptr()) {
                    if let Some((orig_min, cur_max, min_range)) = read_min_max_clock(&t2) {
                        (
                            Some(orig_min),
                            compute_target_min_clock_mhz(orig_min, cur_max, min_range),
                        )
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };

            entries.push(AmdAdlxGpuSnapshotEntry {
                unique_id: g.unique_id,
                pnp_string: g.pnp_string.clone(),
                gpu_name: g.gpu_name.clone(),
                orig_anti_lag,
                orig_chill,
                orig_frtc,
                orig_mlaa,
                orig_min_freq_mhz,
                target_min_freq_mhz,
            });
        }

        Some(AmdAdlxSnapshot { gpus: entries })
    }

    pub fn apply_amd_adlx_gaming_native(
        baseline: Option<&AmdAdlxSnapshot>,
        is_system: bool,
        lang: AppLanguage,
    ) -> (Option<AmdAdlxSnapshot>, ActionResult) {
        let preserved = baseline.filter(|b| !b.is_empty()).cloned();
        if is_system {
            return (
                preserved,
                ActionResult {
                    success: true,
                    message: tr(
                        lang,
                        "AMD ADLX tuning skipped in Session 0.",
                        "Настройка AMD ADLX пропущена в Session 0.",
                    )
                    .to_string(),
                    log_entries: Vec::new(),
                },
            );
        }

        let _guard = ADLX_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(session) = AdlxSession::open() else {
            return (
                preserved,
                ActionResult {
                    success: true,
                    message: tr(
                        lang,
                        "AMD ADLX runtime not present; skipped.",
                        "Среда AMD ADLX не обнаружена; пропущено.",
                    )
                    .to_string(),
                    log_entries: Vec::new(),
                },
            );
        };

        let gpus = collect_discrete_amd_gpus(&session);
        if gpus.is_empty() {
            return (
                preserved,
                ActionResult {
                    success: true,
                    message: tr(
                        lang,
                        "No discrete AMD GPU detected for ADLX tuning.",
                        "Дискретная видеокарта AMD для настройки ADLX не обнаружена.",
                    )
                    .to_string(),
                    log_entries: Vec::new(),
                },
            );
        }

        let svc_3d = session.get_3d_settings_services();
        let svc_tuning = session.get_gpu_tuning_services();
        let mut logs: Vec<(String, String)> = Vec::new();
        let mut entries: Vec<AmdAdlxGpuSnapshotEntry> = preserved
            .as_ref()
            .map(|s| s.gpus.clone())
            .unwrap_or_default();

        for g in &gpus {
            let existing_idx = preserved.as_ref().and_then(|b| {
                match_snapshot_gpu_index(&b.gpus, g.unique_id, &g.pnp_string, gpus.len())
            });

            let (al, ch, fr, ml) = get_3d_toggles(svc_3d.as_ref(), g.gpu.as_ptr());
            let (al_res, ch_res, fr_res, ml_res) =
                apply_gaming_toggles_ordered(al.as_ref(), ch.as_ref(), fr.as_ref(), ml.as_ref());

            for (label, outcome) in [
                ("Anti-Lag", al_res.1),
                ("Chill", ch_res.1),
                ("FRTC", fr_res.1),
                ("MLAA", ml_res.1),
            ] {
                if let ToggleWriteOutcome::Failed(rc) = outcome {
                    logs.push((
                        "warn".to_string(),
                        match lang {
                            AppLanguage::En => format!(
                                "AMD ADLX ({}) could not update {} (code {}).",
                                g.gpu_name, label, rc
                            ),
                            AppLanguage::Ru => format!(
                                "AMD ADLX ({}): не удалось обновить {} (код {}).",
                                g.gpu_name, label, rc
                            ),
                        },
                    ));
                }
            }

            let mut clock_applied_mhz: Option<i32> = None;
            let mut orig_min_captured: Option<i32> = None;
            let mut target_clock_computed: Option<i32> = None;

            if let Some(t2) = query_manual_gfx_tuning2(svc_tuning.as_ref(), g.gpu.as_ptr()) {
                if let Some((live_min, cur_max, min_range)) = read_min_max_clock(&t2) {
                    let base_orig_min = existing_idx
                        .and_then(|i| entries[i].orig_min_freq_mhz)
                        .unwrap_or(live_min);
                    orig_min_captured = Some(base_orig_min);

                    let desired_target = existing_idx
                        .and_then(|i| entries[i].target_min_freq_mhz)
                        .and_then(|t| {
                            clamp_target_min_clock_mhz(t, Some(base_orig_min), cur_max, min_range)
                        })
                        .or_else(|| compute_target_min_clock_mhz(base_orig_min, cur_max, min_range));

                    if let Some(target_mhz) = desired_target {
                        if apply_min_clock_floor(&t2, target_mhz) {
                            target_clock_computed = Some(target_mhz);
                            clock_applied_mhz = Some(target_mhz);
                        } else {
                            logs.push((
                                "warn".to_string(),
                                match lang {
                                    AppLanguage::En => format!(
                                        "AMD ADLX ({}) failed to set min GPU clock {} MHz.",
                                        g.gpu_name, target_mhz
                                    ),
                                    AppLanguage::Ru => format!(
                                        "AMD ADLX ({}): не удалось задать мин. частоту GPU {} МГц.",
                                        g.gpu_name, target_mhz
                                    ),
                                },
                            ));
                        }
                    }
                }
            }

            if let Some(i) = existing_idx {
                if entries[i].target_min_freq_mhz.is_none() {
                    entries[i].target_min_freq_mhz = target_clock_computed;
                }
            } else {
                entries.push(AmdAdlxGpuSnapshotEntry {
                    unique_id: g.unique_id,
                    pnp_string: g.pnp_string.clone(),
                    gpu_name: g.gpu_name.clone(),
                    orig_anti_lag: al_res.0,
                    orig_chill: ch_res.0,
                    orig_frtc: fr_res.0,
                    orig_mlaa: ml_res.0,
                    orig_min_freq_mhz: orig_min_captured,
                    target_min_freq_mhz: target_clock_computed,
                });
            }

            let detail = match (clock_applied_mhz, lang) {
                (Some(mhz), AppLanguage::En) => format!(
                    "AMD ADLX ({}): Anti-Lag ON, Chill/FRTC/MLAA OFF, min GPU clock >= {} MHz.",
                    g.gpu_name, mhz
                ),
                (Some(mhz), AppLanguage::Ru) => format!(
                    "AMD ADLX ({}): Anti-Lag ВКЛ, Chill/FRTC/MLAA ВЫКЛ, мин. частота GPU >= {} МГц.",
                    g.gpu_name, mhz
                ),
                (None, AppLanguage::En) => format!(
                    "AMD ADLX ({}): Anti-Lag ON, Chill/FRTC/MLAA OFF.",
                    g.gpu_name
                ),
                (None, AppLanguage::Ru) => format!(
                    "AMD ADLX ({}): Anti-Lag ВКЛ, Chill/FRTC/MLAA ВЫКЛ.",
                    g.gpu_name
                ),
            };
            logs.push(("info".to_string(), detail));
        }

        let snap_out = if entries.is_empty() {
            None
        } else {
            Some(AmdAdlxSnapshot { gpus: entries })
        };

        let summary = tr(
            lang,
            "AMD ADLX runtime GPU tuning applied.",
            "Игровая настройка AMD ADLX GPU применена.",
        )
        .to_string();

        (
            snap_out,
            ActionResult {
                success: true,
                message: summary,
                log_entries: logs,
            },
        )
    }

    pub fn reassert_amd_adlx_gaming_native(snap: &AmdAdlxSnapshot, is_system: bool) {
        if is_system || snap.is_empty() {
            return;
        }
        let _guard = ADLX_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(session) = AdlxSession::open() else {
            return;
        };
        let gpus = collect_discrete_amd_gpus(&session);
        if gpus.is_empty() {
            return;
        }
        let svc_3d = session.get_3d_settings_services();
        let svc_tuning = session.get_gpu_tuning_services();

        for g in &gpus {
            let Some(idx) = match_snapshot_gpu_index(&snap.gpus, g.unique_id, &g.pnp_string, gpus.len())
            else {
                continue;
            };
            let entry = &snap.gpus[idx];

            let (al, ch, fr, ml) = get_3d_toggles(svc_3d.as_ref(), g.gpu.as_ptr());
            let _ = apply_gaming_toggles_ordered(al.as_ref(), ch.as_ref(), fr.as_ref(), ml.as_ref());

            if let Some(target) = entry.target_min_freq_mhz {
                if let Some(t2) = query_manual_gfx_tuning2(svc_tuning.as_ref(), g.gpu.as_ptr()) {
                    if let Some((_, cur_max, min_range)) = read_min_max_clock(&t2) {
                        if let Some(aligned) = clamp_target_min_clock_mhz(
                            target,
                            entry.orig_min_freq_mhz,
                            cur_max,
                            min_range,
                        ) {
                            let _ = apply_min_clock_floor(&t2, aligned);
                        }
                    }
                }
            }
        }
    }

    fn restore_one_toggle<T: AdlxToggle>(
        obj: Option<&AdlxPtr<'_, T>>,
        orig: Option<bool>,
        pass_target: bool,
        label: &str,
        gpu_name: &str,
        lang: AppLanguage,
        logs: &mut Vec<(String, String)>,
    ) {
        if orig == Some(pass_target) {
            if let (_, ToggleWriteOutcome::Failed(rc)) = write_toggle_state(obj, pass_target) {
                logs.push((
                    "warn".to_string(),
                    match lang {
                        AppLanguage::En => format!(
                            "AMD ADLX ({}) failed to restore {} (code {}).",
                            gpu_name, label, rc
                        ),
                        AppLanguage::Ru => format!(
                            "AMD ADLX ({}): не удалось восстановить {} (код {}).",
                            gpu_name, label, rc
                        ),
                    },
                ));
            }
        }
    }

    pub fn restore_amd_adlx_native(
        snap: &AmdAdlxSnapshot,
        is_system: bool,
        lang: AppLanguage,
    ) -> ActionResult {
        if is_system {
            return ActionResult {
                success: true,
                message: tr(
                    lang,
                    "AMD ADLX restore skipped in Session 0.",
                    "Восстановление AMD ADLX пропущено в Session 0.",
                )
                .to_string(),
                log_entries: Vec::new(),
            };
        }
        if snap.is_empty() {
            return ActionResult {
                success: true,
                message: tr(
                    lang,
                    "No AMD ADLX baseline to restore.",
                    "Базовый снимок AMD ADLX отсутствует; восстановление не требуется.",
                )
                .to_string(),
                log_entries: Vec::new(),
            };
        }

        let _guard = ADLX_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(session) = AdlxSession::open() else {
            return ActionResult {
                success: true,
                message: tr(
                    lang,
                    "AMD ADLX runtime not present; restore skipped.",
                    "Среда AMD ADLX не обнаружена; восстановление пропущено.",
                )
                .to_string(),
                log_entries: Vec::new(),
            };
        };

        let gpus = collect_discrete_amd_gpus(&session);
        if gpus.is_empty() {
            return ActionResult {
                success: true,
                message: tr(
                    lang,
                    "No discrete AMD GPU detected during ADLX restore.",
                    "Дискретная видеокарта AMD при восстановлении ADLX не обнаружена.",
                )
                .to_string(),
                log_entries: Vec::new(),
            };
        }

        let svc_3d = session.get_3d_settings_services();
        let svc_tuning = session.get_gpu_tuning_services();
        let mut logs: Vec<(String, String)> = Vec::new();
        let mut restored_gpus = 0usize;

        for g in &gpus {
            let Some(idx) = match_snapshot_gpu_index(&snap.gpus, g.unique_id, &g.pnp_string, gpus.len())
            else {
                continue;
            };
            let entry = &snap.gpus[idx];
            restored_gpus += 1;

            let (al, ch, fr, ml) = get_3d_toggles(svc_3d.as_ref(), g.gpu.as_ptr());

            // Disable settings that were originally OFF before enabling those originally ON
            // to honor Anti-Lag / Chill mutual exclusion.
            for pass_target in [false, true] {
                restore_one_toggle(
                    al.as_ref(),
                    entry.orig_anti_lag,
                    pass_target,
                    "Anti-Lag",
                    &g.gpu_name,
                    lang,
                    &mut logs,
                );
                restore_one_toggle(
                    ch.as_ref(),
                    entry.orig_chill,
                    pass_target,
                    "Chill",
                    &g.gpu_name,
                    lang,
                    &mut logs,
                );
                restore_one_toggle(
                    fr.as_ref(),
                    entry.orig_frtc,
                    pass_target,
                    "FRTC",
                    &g.gpu_name,
                    lang,
                    &mut logs,
                );
                restore_one_toggle(
                    ml.as_ref(),
                    entry.orig_mlaa,
                    pass_target,
                    "MLAA",
                    &g.gpu_name,
                    lang,
                    &mut logs,
                );
            }

            let mut clock_restored_mhz: Option<i32> = None;
            if entry.target_min_freq_mhz.is_some() {
                if let Some(orig_min) = entry.orig_min_freq_mhz {
                    if let Some(t2) = query_manual_gfx_tuning2(svc_tuning.as_ref(), g.gpu.as_ptr())
                    {
                        unsafe {
                            let tv = &*(*t2.as_ptr()).p_vtbl;
                            let mut min_range = ADLX_IntRange::default();
                            if adlx_succeeded((tv.GetGPUMinFrequencyRange)(
                                t2.as_ptr(),
                                &mut min_range,
                            )) {
                                if let Some(clamped) =
                                    clamp_restore_min_clock_mhz(orig_min, min_range)
                                {
                                    let rc = (tv.SetGPUMinFrequency)(t2.as_ptr(), clamped);
                                    if adlx_succeeded(rc) {
                                        clock_restored_mhz = Some(clamped);
                                    } else {
                                        logs.push((
                                            "warn".to_string(),
                                            match lang {
                                                AppLanguage::En => format!(
                                                    "AMD ADLX ({}) failed to restore min clock {} MHz (code {}).",
                                                    g.gpu_name, clamped, rc
                                                ),
                                                AppLanguage::Ru => format!(
                                                    "AMD ADLX ({}): не удалось восстановить мин. частоту {} МГц (код {}).",
                                                    g.gpu_name, clamped, rc
                                                ),
                                            },
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            logs.push((
                "info".to_string(),
                match (clock_restored_mhz, lang) {
                    (Some(mhz), AppLanguage::En) => format!(
                        "AMD ADLX ({}) 3D settings and min GPU clock ({} MHz) restored.",
                        g.gpu_name, mhz
                    ),
                    (Some(mhz), AppLanguage::Ru) => format!(
                        "AMD ADLX ({}): настройки 3D и мин. частота GPU ({} МГц) восстановлены.",
                        g.gpu_name, mhz
                    ),
                    (None, AppLanguage::En) => {
                        format!("AMD ADLX ({}) 3D settings restored.", g.gpu_name)
                    }
                    (None, AppLanguage::Ru) => {
                        format!("AMD ADLX ({}): настройки 3D восстановлены.", g.gpu_name)
                    }
                },
            ));
        }

        let message = if restored_gpus > 0 {
            tr(
                lang,
                "AMD ADLX GPU settings restored.",
                "Настройки AMD ADLX GPU восстановлены.",
            )
            .to_string()
        } else {
            tr(
                lang,
                "No matching discrete AMD GPU found for ADLX restore.",
                "Подходящая дискретная видеокарта AMD для восстановления ADLX не найдена.",
            )
            .to_string()
        };

        ActionResult {
            success: true,
            message,
            log_entries: logs,
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{
    apply_amd_adlx_gaming_native, reassert_amd_adlx_gaming_native, restore_amd_adlx_native,
    snapshot_amd_adlx_native,
};

#[cfg(not(target_os = "windows"))]
pub fn snapshot_amd_adlx_native(_is_system: bool) -> Option<AmdAdlxSnapshot> {
    None
}

#[cfg(not(target_os = "windows"))]
pub fn apply_amd_adlx_gaming_native(
    baseline: Option<&AmdAdlxSnapshot>,
    _is_system: bool,
    lang: AppLanguage,
) -> (Option<AmdAdlxSnapshot>, ActionResult) {
    (
        baseline.filter(|b| !b.is_empty()).cloned(),
        ActionResult {
            success: true,
            message: tr(
                lang,
                "AMD ADLX tuning skipped on non-Windows host.",
                "Настройка AMD ADLX пропущена вне Windows.",
            )
            .to_string(),
            log_entries: Vec::new(),
        },
    )
}

#[cfg(not(target_os = "windows"))]
pub fn reassert_amd_adlx_gaming_native(_snap: &AmdAdlxSnapshot, _is_system: bool) {}

#[cfg(not(target_os = "windows"))]
pub fn restore_amd_adlx_native(
    _snap: &AmdAdlxSnapshot,
    _is_system: bool,
    lang: AppLanguage,
) -> ActionResult {
    ActionResult {
        success: true,
        message: tr(
            lang,
            "AMD ADLX restore skipped on non-Windows host.",
            "Восстановление AMD ADLX пропущено вне Windows.",
        )
        .to_string(),
        log_entries: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn test_adlx_vtable_exact_pointer_sizes() {
        let ptr = size_of::<usize>();
        assert_eq!(size_of::<IADLXInterfaceVtbl>(), 3 * ptr);
        assert_eq!(size_of::<IADLXSystemVtbl>(), 12 * ptr);
        assert_eq!(size_of::<IADLXGPUListVtbl>(), 13 * ptr);
        assert_eq!(size_of::<IADLXGPUVtbl>(), 19 * ptr);
        assert_eq!(size_of::<IADLX3DSettingsServicesVtbl>(), 17 * ptr);
        assert_eq!(size_of::<IADLX3DAntiLagVtbl>(), 6 * ptr);
        assert_eq!(size_of::<IADLX3DMorphologicalAntiAliasingVtbl>(), 6 * ptr);
        assert_eq!(size_of::<IADLX3DChillVtbl>(), 11 * ptr);
        assert_eq!(size_of::<IADLX3DFrameRateTargetControlVtbl>(), 9 * ptr);
        assert_eq!(size_of::<IADLXGPUTuningServicesVtbl>(), 18 * ptr);
        assert_eq!(size_of::<IADLXManualGraphicsTuning2Vtbl>(), 12 * ptr);
        assert_eq!(size_of::<ADLX_IntRange>(), 12);
    }

    #[test]
    fn test_compute_target_min_clock_mhz_and_restore_clamp() {
        let rx6600_range = ADLX_IntRange {
            min_value: 500,
            max_value: 2800,
            step: 1,
        };
        assert_eq!(
            compute_target_min_clock_mhz(700, 2694, rx6600_range),
            Some(2544)
        );
        // Already high user min clock must not be lowered.
        assert_eq!(
            compute_target_min_clock_mhz(2550, 2694, rx6600_range),
            None
        );
        assert_eq!(
            compute_target_min_clock_mhz(2544, 2694, rx6600_range),
            None
        );

        // Step rounding downward from desired = 2600 - 150 = 2450 with step 15 from min 500:
        // (2450 - 500) = 1950; 1950 / 15 * 15 = 1950 -> 2450.
        // With desired = 2694 - 150 = 2544 and step 15 from min 500:
        // (2544 - 500) / 15 = 136 -> 500 + 136 * 15 = 2540.
        let stepped = ADLX_IntRange {
            min_value: 500,
            max_value: 2800,
            step: 15,
        };
        assert_eq!(compute_target_min_clock_mhz(700, 2694, stepped), Some(2540));

        // Upper clamp to cur_max - 100 and min_range.max_value.
        let tight_range = ADLX_IntRange {
            min_value: 500,
            max_value: 2200,
            step: 1,
        };
        assert_eq!(
            compute_target_min_clock_mhz(700, 2694, tight_range),
            Some(2200)
        );

        // Invalid / out-of-range guards.
        assert_eq!(compute_target_min_clock_mhz(500, 999, rx6600_range), None);
        assert_eq!(compute_target_min_clock_mhz(500, 5001, rx6600_range), None);
        assert_eq!(
            compute_target_min_clock_mhz(
                500,
                2500,
                ADLX_IntRange {
                    min_value: 99,
                    max_value: 2600,
                    step: 1
                }
            ),
            None
        );
        assert_eq!(
            compute_target_min_clock_mhz(
                500,
                2500,
                ADLX_IntRange {
                    min_value: 2000,
                    max_value: 1500,
                    step: 1
                }
            ),
            None
        );
        assert_eq!(
            compute_target_min_clock_mhz(
                500,
                1100,
                ADLX_IntRange {
                    min_value: 1050,
                    max_value: 2500,
                    step: 1
                }
            ),
            None
        );

        // Restore clamping.
        assert_eq!(clamp_restore_min_clock_mhz(700, rx6600_range), Some(700));
        assert_eq!(clamp_restore_min_clock_mhz(300, rx6600_range), Some(500));
        assert_eq!(clamp_restore_min_clock_mhz(3100, rx6600_range), Some(2800));
    }

    #[test]
    fn test_amd_adlx_snapshot_serde_roundtrip_and_matching() {
        let empty = AmdAdlxSnapshot::default();
        assert!(empty.is_empty());
        let empty_json = serde_json::to_string(&empty).unwrap();
        let empty_back: AmdAdlxSnapshot = serde_json::from_str(&empty_json).unwrap();
        assert!(empty_back.is_empty());

        let snap = AmdAdlxSnapshot {
            gpus: vec![AmdAdlxGpuSnapshotEntry {
                unique_id: 256,
                pnp_string: r"PCI\VEN_1002&DEV_73FF&SUBSYS_52401849&REV_C7\6&9A083BF&0&00000019"
                    .to_string(),
                gpu_name: "AMD Radeon RX 6600".to_string(),
                orig_anti_lag: Some(false),
                orig_chill: Some(true),
                orig_frtc: Some(false),
                orig_mlaa: None,
                orig_min_freq_mhz: Some(700),
                target_min_freq_mhz: Some(2544),
            }],
        };
        assert!(!snap.is_empty());

        let json = serde_json::to_string_pretty(&snap).unwrap();
        assert!(json.contains("\"Gpus\""));
        assert!(json.contains("\"UniqueId\""));
        assert!(json.contains("\"PnpString\""));
        assert!(json.contains("\"GpuName\""));
        assert!(json.contains("\"OrigAntiLag\""));
        assert!(json.contains("\"OrigChill\""));
        assert!(json.contains("\"OrigFrtc\""));
        assert!(json.contains("\"OrigMlaa\""));
        assert!(json.contains("\"OrigMinFreqMhz\""));
        assert!(json.contains("\"TargetMinFreqMhz\""));

        let decoded: AmdAdlxSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, snap);

        // Partial JSON with missing fields must deserialize via #[serde(default)].
        let partial: AmdAdlxSnapshot =
            serde_json::from_str(r#"{"Gpus":[{"UniqueId":256}]}"#).unwrap();
        assert_eq!(partial.gpus.len(), 1);
        assert_eq!(partial.gpus[0].unique_id, 256);
        assert_eq!(partial.gpus[0].pnp_string, "");

        // Case-insensitive PnpString fallback when UniqueId differs.
        assert_eq!(
            match_snapshot_gpu_index(
                &snap.gpus,
                999,
                r"pci\ven_1002&dev_73ff&subsys_52401849&rev_c7\6&9a083bf&0&00000019",
                1
            ),
            Some(0)
        );
        // UniqueId match.
        assert_eq!(match_snapshot_gpu_index(&snap.gpus, 256, "", 1), Some(0));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_amd_adlx_readonly_snapshot_smoke() {
        // Session 0 guard must return None / silent success without loading ADLX.
        assert!(snapshot_amd_adlx_native(true).is_none());
        let (sys_snap, sys_apply_res) = apply_amd_adlx_gaming_native(None, true, AppLanguage::En);
        assert!(sys_snap.is_none());
        assert!(sys_apply_res.success);
        assert!(sys_apply_res.log_entries.is_empty());

        let empty = AmdAdlxSnapshot::default();
        let sys_restore_res = restore_amd_adlx_native(&empty, true, AppLanguage::Ru);
        assert!(sys_restore_res.success);
        assert!(sys_restore_res.log_entries.is_empty());

        // Read-only live probe: never panics and returns valid discrete GPU fields when present.
        if let Some(snap) = snapshot_amd_adlx_native(false) {
            assert!(!snap.is_empty());
            for g in &snap.gpus {
                assert!(!g.gpu_name.trim().is_empty());
                if let (Some(orig), Some(target)) = (g.orig_min_freq_mhz, g.target_min_freq_mhz) {
                    assert!(target > orig);
                }
            }
        }
    }
}
