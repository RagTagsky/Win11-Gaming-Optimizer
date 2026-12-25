use crate::themes::AppLanguage;
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

pub const ETW_PRESENT_SESSION_NAME: &str = "UltraGamingMode_PresentTrace";

const MIN_VALID_FRAMETIME_MS: f64 = 0.05;
const MAX_VALID_FRAMETIME_MS: f64 = 2000.0;
const MIN_VALID_FRAME_SAMPLES: usize = 15;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimerDpcProbeResult {
    pub timer_res_ms: f64,
    pub avg_overshoot_ms: f64,
    pub p99_jitter_ms: f64,
    pub max_spike_ms: f64,
    pub dpc_interrupt_pct: f64,
    pub sample_count: usize,
}

impl TimerDpcProbeResult {
    pub fn format_timer_res(&self, lang: AppLanguage) -> String {
        match lang {
            AppLanguage::Ru => format!("{:.3} мс", self.timer_res_ms),
            AppLanguage::En => format!("{:.3} ms", self.timer_res_ms),
        }
    }

    pub fn format_overshoot(&self, lang: AppLanguage) -> String {
        match lang {
            AppLanguage::Ru => format!("+{:.2} мс", self.avg_overshoot_ms),
            AppLanguage::En => format!("+{:.2} ms", self.avg_overshoot_ms),
        }
    }

    pub fn format_p99_jitter(&self, lang: AppLanguage) -> String {
        match lang {
            AppLanguage::Ru => format!("{:.2} мс", self.p99_jitter_ms),
            AppLanguage::En => format!("{:.2} ms", self.p99_jitter_ms),
        }
    }

    pub fn format_dpc_pct(&self) -> String {
        format!("{:.2}%", self.dpc_interrupt_pct)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameBenchStats {
    pub target_name: String,
    pub target_pid: u32,
    pub provider_source: String,
    pub sample_count: usize,
    pub duration_secs: f64,
    pub avg_frametime_ms: f64,
    pub p99_frametime_ms: f64,
    pub p999_frametime_ms: f64,
    pub min_frametime_ms: f64,
    pub max_frametime_ms: f64,
    pub avg_fps: f64,
    pub low_1_pct_fps: f64,
    pub low_0_1_pct_fps: f64,
}

impl FrameBenchStats {
    pub fn format_avg_fps(&self) -> String {
        format!("{:.1}", self.avg_fps)
    }

    pub fn format_low_1_fps(&self) -> String {
        format!("{:.1}", self.low_1_pct_fps)
    }

    pub fn format_low_0_1_fps(&self) -> String {
        format!("{:.1}", self.low_0_1_pct_fps)
    }

    pub fn format_p99_ms(&self, lang: AppLanguage) -> String {
        match lang {
            AppLanguage::Ru => format!("{:.2} мс", self.p99_frametime_ms),
            AppLanguage::En => format!("{:.2} ms", self.p99_frametime_ms),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbBenchComparison {
    pub avg_fps_delta_pct: f64,
    pub low_1_pct_delta_pct: f64,
    pub low_0_1_pct_delta_pct: f64,
    pub p99_frametime_delta_pct: f64,
    pub p99_reduction_pct: f64,
    pub is_positive: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CpuPerfCounters {
    pub kernel_time: i64,
    pub user_time: i64,
    pub dpc_time: i64,
    pub interrupt_time: i64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PidPresentStream {
    pub dxgi_qpc: Vec<i64>,
    pub dxgkrnl_qpc: Vec<i64>,
}

pub fn compute_jitter_metrics(
    overshoots_ms: &[f64],
    timer_res_ms: f64,
    dpc_pct: f64,
) -> TimerDpcProbeResult {
    let safe_res = if timer_res_ms.is_finite() && timer_res_ms > 0.0 {
        timer_res_ms
    } else {
        0.0
    };
    let safe_dpc = if dpc_pct.is_finite() {
        dpc_pct.clamp(0.0, 100.0)
    } else {
        0.0
    };

    let mut clean: Vec<f64> = overshoots_ms
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v.max(0.0))
        .collect();

    if clean.is_empty() {
        return TimerDpcProbeResult {
            timer_res_ms: safe_res,
            avg_overshoot_ms: 0.0,
            p99_jitter_ms: 0.0,
            max_spike_ms: 0.0,
            dpc_interrupt_pct: safe_dpc,
            sample_count: 0,
        };
    }

    clean.sort_by(|a, b| a.total_cmp(b));
    let n = clean.len();
    let avg_overshoot_ms = clean.iter().sum::<f64>() / (n as f64);
    let max_spike_ms = clean[n - 1];
    let p99_jitter_ms = percentile_sorted(&clean, 0.99).clamp(avg_overshoot_ms.min(max_spike_ms), max_spike_ms);

    TimerDpcProbeResult {
        timer_res_ms: safe_res,
        avg_overshoot_ms,
        p99_jitter_ms,
        max_spike_ms,
        dpc_interrupt_pct: safe_dpc,
        sample_count: n,
    }
}

/// Computes PresentMon-style frame-time statistics from consecutive frame intervals in ms.
///
/// `p99_frametime_ms` and `p999_frametime_ms` use the tail average of the slowest 1% and 0.1%
/// valid frame intervals (`low_1_pct_fps = 1000.0 / p99_frametime_ms` and
/// `low_0_1_pct_fps = 1000.0 / p999_frametime_ms`), preserving the strict monotonicity invariant
/// `low_0_1_pct_fps <= low_1_pct_fps <= avg_fps` across all sample distributions.
pub fn compute_frame_bench_stats(
    frame_intervals_ms: &[f64],
    target_name: &str,
    duration_secs: f64,
) -> Option<FrameBenchStats> {
    let mut valid: Vec<f64> = frame_intervals_ms
        .iter()
        .copied()
        .filter(|&dt| dt.is_finite() && dt > MIN_VALID_FRAMETIME_MS && dt <= MAX_VALID_FRAMETIME_MS)
        .collect();

    if valid.len() < MIN_VALID_FRAME_SAMPLES {
        return None;
    }

    valid.sort_by(|a, b| a.total_cmp(b));
    let sample_count = valid.len();
    let sum_ms: f64 = valid.iter().sum();
    let avg_frametime_ms = sum_ms / (sample_count as f64);
    if avg_frametime_ms <= 0.0 || !avg_frametime_ms.is_finite() {
        return None;
    }

    let min_frametime_ms = valid[0];
    let max_frametime_ms = valid[sample_count - 1];

    let p99_frametime_ms = worst_tail_mean(&valid, 0.01)
        .max(avg_frametime_ms)
        .min(max_frametime_ms);
    let p999_frametime_ms = worst_tail_mean(&valid, 0.001)
        .max(p99_frametime_ms)
        .min(max_frametime_ms);

    let avg_fps = 1000.0 / avg_frametime_ms;
    let low_1_pct_fps = (1000.0 / p99_frametime_ms).min(avg_fps);
    let low_0_1_pct_fps = (1000.0 / p999_frametime_ms).min(low_1_pct_fps);

    let clean_target = if target_name.trim().is_empty() {
        "3D Application".to_string()
    } else {
        target_name.trim().to_string()
    };
    let clean_duration = if duration_secs.is_finite() && duration_secs > 0.0 {
        duration_secs
    } else {
        sum_ms / 1000.0
    };

    Some(FrameBenchStats {
        target_name: clean_target,
        target_pid: 0,
        provider_source: String::new(),
        sample_count,
        duration_secs: clean_duration,
        avg_frametime_ms,
        p99_frametime_ms,
        p999_frametime_ms,
        min_frametime_ms,
        max_frametime_ms,
        avg_fps,
        low_1_pct_fps,
        low_0_1_pct_fps,
    })
}

pub fn compare_ab_runs(
    slot_a: &FrameBenchStats,
    slot_b: &FrameBenchStats,
    lang: AppLanguage,
) -> AbBenchComparison {
    let avg_fps_delta_pct = pct_delta(slot_a.avg_fps, slot_b.avg_fps);
    let low_1_pct_delta_pct = pct_delta(slot_a.low_1_pct_fps, slot_b.low_1_pct_fps);
    let low_0_1_pct_delta_pct = pct_delta(slot_a.low_0_1_pct_fps, slot_b.low_0_1_pct_fps);
    let p99_frametime_delta_pct = pct_delta(slot_a.p99_frametime_ms, slot_b.p99_frametime_ms);
    let p99_reduction_pct = -p99_frametime_delta_pct;

    let is_positive = (avg_fps_delta_pct + low_1_pct_delta_pct) >= -0.05;
    let unit_ms = match lang {
        AppLanguage::Ru => "мс",
        AppLanguage::En => "ms",
    };

    let summary = format!(
        "{} Avg FPS · {} 1% Low · {} P99 {}",
        format_signed_pct(avg_fps_delta_pct),
        format_signed_pct(low_1_pct_delta_pct),
        format_signed_pct(p99_frametime_delta_pct),
        unit_ms
    );

    AbBenchComparison {
        avg_fps_delta_pct,
        low_1_pct_delta_pct,
        low_0_1_pct_delta_pct,
        p99_frametime_delta_pct,
        p99_reduction_pct,
        is_positive,
        summary,
    }
}

pub fn build_demo_timer_dpc_probe(boosted: bool) -> TimerDpcProbeResult {
    if boosted {
        let mut samples = Vec::with_capacity(120);
        for i in 0..120usize {
            let v = match i {
                119 => 0.56,
                117 | 118 => 0.37,
                110..=116 => 0.24,
                _ => 0.11 + ((i % 7) as f64) * 0.012,
            };
            samples.push(v);
        }
        compute_jitter_metrics(&samples, 0.500, 0.22)
    } else {
        let mut samples = Vec::with_capacity(120);
        for i in 0..120usize {
            let v = match i {
                119 => 16.18,
                117 | 118 => 14.88,
                105..=116 => 13.60,
                _ => 5.40 + ((i % 11) as f64) * 0.42,
            };
            samples.push(v);
        }
        compute_jitter_metrics(&samples, 15.625, 1.48)
    }
}

pub fn build_demo_frame_bench_stats(slot_b_boosted: bool) -> FrameBenchStats {
    let mut intervals = Vec::with_capacity(2400);
    if slot_b_boosted {
        for i in 0..2400usize {
            let dt = if i % 400 == 399 {
                6.35
            } else if i % 50 == 49 {
                4.82
            } else {
                3.14 + ((i % 9) as f64) * 0.03
            };
            intervals.push(dt);
        }
    } else {
        for i in 0..2400usize {
            let dt = if i % 400 == 399 {
                8.85
            } else if i % 50 == 49 {
                5.92
            } else {
                3.42 + ((i % 9) as f64) * 0.04
            };
            intervals.push(dt);
        }
    }

    let mut stats =
        compute_frame_bench_stats(&intervals, "cs2.exe", 15.0).expect("demo frame bench stats");
    stats.target_pid = 14820;
    stats.provider_source = "DXGI".to_string();
    stats
}

pub fn run_timer_dpc_probe_native(samples: usize) -> Result<TimerDpcProbeResult, String> {
    run_timer_dpc_probe_native_lang(samples, AppLanguage::Ru)
}

pub fn run_timer_dpc_probe_native_lang(
    samples: usize,
    lang: AppLanguage,
) -> Result<TimerDpcProbeResult, String> {
    imp::run_timer_dpc_probe_impl(samples, lang)
}

pub fn run_etw_present_benchmark_native(
    duration_secs: u32,
    cancel_flag: &AtomicBool,
    lang: AppLanguage,
) -> Result<FrameBenchStats, String> {
    imp::run_etw_present_benchmark_impl(duration_secs, cancel_flag, lang)
}

fn percentile_sorted(sorted: &[f64], quantile: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let q = quantile.clamp(0.0, 1.0);
    let pos = ((sorted.len() - 1) as f64) * q;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = pos - (lo as f64);
        sorted[lo] + (sorted[hi] - sorted[lo]) * frac
    }
}

fn worst_tail_mean(sorted_asc: &[f64], tail_fraction: f64) -> f64 {
    let n = sorted_asc.len();
    if n == 0 {
        return 0.0;
    }
    let k = ((n as f64 * tail_fraction).ceil() as usize).clamp(1, n);
    let slice = &sorted_asc[n - k..];
    slice.iter().sum::<f64>() / (k as f64)
}

fn pct_delta(base: f64, current: f64) -> f64 {
    if !base.is_finite() || !current.is_finite() || base.abs() <= 1e-9 {
        return 0.0;
    }
    ((current - base) / base) * 100.0
}

fn format_signed_pct(val: f64) -> String {
    if !val.is_finite() || val.abs() < 0.05 {
        "+0.0%".to_string()
    } else if val > 0.0 {
        format!("+{:.1}%", val)
    } else {
        format!("\u{2212}{:.1}%", val.abs())
    }
}

pub(crate) fn compute_dpc_interrupt_pct(
    before: &[CpuPerfCounters],
    after: &[CpuPerfCounters],
) -> f64 {
    let count = before.len().min(after.len());
    if count == 0 {
        return 0.0;
    }

    let mut total_cpu_100ns: i128 = 0;
    let mut total_dpc_isr_100ns: i128 = 0;

    for i in 0..count {
        // In Windows NT SystemProcessorPerformanceInformation, KernelTime already includes IdleTime,
        // so KernelTime + UserTime represents total elapsed processor time per logical CPU.
        let dk = (after[i].kernel_time - before[i].kernel_time).max(0) as i128;
        let du = (after[i].user_time - before[i].user_time).max(0) as i128;
        let ddpc = (after[i].dpc_time - before[i].dpc_time).max(0) as i128;
        let disr = (after[i].interrupt_time - before[i].interrupt_time).max(0) as i128;

        total_cpu_100ns += dk + du;
        total_dpc_isr_100ns += ddpc + disr;
    }

    if total_cpu_100ns <= 0 {
        return 0.0;
    }

    (((total_dpc_isr_100ns as f64) / (total_cpu_100ns as f64)) * 100.0).clamp(0.0, 100.0)
}

pub(crate) fn qpc_timestamps_to_valid_intervals_ms(timestamps: &[i64], qpc_freq: i64) -> Vec<f64> {
    if timestamps.len() < 2 || qpc_freq <= 0 {
        return Vec::new();
    }
    let scale = 1000.0 / (qpc_freq as f64);
    let mut out = Vec::with_capacity(timestamps.len() - 1);
    for pair in timestamps.windows(2) {
        let ticks = pair[1] - pair[0];
        if ticks > 0 {
            let dt_ms = (ticks as f64) * scale;
            if dt_ms.is_finite()
                && dt_ms > MIN_VALID_FRAMETIME_MS
                && dt_ms <= MAX_VALID_FRAMETIME_MS
            {
                out.push(dt_ms);
            }
        }
    }
    out
}

/// Selects the strongest captured foreground PID stream.
/// Prefers `Microsoft-Windows-DXGI` (`Present::Start`, ID 42) when it produces >= 15 valid frames,
/// falling back to `Microsoft-Windows-DxgKrnl` (`Present`, ID 184) for Vulkan/OpenGL swapchains,
/// and never mixes both providers for the same process.
pub(crate) fn select_best_pid_intervals(
    streams: &[(u32, PidPresentStream)],
    preferred_fg_pid: u32,
    qpc_freq: i64,
) -> Option<(u32, &'static str, Vec<f64>)> {
    let mut best: Option<(u32, &'static str, Vec<f64>)> = None;

    for (pid, stream) in streams {
        if *pid == 0 {
            continue;
        }
        let dxgi_valid = qpc_timestamps_to_valid_intervals_ms(&stream.dxgi_qpc, qpc_freq);
        let (provider, chosen) = if dxgi_valid.len() >= MIN_VALID_FRAME_SAMPLES {
            ("DXGI", dxgi_valid)
        } else {
            let dxgkrnl_valid =
                qpc_timestamps_to_valid_intervals_ms(&stream.dxgkrnl_qpc, qpc_freq);
            if dxgkrnl_valid.len() >= MIN_VALID_FRAME_SAMPLES {
                ("DxgKrnl", dxgkrnl_valid)
            } else {
                continue;
            }
        };

        let replace = match &best {
            None => true,
            Some((best_pid, _, best_vec)) => {
                if chosen.len() != best_vec.len() {
                    chosen.len() > best_vec.len()
                } else {
                    *pid == preferred_fg_pid && *best_pid != preferred_fg_pid
                }
            }
        };

        if replace {
            best = Some((*pid, provider, chosen));
        }
    }

    best
}

pub(crate) fn is_excluded_shell_or_self_stem(exe_stem: &str) -> bool {
    let stem = exe_stem
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    if stem.is_empty() {
        return true;
    }
    [
        "ultragamingmode",
        "explorer",
        "dwm",
        "shellexperiencehost",
        "searchhost",
        "startmenuexperiencehost",
        "applicationframehost",
        "textinputhost",
        "lockapp",
        "taskmgr",
        "sihost",
        "csrss",
        "winlogon",
    ]
    .iter()
    .any(|excluded| stem.eq_ignore_ascii_case(excluded))
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

    const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    const WNODE_FLAG_TRACED_GUID: u32 = 0x0002_0000;
    const EVENT_TRACE_REAL_TIME_MODE: u32 = 0x0000_0100;
    const EVENT_TRACE_CONTROL_STOP: u32 = 1;
    const EVENT_CONTROL_CODE_ENABLE_PROVIDER: u32 = 1;
    const TRACE_LEVEL_INFORMATION: u8 = 4;

    const PROCESS_TRACE_MODE_REAL_TIME: u32 = 0x0000_0100;
    const PROCESS_TRACE_MODE_RAW_TIMESTAMP: u32 = 0x0000_1000;
    const PROCESS_TRACE_MODE_EVENT_RECORD: u32 = 0x1000_0000;

    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_ALREADY_EXISTS: u32 = 183;

    const DXGI_PRESENT_START_EVENT_ID: u16 = 42;
    const DXGKRNL_PRESENT_EVENT_ID: u16 = 184;
    const DXGKRNL_BASE_KEYWORD: u64 = 0x1;

    const MAX_TIMESTAMPS_PER_PID: usize = 250_000;
    const MAX_TRACKED_FOREGROUND_PIDS: usize = 16;
    const INVALID_TRACE_HANDLE_U64: u64 = u64::MAX;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq, Default)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // Microsoft-Windows-DXGI: {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
    const GUID_MICROSOFT_WINDOWS_DXGI: Guid = Guid {
        data1: 0xCA11_C036,
        data2: 0x0102,
        data3: 0x4A2D,
        data4: [0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9],
    };

    // Microsoft-Windows-DxgKrnl: {802EC45A-1E99-4B83-9920-87C98277BA9D}
    const GUID_MICROSOFT_WINDOWS_DXGKRNL: Guid = Guid {
        data1: 0x802E_C45A,
        data2: 0x1E99,
        data3: 0x4B83,
        data4: [0x99, 0x20, 0x87, 0xC9, 0x82, 0x77, 0xBA, 0x9D],
    };

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemProcessorPerformanceInformation {
        idle_time: i64,
        kernel_time: i64,
        user_time: i64,
        dpc_time: i64,
        interrupt_time: i64,
        interrupt_count: u32,
        reserved_pad: u32,
    }

    const _: () = assert!(std::mem::size_of::<SystemProcessorPerformanceInformation>() == 48);

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct WnodeHeader {
        buffer_size: u32,
        provider_id: u32,
        historical_context: u64,
        time_stamp: i64,
        guid: Guid,
        client_context: u32,
        flags: u32,
    }

    const _: () = assert!(std::mem::size_of::<WnodeHeader>() == 48);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTraceProperties {
        wnode: WnodeHeader,
        buffer_size: u32,
        minimum_buffers: u32,
        maximum_buffers: u32,
        maximum_file_size: u32,
        log_file_mode: u32,
        flush_timer: u32,
        enable_flags: u32,
        age_limit: i32,
        number_of_buffers: u32,
        free_buffers: u32,
        events_lost: u32,
        buffers_written: u32,
        log_buffers_lost: u32,
        real_time_buffers_lost: u32,
        logger_thread_id: isize,
        log_file_name_offset: u32,
        logger_name_offset: u32,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<EventTraceProperties>() == 120);

    #[repr(C)]
    struct TracePropertiesBuffer {
        props: EventTraceProperties,
        logger_name: [u16; 128],
        extra_space: [u16; 260],
    }

    impl TracePropertiesBuffer {
        fn new_realtime_qpc() -> Self {
            let mut buf: Self = unsafe { std::mem::zeroed() };
            buf.props.wnode.buffer_size = std::mem::size_of::<Self>() as u32;
            buf.props.wnode.client_context = 1; // QPC timestamps
            buf.props.wnode.flags = WNODE_FLAG_TRACED_GUID;
            buf.props.buffer_size = 64; // 64 KB ETW ring buffers
            buf.props.minimum_buffers = 4;
            buf.props.maximum_buffers = 32;
            buf.props.log_file_mode = EVENT_TRACE_REAL_TIME_MODE;
            buf.props.flush_timer = 1;
            buf.props.log_file_name_offset = 0; // strictly in-memory, zero .etl on disk
            buf.props.logger_name_offset = std::mem::size_of::<EventTraceProperties>() as u32;

            for (dst, ch) in buf
                .logger_name
                .iter_mut()
                .zip(ETW_PRESENT_SESSION_NAME.encode_utf16().chain(std::iter::once(0)))
            {
                *dst = ch;
            }
            buf
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EtwBufferContext {
        processor_index: u16,
        logger_id: u16,
    }

    const _: () = assert!(std::mem::size_of::<EtwBufferContext>() == 4);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTraceHeader {
        size: u16,
        field_type_flags: u16,
        version: u32,
        thread_id: u32,
        process_id: u32,
        time_stamp: i64,
        guid: Guid,
        processor_time: u64,
    }

    const _: () = assert!(std::mem::size_of::<EventTraceHeader>() == 48);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTrace {
        header: EventTraceHeader,
        instance_id: u32,
        parent_instance_id: u32,
        parent_guid: Guid,
        mof_data: *mut c_void,
        mof_length: u32,
        buffer_context: EtwBufferContext,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<EventTrace>() == 88);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }

    const _: () = assert!(std::mem::size_of::<TimeZoneInformation>() == 172);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TraceLogfileHeader {
        buffer_size: u32,
        version: u32,
        provider_version: u32,
        number_of_processors: u32,
        end_time: i64,
        timer_resolution: u32,
        maximum_file_size: u32,
        log_file_mode: u32,
        buffers_written: u32,
        log_instance_guid: Guid,
        logger_name: *mut u16,
        log_file_name: *mut u16,
        time_zone: TimeZoneInformation,
        boot_time: i64,
        perf_freq: i64,
        start_time: i64,
        reserved_flags: u32,
        buffers_lost: u32,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<TraceLogfileHeader>() == 280);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventDescriptor {
        id: u16,
        version: u8,
        channel: u8,
        level: u8,
        opcode: u8,
        task: u16,
        keyword: u64,
    }

    const _: () = assert!(std::mem::size_of::<EventDescriptor>() == 16);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHeader {
        size: u16,
        header_type: u16,
        flags: u16,
        event_property: u16,
        thread_id: u32,
        process_id: u32,
        time_stamp: i64,
        provider_id: Guid,
        event_descriptor: EventDescriptor,
        processor_time: u64,
        activity_id: Guid,
    }

    const _: () = assert!(std::mem::size_of::<EventHeader>() == 80);

    #[repr(C)]
    struct EventRecord {
        event_header: EventHeader,
        buffer_context: EtwBufferContext,
        extended_data_count: u16,
        user_data_length: u16,
        extended_data: *mut c_void,
        user_data: *mut c_void,
        user_context: *mut c_void,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<EventRecord>() == 112);

    type EventTraceBufferCallbackFn = unsafe extern "system" fn(*mut EventTraceLogfileW) -> u32;
    type EventRecordCallbackFn = unsafe extern "system" fn(*mut EventRecord);

    #[repr(C)]
    struct EventTraceLogfileW {
        log_file_name: *mut u16,
        logger_name: *mut u16,
        current_time: i64,
        buffers_read: u32,
        process_trace_mode: u32,
        current_event: EventTrace,
        logfile_header: TraceLogfileHeader,
        buffer_callback: Option<EventTraceBufferCallbackFn>,
        buffer_size: u32,
        filled: u32,
        events_lost: u32,
        event_record_callback: Option<EventRecordCallbackFn>,
        is_kernel_trace: u32,
        context: *mut c_void,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<EventTraceLogfileW>() == 448);

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lpModuleName: *const u8) -> *mut c_void;
        fn LoadLibraryExW(
            lpLibFileName: *const u16,
            hFile: *mut c_void,
            dwFlags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
    }

    type NtQuerySystemInformationFn =
        unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    type CreateWaitableTimerExWFn =
        unsafe extern "system" fn(*const c_void, *const u16, u32, u32) -> isize;
    type SetWaitableTimerFn = unsafe extern "system" fn(
        isize,
        *const i64,
        i32,
        *const c_void,
        *const c_void,
        i32,
    ) -> i32;
    type WaitForSingleObjectFn = unsafe extern "system" fn(isize, u32) -> u32;
    type CloseHandleFn = unsafe extern "system" fn(isize) -> i32;
    type QueryPerformanceCounterFn = unsafe extern "system" fn(*mut i64) -> i32;
    type QueryPerformanceFrequencyFn = unsafe extern "system" fn(*mut i64) -> i32;
    type GetCurrentProcessIdFn = unsafe extern "system" fn() -> u32;
    type GetLastErrorFn = unsafe extern "system" fn() -> u32;
    type OpenProcessFn = unsafe extern "system" fn(u32, i32, u32) -> isize;
    type QueryFullProcessImageNameWFn =
        unsafe extern "system" fn(isize, u32, *mut u16, *mut u32) -> i32;

    type GetForegroundWindowFn = unsafe extern "system" fn() -> isize;
    type GetWindowThreadProcessIdFn = unsafe extern "system" fn(isize, *mut u32) -> u32;

    type StartTraceWFn =
        unsafe extern "system" fn(*mut u64, *const u16, *mut EventTraceProperties) -> u32;
    type ControlTraceWFn =
        unsafe extern "system" fn(u64, *const u16, *mut EventTraceProperties, u32) -> u32;
    type EnableTraceEx2Fn = unsafe extern "system" fn(
        u64,
        *const Guid,
        u32,
        u8,
        u64,
        u64,
        u32,
        *const c_void,
    ) -> u32;
    type OpenTraceWFn = unsafe extern "system" fn(*mut EventTraceLogfileW) -> u64;
    type ProcessTraceFn =
        unsafe extern "system" fn(*const u64, u32, *const i64, *const i64) -> u32;
    type CloseTraceFn = unsafe extern "system" fn(u64) -> u32;

    struct ProbeApis {
        nt_query_system_info: NtQuerySystemInformationFn,
        create_waitable_timer_ex_w: CreateWaitableTimerExWFn,
        set_waitable_timer: SetWaitableTimerFn,
        wait_for_single_object: WaitForSingleObjectFn,
        close_handle: CloseHandleFn,
        qpc: QueryPerformanceCounterFn,
        qpf: QueryPerformanceFrequencyFn,
        get_current_pid: GetCurrentProcessIdFn,
        get_last_error: GetLastErrorFn,
        open_process: OpenProcessFn,
        query_full_process_image_name_w: QueryFullProcessImageNameWFn,
    }

    struct EtwApis {
        start_trace_w: StartTraceWFn,
        control_trace_w: ControlTraceWFn,
        enable_trace_ex2: EnableTraceEx2Fn,
        open_trace_w: OpenTraceWFn,
        process_trace: ProcessTraceFn,
        close_trace: CloseTraceFn,
        get_foreground_window: GetForegroundWindowFn,
        get_window_thread_process_id: GetWindowThreadProcessIdFn,
    }

    unsafe fn load_system_module(ascii_nul: &[u8], wide_name: &str) -> *mut c_void {
        let existing = unsafe { GetModuleHandleA(ascii_nul.as_ptr()) };
        if !existing.is_null() {
            return existing;
        }
        let wide: Vec<u16> = wide_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
    }

    unsafe fn proc_addr(module: *mut c_void, symbol_nul: &[u8]) -> Option<*mut c_void> {
        if module.is_null() {
            return None;
        }
        let p = unsafe { GetProcAddress(module, symbol_nul.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(p)
        }
    }

    fn probe_apis() -> Option<&'static ProbeApis> {
        static CACHE: OnceLock<Option<ProbeApis>> = OnceLock::new();
        CACHE
            .get_or_init(|| unsafe {
                let ntdll = load_system_module(b"ntdll.dll\0", "ntdll.dll");
                let kernel32 = load_system_module(b"kernel32.dll\0", "kernel32.dll");
                Some(ProbeApis {
                    nt_query_system_info: std::mem::transmute(proc_addr(
                        ntdll,
                        b"NtQuerySystemInformation\0",
                    )?),
                    create_waitable_timer_ex_w: std::mem::transmute(proc_addr(
                        kernel32,
                        b"CreateWaitableTimerExW\0",
                    )?),
                    set_waitable_timer: std::mem::transmute(proc_addr(
                        kernel32,
                        b"SetWaitableTimer\0",
                    )?),
                    wait_for_single_object: std::mem::transmute(proc_addr(
                        kernel32,
                        b"WaitForSingleObject\0",
                    )?),
                    close_handle: std::mem::transmute(proc_addr(kernel32, b"CloseHandle\0")?),
                    qpc: std::mem::transmute(proc_addr(
                        kernel32,
                        b"QueryPerformanceCounter\0",
                    )?),
                    qpf: std::mem::transmute(proc_addr(
                        kernel32,
                        b"QueryPerformanceFrequency\0",
                    )?),
                    get_current_pid: std::mem::transmute(proc_addr(
                        kernel32,
                        b"GetCurrentProcessId\0",
                    )?),
                    get_last_error: std::mem::transmute(proc_addr(kernel32, b"GetLastError\0")?),
                    open_process: std::mem::transmute(proc_addr(kernel32, b"OpenProcess\0")?),
                    query_full_process_image_name_w: std::mem::transmute(proc_addr(
                        kernel32,
                        b"QueryFullProcessImageNameW\0",
                    )?),
                })
            })
            .as_ref()
    }

    fn etw_apis() -> Option<&'static EtwApis> {
        static CACHE: OnceLock<Option<EtwApis>> = OnceLock::new();
        CACHE
            .get_or_init(|| unsafe {
                let sechost = load_system_module(b"sechost.dll\0", "sechost.dll");
                let advapi32 = load_system_module(b"advapi32.dll\0", "advapi32.dll");
                let user32 = load_system_module(b"user32.dll\0", "user32.dll");

                let resolve_etw = |sym: &[u8]| -> Option<*mut c_void> {
                    proc_addr(sechost, sym).or_else(|| proc_addr(advapi32, sym))
                };

                Some(EtwApis {
                    start_trace_w: std::mem::transmute(resolve_etw(b"StartTraceW\0")?),
                    control_trace_w: std::mem::transmute(resolve_etw(b"ControlTraceW\0")?),
                    enable_trace_ex2: std::mem::transmute(resolve_etw(b"EnableTraceEx2\0")?),
                    open_trace_w: std::mem::transmute(resolve_etw(b"OpenTraceW\0")?),
                    process_trace: std::mem::transmute(resolve_etw(b"ProcessTrace\0")?),
                    close_trace: std::mem::transmute(resolve_etw(b"CloseTrace\0")?),
                    get_foreground_window: std::mem::transmute(proc_addr(
                        user32,
                        b"GetForegroundWindow\0",
                    )?),
                    get_window_thread_process_id: std::mem::transmute(proc_addr(
                        user32,
                        b"GetWindowThreadProcessId\0",
                    )?),
                })
            })
            .as_ref()
    }

    struct WinHandleGuard {
        handle: isize,
        close_fn: CloseHandleFn,
    }

    impl Drop for WinHandleGuard {
        fn drop(&mut self) {
            if self.handle != 0 && self.handle != -1 {
                unsafe {
                    let _ = (self.close_fn)(self.handle);
                }
            }
        }
    }

    fn snapshot_cpu_perf_counters(apis: &ProbeApis) -> Vec<CpuPerfCounters> {
        let mut cap = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(64)
            .clamp(64, 1024);

        for _ in 0..3 {
            let mut raw = vec![SystemProcessorPerformanceInformation::default(); cap];
            let byte_len =
                (cap * std::mem::size_of::<SystemProcessorPerformanceInformation>()) as u32;
            let mut ret_len: u32 = 0;
            let status = unsafe {
                (apis.nt_query_system_info)(
                    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS,
                    raw.as_mut_ptr() as *mut c_void,
                    byte_len,
                    &mut ret_len,
                )
            };

            if status >= 0 {
                let count = (ret_len as usize)
                    / std::mem::size_of::<SystemProcessorPerformanceInformation>();
                raw.truncate(count.min(cap));
                return raw
                    .into_iter()
                    .map(|item| CpuPerfCounters {
                        kernel_time: item.kernel_time,
                        user_time: item.user_time,
                        dpc_time: item.dpc_time,
                        interrupt_time: item.interrupt_time,
                    })
                    .collect();
            }

            if status == STATUS_INFO_LENGTH_MISMATCH && cap < 1024 {
                cap = (cap * 2).min(1024);
                continue;
            }
            break;
        }

        Vec::new()
    }

    fn query_qpf(apis: &ProbeApis) -> Option<i64> {
        let mut freq: i64 = 0;
        let ok = unsafe { (apis.qpf)(&mut freq) };
        if ok != 0 && freq > 0 {
            Some(freq)
        } else {
            None
        }
    }

    fn query_qpc(apis: &ProbeApis) -> i64 {
        let mut ticks: i64 = 0;
        unsafe {
            let _ = (apis.qpc)(&mut ticks);
        }
        ticks
    }

    pub fn run_timer_dpc_probe_impl(
        samples: usize,
        lang: AppLanguage,
    ) -> Result<TimerDpcProbeResult, String> {
        let apis = probe_apis().ok_or_else(|| match lang {
            AppLanguage::Ru => {
                "Не удалось загрузить системные таймеры ядра Windows (ntdll/kernel32).".to_string()
            }
            AppLanguage::En => {
                "Failed to load Windows kernel timer APIs (ntdll/kernel32).".to_string()
            }
        })?;

        let qpc_freq = query_qpf(apis).ok_or_else(|| match lang {
            AppLanguage::Ru => "Счётчик QueryPerformanceFrequency недоступен.".to_string(),
            AppLanguage::En => "QueryPerformanceFrequency counter is unavailable.".to_string(),
        })?;

        let timer_res_ms = crate::backend::timer::query_timer_resolution().unwrap_or(15.625);
        let iters = if samples == 0 {
            120
        } else {
            samples.clamp(40, 250)
        };

        // Standard waitable timer (flags = 0) intentionally measures global Windows scheduler tick
        // fidelity (e.g. ~14.6 ms overshoot at 15.625 ms default tick vs ~0.15 ms at 0.500 ms locked).
        let raw_timer = unsafe {
            (apis.create_waitable_timer_ex_w)(
                std::ptr::null(),
                std::ptr::null(),
                0,
                TIMER_ALL_ACCESS,
            )
        };
        if raw_timer == 0 {
            let err = unsafe { (apis.get_last_error)() };
            return Err(match lang {
                AppLanguage::Ru => format!(
                    "Не удалось создать проверочный таймер ядра (CreateWaitableTimerExW: код {err})."
                ),
                AppLanguage::En => format!(
                    "Failed to create kernel waitable timer (CreateWaitableTimerExW: code {err})."
                ),
            });
        }
        let _timer_guard = WinHandleGuard {
            handle: raw_timer,
            close_fn: apis.close_handle,
        };

        let due_1ms_relative_100ns: i64 = -10_000;

        // Single warm-up wait to fault in timer wait paths before measuring spikes.
        unsafe {
            let _ = (apis.set_waitable_timer)(
                raw_timer,
                &due_1ms_relative_100ns,
                0,
                std::ptr::null(),
                std::ptr::null(),
                0,
            );
            let _ = (apis.wait_for_single_object)(raw_timer, 100);
        }

        let cpu_before = snapshot_cpu_perf_counters(apis);
        let mut overshoots_ms = Vec::with_capacity(iters);
        let ms_per_tick = 1000.0 / (qpc_freq as f64);

        for _ in 0..iters {
            let t0 = query_qpc(apis);
            let armed = unsafe {
                (apis.set_waitable_timer)(
                    raw_timer,
                    &due_1ms_relative_100ns,
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            };
            if armed == 0 {
                break;
            }
            unsafe {
                let _ = (apis.wait_for_single_object)(raw_timer, 100);
            }
            let t1 = query_qpc(apis);
            let elapsed_ms = ((t1 - t0).max(0) as f64) * ms_per_tick;
            overshoots_ms.push((elapsed_ms - 1.0).max(0.0));
        }

        let cpu_after = snapshot_cpu_perf_counters(apis);
        let dpc_pct = compute_dpc_interrupt_pct(&cpu_before, &cpu_after);

        if overshoots_ms.is_empty() {
            return Err(match lang {
                AppLanguage::Ru => "Не удалось собрать выборку задержки таймера.".to_string(),
                AppLanguage::En => "Failed to collect timer latency samples.".to_string(),
            });
        }

        Ok(compute_jitter_metrics(&overshoots_ms, timer_res_ms, dpc_pct))
    }

    fn query_process_exe_filename(probe: &ProbeApis, pid: u32) -> Option<String> {
        if pid == 0 || pid == 4 {
            return None;
        }
        let hproc = unsafe { (probe.open_process)(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if hproc == 0 {
            return None;
        }
        let _guard = WinHandleGuard {
            handle: hproc,
            close_fn: probe.close_handle,
        };

        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = unsafe {
            (probe.query_full_process_image_name_w)(hproc, 0, buf.as_mut_ptr(), &mut size)
        };
        if ok == 0 || size == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..(size as usize).min(buf.len())]);
        let base = full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&full)
            .trim()
            .to_string();
        if base.is_empty() {
            None
        } else {
            Some(base)
        }
    }

    fn query_foreground_3d_candidate_pid(
        probe: &ProbeApis,
        etw: &EtwApis,
        self_pid: u32,
    ) -> u32 {
        let hwnd = unsafe { (etw.get_foreground_window)() };
        if hwnd == 0 {
            return 0;
        }
        let mut pid: u32 = 0;
        unsafe {
            let _ = (etw.get_window_thread_process_id)(hwnd, &mut pid);
        }
        if pid == 0 || pid == 4 || pid == self_pid {
            return 0;
        }
        if let Some(exe_name) = query_process_exe_filename(probe, pid) {
            if is_excluded_shell_or_self_stem(&exe_name) {
                return 0;
            }
        }
        pid
    }

    fn session_name_utf16() -> Vec<u16> {
        ETW_PRESENT_SESSION_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    fn stop_etw_session_by_name(etw: &EtwApis) {
        let name_wide = session_name_utf16();
        let mut stop_buf = TracePropertiesBuffer::new_realtime_qpc();
        unsafe {
            let _ = (etw.control_trace_w)(
                0,
                name_wide.as_ptr(),
                &mut stop_buf.props,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }

    fn close_consumer_handle_once(etw: &EtwApis, consumer_slot: &AtomicU64) {
        let h = consumer_slot.swap(INVALID_TRACE_HANDLE_U64, Ordering::AcqRel);
        if !is_invalid_trace_handle(h) {
            unsafe {
                let _ = (etw.close_trace)(h);
            }
        }
    }

    fn is_invalid_trace_handle(h: u64) -> bool {
        #[cfg(target_pointer_width = "64")]
        {
            h == INVALID_TRACE_HANDLE_U64
        }
        #[cfg(target_pointer_width = "32")]
        {
            h == INVALID_TRACE_HANDLE_U64 || h == 0xFFFF_FFFF
        }
    }

    struct EtwSessionDropGuard<'a> {
        etw: &'a EtwApis,
        consumer_handle: &'a AtomicU64,
    }

    impl Drop for EtwSessionDropGuard<'_> {
        fn drop(&mut self) {
            stop_etw_session_by_name(self.etw);
            close_consumer_handle_once(self.etw, self.consumer_handle);
        }
    }

    struct EtwCollectorContext {
        active_fg_pid: AtomicU32,
        self_pid: u32,
        streams: Vec<(u32, PidPresentStream)>,
    }

    impl EtwCollectorContext {
        fn record_present_tick(&mut self, pid: u32, is_dxgi: bool, qpc_ts: i64) {
            if pid == 0 || pid == self.self_pid || qpc_ts <= 0 {
                return;
            }
            let current_fg = self.active_fg_pid.load(Ordering::Relaxed);
            if pid != current_fg {
                return;
            }

            if let Some((_, stream)) = self.streams.iter_mut().find(|(p, _)| *p == pid) {
                let dst = if is_dxgi {
                    &mut stream.dxgi_qpc
                } else {
                    &mut stream.dxgkrnl_qpc
                };
                if dst.len() < MAX_TIMESTAMPS_PER_PID {
                    dst.push(qpc_ts);
                }
                return;
            }

            if self.streams.len() >= MAX_TRACKED_FOREGROUND_PIDS {
                return;
            }
            let mut stream = PidPresentStream::default();
            if is_dxgi {
                stream.dxgi_qpc.reserve(4096);
                stream.dxgi_qpc.push(qpc_ts);
            } else {
                stream.dxgkrnl_qpc.reserve(4096);
                stream.dxgkrnl_qpc.push(qpc_ts);
            }
            self.streams.push((pid, stream));
        }
    }

    unsafe extern "system" fn etw_event_record_callback(record: *mut EventRecord) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if record.is_null() {
                return;
            }
            let rec = unsafe { &*record };
            let ctx_ptr = rec.user_context as *mut EtwCollectorContext;
            if ctx_ptr.is_null() {
                return;
            }

            let provider = rec.event_header.provider_id;
            let event_id = rec.event_header.event_descriptor.id;
            let is_dxgi = if provider == GUID_MICROSOFT_WINDOWS_DXGI
                && event_id == DXGI_PRESENT_START_EVENT_ID
            {
                true
            } else if provider == GUID_MICROSOFT_WINDOWS_DXGKRNL
                && event_id == DXGKRNL_PRESENT_EVENT_ID
            {
                false
            } else {
                return;
            };

            let pid = rec.event_header.process_id;
            let ts = rec.event_header.time_stamp;
            let ctx = unsafe { &mut *ctx_ptr };
            ctx.record_present_tick(pid, is_dxgi, ts);
        }));
    }

    pub fn run_etw_present_benchmark_impl(
        duration_secs: u32,
        cancel_flag: &AtomicBool,
        lang: AppLanguage,
    ) -> Result<FrameBenchStats, String> {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(cancelled_message(lang));
        }

        let probe = probe_apis().ok_or_else(|| match lang {
            AppLanguage::Ru => "Системные библиотеки Windows (kernel32/ntdll) недоступны.".to_string(),
            AppLanguage::En => "Windows system libraries (kernel32/ntdll) are unavailable.".to_string(),
        })?;
        let etw = etw_apis().ok_or_else(|| match lang {
            AppLanguage::Ru => "Подсистема трассировки Windows ETW (sechost/advapi32) недоступна.".to_string(),
            AppLanguage::En => "Windows ETW tracing subsystem (sechost/advapi32) is unavailable.".to_string(),
        })?;

        let qpc_freq = query_qpf(probe).ok_or_else(|| match lang {
            AppLanguage::Ru => "Счётчик QueryPerformanceFrequency недоступен.".to_string(),
            AppLanguage::En => "QueryPerformanceFrequency counter is unavailable.".to_string(),
        })?;

        let clamped_secs = duration_secs.clamp(5, 120);
        let self_pid = unsafe { (probe.get_current_pid)() };

        // Always clean up any orphaned session from an interrupted prior run first.
        stop_etw_session_by_name(etw);

        let name_wide = session_name_utf16();
        let mut start_props = TracePropertiesBuffer::new_realtime_qpc();
        let mut session_handle: u64 = 0;

        let mut rc = unsafe {
            (etw.start_trace_w)(&mut session_handle, name_wide.as_ptr(), &mut start_props.props)
        };
        if rc == ERROR_ALREADY_EXISTS {
            stop_etw_session_by_name(etw);
            std::thread::sleep(Duration::from_millis(35));
            start_props = TracePropertiesBuffer::new_realtime_qpc();
            rc = unsafe {
                (etw.start_trace_w)(
                    &mut session_handle,
                    name_wide.as_ptr(),
                    &mut start_props.props,
                )
            };
        }

        if rc == ERROR_ACCESS_DENIED {
            return Err(match lang {
                AppLanguage::Ru => "Недостаточно прав для запуска сессии ETW PresentMon (ERROR_ACCESS_DENIED = 5). Запустите UltraGamingMode от имени администратора.".to_string(),
                AppLanguage::En => "Administrator privileges are required to start the ETW PresentMon trace session (ERROR_ACCESS_DENIED = 5). Please run UltraGamingMode as Administrator.".to_string(),
            });
        }
        if rc != 0 {
            return Err(match lang {
                AppLanguage::Ru => format!("Не удалось запустить сессию ETW '{ETW_PRESENT_SESSION_NAME}' (код Win32: {rc})."),
                AppLanguage::En => format!("Failed to start ETW trace session '{ETW_PRESENT_SESSION_NAME}' (Win32 code: {rc})."),
            });
        }

        let consumer_handle_slot = AtomicU64::new(INVALID_TRACE_HANDLE_U64);
        let _session_guard = EtwSessionDropGuard {
            etw,
            consumer_handle: &consumer_handle_slot,
        };

        let rc_dxgi = unsafe {
            (etw.enable_trace_ex2)(
                session_handle,
                &GUID_MICROSOFT_WINDOWS_DXGI,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION,
                0,
                0,
                0,
                std::ptr::null(),
            )
        };
        let rc_dxgkrnl = unsafe {
            (etw.enable_trace_ex2)(
                session_handle,
                &GUID_MICROSOFT_WINDOWS_DXGKRNL,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION,
                DXGKRNL_BASE_KEYWORD,
                0,
                0,
                std::ptr::null(),
            )
        };
        if rc_dxgi != 0 && rc_dxgkrnl != 0 {
            return Err(match lang {
                AppLanguage::Ru => format!(
                    "Не удалось подписаться на провайдеры DXGI/DxgKrnl ETW (коды: {rc_dxgi} / {rc_dxgkrnl})."
                ),
                AppLanguage::En => format!(
                    "Failed to enable DXGI/DxgKrnl ETW providers (codes: {rc_dxgi} / {rc_dxgkrnl})."
                ),
            });
        }

        let initial_fg = query_foreground_3d_candidate_pid(probe, etw, self_pid);
        let mut collector = EtwCollectorContext {
            active_fg_pid: AtomicU32::new(initial_fg),
            self_pid,
            streams: Vec::with_capacity(4),
        };

        let mut open_name_wide = session_name_utf16();
        let mut logfile: EventTraceLogfileW = unsafe { std::mem::zeroed() };
        logfile.log_file_name = std::ptr::null_mut();
        logfile.logger_name = open_name_wide.as_mut_ptr();
        logfile.process_trace_mode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_EVENT_RECORD
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        logfile.event_record_callback = Some(etw_event_record_callback);
        logfile.context = (&mut collector as *mut EtwCollectorContext).cast::<c_void>();

        let opened_handle = unsafe { (etw.open_trace_w)(&mut logfile) };
        if is_invalid_trace_handle(opened_handle) {
            let err = unsafe { (probe.get_last_error)() };
            if err == ERROR_ACCESS_DENIED {
                return Err(match lang {
                    AppLanguage::Ru => "Доступ к чтению потока ETW запрещён (ERROR_ACCESS_DENIED = 5). Запустите приложение от имени администратора.".to_string(),
                    AppLanguage::En => "Access denied while opening real-time ETW consumer (ERROR_ACCESS_DENIED = 5). Please run as Administrator.".to_string(),
                });
            }
            return Err(match lang {
                AppLanguage::Ru => format!("Ошибка подключения к потоку ETW OpenTraceW (код Win32: {err})."),
                AppLanguage::En => format!("Failed to open real-time ETW trace consumer OpenTraceW (Win32 code: {err})."),
            });
        }
        consumer_handle_slot.store(opened_handle, Ordering::Release);

        let started_at = Instant::now();
        let target_duration = Duration::from_secs(clamped_secs as u64);
        let stop_signal = (Mutex::new(false), Condvar::new());
        let active_fg_ref = &collector.active_fg_pid;

        std::thread::scope(|scope| {
            let stop_ref = &stop_signal;
            let consumer_ref = &consumer_handle_slot;
            scope.spawn(move || {
                let (lock, cvar) = stop_ref;
                let mut finished = match lock.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                while !*finished {
                    let fg_pid = query_foreground_3d_candidate_pid(probe, etw, self_pid);
                    if fg_pid != 0 {
                        active_fg_ref.store(fg_pid, Ordering::Relaxed);
                    }
                    if cancel_flag.load(Ordering::Relaxed)
                        || started_at.elapsed() >= target_duration
                    {
                        stop_etw_session_by_name(etw);
                        close_consumer_handle_once(etw, consumer_ref);
                        break;
                    }
                    let wait_res = cvar.wait_timeout(finished, Duration::from_millis(50));
                    finished = match wait_res {
                        Ok((g, _)) => g,
                        Err(p) => p.into_inner().0,
                    };
                }
            });

            let trace_handles = [opened_handle];
            unsafe {
                let _ = (etw.process_trace)(
                    trace_handles.as_ptr(),
                    1,
                    std::ptr::null(),
                    std::ptr::null(),
                );
            }

            let (lock, cvar) = &stop_signal;
            let mut finished = match lock.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            *finished = true;
            cvar.notify_all();
        });

        // Ensure session and consumer handle are closed promptly before analyzing results.
        stop_etw_session_by_name(etw);
        close_consumer_handle_once(etw, &consumer_handle_slot);

        if cancel_flag.load(Ordering::Relaxed) {
            return Err(cancelled_message(lang));
        }

        let actual_secs = started_at.elapsed().as_secs_f64().max(0.1);
        let last_fg_pid = collector.active_fg_pid.load(Ordering::Relaxed);

        let Some((chosen_pid, provider_label, valid_intervals)) =
            select_best_pid_intervals(&collector.streams, last_fg_pid, qpc_freq)
        else {
            return Err(match lang {
                AppLanguage::Ru => format!(
                    "За {clamped_secs} с не зафиксировано 3D/DXGI-кадров активной игры. Убедитесь, что игра запущена, и переключитесь в её окно во время обратного отсчёта замера."
                ),
                AppLanguage::En => format!(
                    "No 3D/DXGI frames were captured during the {clamped_secs}s window. Make sure your game is running and switch into its window during the benchmark countdown."
                ),
            });
        };

        let target_name = query_process_exe_filename(probe, chosen_pid)
            .unwrap_or_else(|| format!("PID {chosen_pid}"));

        let mut stats = compute_frame_bench_stats(&valid_intervals, &target_name, actual_secs)
            .ok_or_else(|| match lang {
                AppLanguage::Ru => {
                    "Недостаточно стабильных кадров для расчёта 1% / 0.1% Low FPS. Переключитесь в окно запущенной игры на всё время замера."
                        .to_string()
                }
                AppLanguage::En => {
                    "Not enough valid frames captured to compute 1% / 0.1% Low FPS. Keep your running game focused during the capture window."
                        .to_string()
                }
            })?;

        stats.target_pid = chosen_pid;
        stats.provider_source = provider_label.to_string();
        Ok(stats)
    }

    fn cancelled_message(lang: AppLanguage) -> String {
        match lang {
            AppLanguage::Ru => "Замер ETW остановлен пользователем.".to_string(),
            AppLanguage::En => "ETW benchmark capture stopped by user.".to_string(),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    use std::sync::atomic::Ordering;

    pub fn run_timer_dpc_probe_impl(
        _samples: usize,
        _lang: AppLanguage,
    ) -> Result<TimerDpcProbeResult, String> {
        let res_ms = crate::backend::timer::query_timer_resolution().unwrap_or(0.500);
        Ok(build_demo_timer_dpc_probe(res_ms <= 1.0))
    }

    pub fn run_etw_present_benchmark_impl(
        _duration_secs: u32,
        cancel_flag: &AtomicBool,
        lang: AppLanguage,
    ) -> Result<FrameBenchStats, String> {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(match lang {
                AppLanguage::Ru => "Замер ETW остановлен пользователем.".to_string(),
                AppLanguage::En => "ETW benchmark capture stopped by user.".to_string(),
            });
        }
        Err(match lang {
            AppLanguage::Ru => {
                "Трассировка ETW PresentMon поддерживается только в среде Windows.".to_string()
            }
            AppLanguage::En => {
                "ETW PresentMon capture is only supported on Windows.".to_string()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_frame_bench_stats_percentiles_and_monotonic_low_fps_invariant() {
        // 190 fast frames (4.0 ms = 250 FPS), 9 moderate dips (10.0 ms), 1 heavy spike (25.0 ms)
        let mut intervals = vec![4.0; 190];
        intervals.extend(std::iter::repeat(10.0).take(9));
        intervals.push(25.0);

        let stats = compute_frame_bench_stats(&intervals, "cs2.exe", 15.0)
            .expect("valid 200-frame sample");
        assert_eq!(stats.target_name, "cs2.exe");
        assert_eq!(stats.sample_count, 200);
        assert!((stats.duration_secs - 15.0).abs() < 1e-9);
        assert!(stats.avg_fps > 200.0 && stats.avg_fps < 250.0);
        assert!(stats.low_0_1_pct_fps <= stats.low_1_pct_fps);
        assert!(stats.low_1_pct_fps <= stats.avg_fps);
        assert!((stats.low_0_1_pct_fps - 40.0).abs() < 1e-6); // worst 0.1% of 200 = 1 frame @ 25.0 ms -> 40 FPS

        // Pathological 99.5% fast + 0.5% massive freeze: invariant must STILL hold without inversion!
        let mut extreme = vec![2.0; 199];
        extreme.push(800.0);
        let ext_stats =
            compute_frame_bench_stats(&extreme, "dota2.exe", 10.0).expect("extreme spike stats");
        assert!(ext_stats.low_0_1_pct_fps <= ext_stats.low_1_pct_fps);
        assert!(ext_stats.low_1_pct_fps <= ext_stats.avg_fps);

        // Constant identical frame intervals (IEEE-754 rounding guard)
        let uniform = vec![1000.0 / 144.0; 60];
        let uni_stats =
            compute_frame_bench_stats(&uniform, "valorant.exe", 5.0).expect("uniform stats");
        assert!(uni_stats.low_0_1_pct_fps <= uni_stats.low_1_pct_fps);
        assert!(uni_stats.low_1_pct_fps <= uni_stats.avg_fps);
        assert!((uni_stats.avg_fps - 144.0).abs() < 1e-6);
        assert!((uni_stats.low_0_1_pct_fps - 144.0).abs() < 1e-6);
    }

    #[test]
    fn test_frame_bench_outlier_rejection_and_min_sample_threshold() {
        // Fewer than 15 valid frames after filtering <= 0.05 ms and > 2000.0 ms outliers -> None
        let mut noisy = vec![0.0, -3.0, 0.01, 0.05, 2000.01, 4500.0, f64::NAN, f64::INFINITY];
        noisy.extend(std::iter::repeat(5.0).take(14));
        assert!(compute_frame_bench_stats(&noisy, "game.exe", 5.0).is_none());

        // Adding the 15th valid frame (and boundary 2000.0 ms is valid, > 2000.0 is rejected)
        noisy.push(5.0);
        let stats = compute_frame_bench_stats(&noisy, "game.exe", 5.0)
            .expect("15 valid frames should succeed");
        assert_eq!(stats.sample_count, 15);
        assert!((stats.avg_frametime_ms - 5.0).abs() < 1e-9);
        assert!((stats.avg_fps - 200.0).abs() < 1e-9);
    }

    #[test]
    fn test_ab_comparison_deltas_and_bilingual_summary_formatting() {
        let slot_a = build_demo_frame_bench_stats(false);
        let slot_b = build_demo_frame_bench_stats(true);

        assert!(slot_a.low_0_1_pct_fps <= slot_a.low_1_pct_fps && slot_a.low_1_pct_fps <= slot_a.avg_fps);
        assert!(slot_b.low_0_1_pct_fps <= slot_b.low_1_pct_fps && slot_b.low_1_pct_fps <= slot_b.avg_fps);

        let cmp_ru = compare_ab_runs(&slot_a, &slot_b, AppLanguage::Ru);
        let cmp_en = compare_ab_runs(&slot_a, &slot_b, AppLanguage::En);

        assert!(cmp_ru.is_positive);
        assert!(cmp_ru.avg_fps_delta_pct > 5.0);
        assert!(cmp_ru.low_1_pct_delta_pct > 15.0);
        assert!(cmp_ru.low_0_1_pct_delta_pct > 20.0);
        assert!(cmp_ru.p99_frametime_delta_pct < -10.0);
        assert!((cmp_ru.p99_reduction_pct + cmp_ru.p99_frametime_delta_pct).abs() < 1e-12);

        assert!(cmp_ru.summary.contains("Avg FPS · +"));
        assert!(cmp_ru.summary.contains("1% Low · \u{2212}"));
        assert!(cmp_ru.summary.ends_with("P99 мс"));
        assert!(cmp_en.summary.ends_with("P99 ms"));
    }

    #[test]
    fn test_jitter_metrics_dpc_percentage_and_stream_fallback_isolation() {
        let base_probe = build_demo_timer_dpc_probe(false);
        let boost_probe = build_demo_timer_dpc_probe(true);
        assert!(boost_probe.timer_res_ms < base_probe.timer_res_ms);
        assert!(boost_probe.avg_overshoot_ms < base_probe.avg_overshoot_ms);
        assert!(boost_probe.p99_jitter_ms < base_probe.p99_jitter_ms);
        assert!(boost_probe.p99_jitter_ms <= boost_probe.max_spike_ms);
        assert_eq!(boost_probe.format_timer_res(AppLanguage::Ru), "0.500 мс");
        assert_eq!(boost_probe.format_timer_res(AppLanguage::En), "0.500 ms");

        // Empty / non-finite jitter guard
        let empty = compute_jitter_metrics(&[f64::NAN], 0.5, 145.0);
        assert_eq!(empty.sample_count, 0);
        assert_eq!(empty.dpc_interrupt_pct, 100.0);

        // DPC + ISR load calculation across 2 logical CPUs (200 ms = 2_000_000 x 100ns per CPU)
        let before = [
            CpuPerfCounters {
                kernel_time: 10_000_000,
                user_time: 5_000_000,
                dpc_time: 100_000,
                interrupt_time: 50_000,
            },
            CpuPerfCounters {
                kernel_time: 10_000_000,
                user_time: 5_000_000,
                dpc_time: 100_000,
                interrupt_time: 50_000,
            },
        ];
        let after = [
            CpuPerfCounters {
                kernel_time: 11_500_000,
                user_time: 5_500_000,
                dpc_time: 130_000,
                interrupt_time: 60_000,
            },
            CpuPerfCounters {
                kernel_time: 11_500_000,
                user_time: 5_500_000,
                dpc_time: 110_000,
                interrupt_time: 60_000,
            },
        ];
        // Total CPU delta = 4_000_000; DPC+ISR delta = (30k+10k) + (10k+10k) = 60_000 -> 1.50%
        let dpc_pct = compute_dpc_interrupt_pct(&before, &after);
        assert!((dpc_pct - 1.5).abs() < 1e-9);

        // ETW DXGI vs DxgKrnl stream isolation: DXGI wins when >= 15 intervals; DxgKrnl used only as fallback; never mixed
        let qpc_freq = 10_000_000i64; // 10 MHz -> 50_000 ticks = 5.0 ms, 100_000 ticks = 10.0 ms
        let dxgi_ticks: Vec<i64> = (0..20).map(|i| 1_000_000 + i * 50_000).collect();
        let dxgkrnl_ticks: Vec<i64> = (0..20).map(|i| 1_000_000 + i * 100_000).collect();

        let both = vec![(
            4242,
            PidPresentStream {
                dxgi_qpc: dxgi_ticks,
                dxgkrnl_qpc: dxgkrnl_ticks.clone(),
            },
        )];
        let (pid1, src1, iv1) = select_best_pid_intervals(&both, 4242, qpc_freq).unwrap();
        assert_eq!((pid1, src1, iv1.len()), (4242, "DXGI", 19));
        assert!(iv1.iter().all(|&dt| (dt - 5.0).abs() < 1e-9));

        let vulkan_only = vec![(
            7777,
            PidPresentStream {
                dxgi_qpc: Vec::new(),
                dxgkrnl_qpc: dxgkrnl_ticks,
            },
        )];
        let (pid2, src2, iv2) = select_best_pid_intervals(&vulkan_only, 7777, qpc_freq).unwrap();
        assert_eq!((pid2, src2, iv2.len()), (7777, "DxgKrnl", 19));
        assert!(iv2.iter().all(|&dt| (dt - 10.0).abs() < 1e-9));

        assert!(is_excluded_shell_or_self_stem("UltraGamingMode.exe"));
        assert!(is_excluded_shell_or_self_stem("explorer.exe"));
        assert!(!is_excluded_shell_or_self_stem("cs2.exe"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_live_windows_timer_dpc_probe_and_cancelled_etw_guard() {
        let probe = run_timer_dpc_probe_native(40).expect("live Windows timer/DPC probe");
        assert_eq!(probe.sample_count, 40);
        assert!(probe.timer_res_ms >= 0.4 && probe.timer_res_ms <= 20.0);
        assert!(probe.avg_overshoot_ms >= 0.0);
        assert!(probe.p99_jitter_ms >= probe.avg_overshoot_ms);
        assert!(probe.max_spike_ms >= probe.p99_jitter_ms);
        assert!((0.0..=100.0).contains(&probe.dpc_interrupt_pct));

        let cancelled = AtomicBool::new(true);
        let err_en = run_etw_present_benchmark_native(15, &cancelled, AppLanguage::En).unwrap_err();
        assert!(err_en.contains("stopped"));
    }
}
