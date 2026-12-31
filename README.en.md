<div align="center">

<img src="assets/icons/128x128@2x.png" width="84" height="84" alt="Ultra Gaming Mode" />

# Ultra Gaming Mode

**Pure native Rust + Slint 1.19.0 frame-pacing, DPC latency, and kernel scheduler optimizer for Windows 11 & 10.**  
One button → reboot → maximum FPS, flat 1% lows & minimal input lag. One button → reboot → Windows back to stock.  
Zero WebView2, zero DWM glass/blur, zero runtime PowerShell/WMI, `0%` idle background polling in tray, bilingual **RU / EN** UI, 100% reversible via `Backups\active_state.json` and an elevated `UltraGamingMode_Watchdog` (`HighestAvailable`), protecting **Windows Hello PIN**, **Zapret / WinDivert**, and **FACEIT, Vanguard, EAC & BattlEye**.

[![Release](https://img.shields.io/github/v/release/RagTagsky/Win11-Gaming-Optimizer?style=flat-square&label=Release&color=2563eb&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/RagTagsky/Win11-Gaming-Optimizer/ci.yml?branch=main&style=flat-square&label=CI%20Build&color=10b981&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/RagTagsky/Win11-Gaming-Optimizer/total?style=flat-square&label=Downloads&color=0ea5e9&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases)
[![Stars](https://img.shields.io/github/stars/RagTagsky/Win11-Gaming-Optimizer?style=flat-square&label=Stars&color=f59e0b&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/stargazers)
[![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20Slint%201.19-3b82f6?style=flat-square&logo=rust&logoColor=white&labelColor=0c0f14)](#why-ultra-gaming-mode)
[![License: MIT](https://img.shields.io/badge/License-MIT-64748b?style=flat-square&labelColor=0c0f14)](LICENSE)

[**🇷🇺 Русский (основной)**](README.md) · **🇺🇸 English** · [**📋 Changelog**](CHANGELOG.md) · [**🛡️ Security Policy**](SECURITY.md)

<br />

[**⬇️ Download Latest Release (Portable EXE / Setup / MSI)**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest) · [**📊 CS2 Benchmarks**](#-real-world-frame-time-benchmarks-cs2--source-2) · [**🛡️ Security & Build Verification**](#️-security-anti-cheat-safety--build-verification)

<br />

<img src="assets/screenshots/hero-dashboard.png" width="920" alt="Ultra Gaming Mode — Tactical HUD & Live RAM / Standby Bar" />

</div>

---

### One-Line PowerShell Quick Launch (SHA-256 Verified)

Downloads the latest portable `UltraGamingMode.exe` from GitHub Releases, verifies its cryptographic `SHA-256` checksum against `SHA256SUMS.txt`, and launches it:

```powershell
$rel = "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest/download"
Invoke-WebRequest "$rel/UltraGamingMode.exe" -OutFile "$env:TEMP\UltraGamingMode.exe"
$expected = ((Invoke-WebRequest "$rel/SHA256SUMS.txt" -UseBasicParsing).Content -split "`n" | Select-String "UltraGamingMode\.exe$").Line.Split(" ")[0].Trim()
$actual = (Get-FileHash "$env:TEMP\UltraGamingMode.exe" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected.ToLower()) { Start-Process "$env:TEMP\UltraGamingMode.exe" } else { throw "SHA-256 mismatch!" }
```

Or download directly from [**GitHub Releases**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest):
- **`UltraGamingMode.exe`** — single-file portable executable (100% pure native Rust + Win32/NTAPI engine; zero PowerShell or WMI runtime dependency).
- **`UltraGamingMode-Setup.exe`** / **`UltraGamingMode.msi`** — native NSIS and WiX installers.
- **Zero-Elevation Preview (`--demo-mode`):** Run `UltraGamingMode.exe --demo-mode` (or `--demo-mode --lang=en`) to explore the 5-tab UI, Mini HUD, and themes safely without UAC prompts or touching host settings.
- **Winget / Scoop (`TODO`):** Manifest templates live in [`packaging/`](packaging/README.md); upstream submissions to `ScoopInstaller/Extras` and `microsoft/winget-pkgs` are queued pending upstream PR review.

---

## ⚡ Why Ultra Gaming Mode?

- **One-Button Philosophy:** One click on **Enable Gaming Mode** → reboot → clean gaming session with max FPS, flat 1% lows, and minimal input lag. One click on **Restore Normal Mode** → reboot → Windows back to stock.
- **Pure Native Rust + Slint 1.19.0 (`0%` Idle Tray Polling):** Zero WebView2, zero Electron, zero runtime PowerShell/WMI, and strictly opaque rendering (`alpha == 255`, no `Mica`/`Acrylic` DWM blur). Memory polling stops completely (`0.0%` CPU) when hidden in tray, minimized, or off the Overview tab.
- **Clean 5-Tab UI & `Mini HUD` (`388×248`):** Overview, Processes, Services, Settings, and Maintenance — plus `F10` compact `Mini HUD`, auto-detected **RU / EN** UI, `0.500 ms` timer lock (`NtSetTimerResolution`), 1-click kernel `Standby List` purge (`NtSetSystemInformation`), and **Copy Session Report** in the About & Integrity modal (anonymized Markdown summary for Discord/Reddit).
- **Silent Reboot Optimizations Inside One Button:** Native **AMD ADLX** (`amdadlx64.dll` via `LOAD_LIBRARY_SEARCH_SYSTEM32`: Anti-Lag ON, Chill/FRTC/MLAA OFF, discrete RDNA Min Clock floor `Max - 150 MHz`), **NVIDIA PowerMizer** (`Prefer Maximum Performance` + `Per-Core DPC` + HAGS), per-game `DirectX\UserGpuPreferences` (`GpuPreference=2;`), `Flip + VRR` with native MPO, DWM transparency & GameBar/GameDVR hook suppression, 14-app VRAM hog startup preset, non-Core-0 **PCIe IRQ Affinity** (`DevicePolicy=4` for GPU, USB xHCI, NIC, NVMe), USB 8K power tuning, NVMe APST `0 ms`, `>= 32 GB` Memory Compression guard, and low-latency NIC tuning.
- **100% Reversible & Crash-Proof Convergence:** Snapshots original state into `Backups\active_state.json` and `Backups\debloat_snapshot.json` plus a best-effort Windows System Restore Point (`srclient.dll`) before any mutation, then arms the elevated interactive `UltraGamingMode_Watchdog` (`HighestAvailable`, `--watchdog-boot`) with `HKLM\...\RunOnce` fallback (`--boot-gaming`). Converged `System + User` restore and corrupt-state backup/recovery (`active_state.corrupt.bak`) guarantee clean recovery even after power loss.
- **Unbreakable Safety Guards:** 100 protected services and 54 target processes (+ immutable OS core guards) protect **Windows Hello PIN** (`NgcSvc`, `NgcCtnrSvc`, `WbioSrvc`, `wlidsvc`, `CredentialEnrollmentManagerUserSvc`, `TextInputManagementService`), **Zapret / WinDivert** (`zapret`, `WinDivert`, `WinDivert14`, `winws`, `winws2` + `RFC 1323 TCP Timestamps`), anti-cheats (`FACEIT`, `vgk`/`vgc` with `VBS/HVCI` guard, `EasyAntiCheat`, `BattlEye`), `obs64`, `audiodg`, `steamwebhelper`, `NVDisplay.Container`, and `UltraGamingMode`.

---

## ⚖️ Comparison with Alternatives

| Feature | **Ultra Gaming Mode** | **Chris Titus WinUtil** | **AtlasOS / Custom ISOs** | **Electron / WebView2 Tweakers** |
|:---|:---:|:---:|:---:|:---:|
| **Fresh Windows Reinstall Needed** | No | No | Requires clean OS install / Playbook | No |
| **Crash-Proof Auto-Rollback** | **Yes (`active_state.json` + `HighestAvailable` + `RunOnce`)** | No (manual restore points) | No (permanent component removal) | Rare / partial |
| **Engine & Tray Overhead** | **Native Rust + Slint 1.19 (`0%` tray CPU, zero PS/WMI)** | PowerShell Runspace GUI | No live controller | `180–450 MB` RAM (Chromium) |
| **Silent Hardware Pipeline (`ADLX`, `IRQ`, `NVMe`, `NIC`)** | **Built into 1 button with full rollback** | Limited | Static one-way tweaks | Often partial / irreversible |
| **`Zapret` / `WinDivert` & `Windows Hello PIN` Safety** | **Built-in + preserves `RFC 1323 Timestamps`** | No | Risk of breaking OS services | Rare |
| **Live `0.500 ms` Timer & `Standby RAM` Bar** | **Built-in (Win32 / NTAPI)** | No | External tools required | Often bundles 3rd-party `.exe` |
| **FACEIT / Vanguard / EAC Compatibility** | **100% (100-service whitelist + VBS/HVCI + IFEO)** | Depends on selected tweaks | Frequent Vanguard / VBS issues | Varies |
| **Open Source, SHA-256 & Provenance** | **MIT + GitHub Attestation + SHA-256** | MIT | Open Playbooks | Frequently closed-source |

---

## 🎨 5-Tab Interface, `Mini HUD` & 8 Opaque Themes

Includes **8 strictly opaque themes** (`alpha == 255`: 5 dark — *Dark Classic*, *OLED Obsidian*, *Tactical Emerald*, *Calm Graphite*, *Midnight Violet*; and 3 light — *Light Classic*, *Daylight Warm*, *Frost Slate*) with DWM border synchronization, plus optional **Tactical HUD** geometry (`4px` corners, corner brackets, zero shadow blur, and `Cascadia Code` readouts).

| Full Window (`960×680`, Tactical HUD Mode) | Compact `Mini HUD` (`388×248`, `F10`) |
|:---:|:---:|
| <img src="assets/screenshots/hero-dashboard.png" width="540" alt="Ultra Gaming Mode Overview" /> | <img src="assets/screenshots/mini-hud.png" width="320" alt="Compact Mini HUD 388x248" /> |

---

## 📊 Real-World Frame-Time Benchmarks (`CS2 · Source 2`)

Captured with the **Source 2** engine profiler across an identical 121-second 5v5 benchmark run (`Ryzen 5 5600X · RX 6600 · 32 GB DDR4-3600 · NVMe PCIe 4.0 · Windows 11 Pro`):

| Metric | Stock Windows 11 | **Ultra Gaming Mode** | Delta / Gain | In-Game Impact |
|:---|:---:|:---:|:---:|:---|
| **Average FPS (`FPS: Avg`)** | `443.8 FPS` | **`477.1 FPS`** | **`+33.3 FPS (+7.5%)`** | Higher sustained throughput over identical run |
| **`Present_RenderDevice` (`1s max P95`)** | `4.23 ms` | **`2.57 ms`** | **`-1.66 ms (-39.2%)`** | 39.2% lower swapchain & input presentation spikes |
| **`Frame Boundary` (`1s max P95` Sync)** | `5.78 ms` | **`3.67 ms`** | **`-2.11 ms (-36.5%)`** | Eliminates CPU thread synchronization stalls |
| **`Client Rendering` (`1s max P95`)** | `6.27 ms` | **`4.04 ms`** | **`-2.23 ms (-35.6%)`** | Smoother draw submission in heavy utility/smokes |
| **`Networking` (`Active P99`)** | `0.57 ms` | **`0.45 ms`** | **`-0.12 ms (-21.1%)`** | Faster packet processing via Winsock AFD & RSS |

<details>
<summary><b>📈 Expand full 15-metric Source 2 table & Low-End Rig analysis (8 GB RAM + HDD)</b></summary>

<br />

| Metric | Stock Windows 11 | Ultra Gaming Mode | Delta |
|:---|:---:|:---:|:---:|
| **Total Rendered Frames (`121s`)** | `53,636` | `57,504` | `+3,868 (+7.2%)` |
| **Average FrameTime (`FrameTotal Avg`)** | `2.25 ms` | `2.10 ms` | `-0.15 ms (-6.7%)` |
| **1s Max FrameTime (`FrameTotal P50 / P95`)** | `6.23 / 8.64 ms` | `5.57 / 8.28 ms` | `-0.66 ms (-10.6%)` |
| **`Present_RenderDevice` (`All frames P99`)** | `1.43 ms` | `1.16 ms` | `-0.27 ms (-18.9%)` |
| **`Frame Boundary` (`All frames P99`)** | `2.11 ms` | `1.91 ms` | `-0.20 ms (-9.5%)` |
| **`Client Rendering` (`All frames P99`)** | `2.44 ms` | `2.22 ms` | `-0.22 ms (-9.0%)` |
| **`Client Simulation` (`All frames P99`)** | `1.01 ms` | `0.88 ms` | `-0.13 ms (-12.9%)` |
| **`ClientSimulateTick` (`1s max P95`)** | `0.84 ms` | `0.72 ms` | `-0.12 ms (-14.3%)` |
| **`Server Simulation` (`1s max P95`)** | `3.53 ms` | `3.33 ms` | `-0.20 ms (-5.7%)` |
| **`Panorama UI` (`PanoramaTextPango P99`)** | `0.43 ms` | `0.24 ms` | `-0.19 ms (-44.2%)` |

#### Budget Hardware & Low-RAM Guard (`Intel Core i3-2100 2C/4T · RX 570 · 8 GB DDR3 · 1 TB HDD`)
- **Mechanical HDD 100% Active Time Eliminated:** halting `SysMain`, `WSearch`, `ScheduledDefrag`, and background scans drops idle disk active time from `100%` to **`0–2%`**.
- **Low-RAM Guard (`<= 8 GB` / `<= 8.5 GiB`):** `LowRamProfile` automatically keeps `MemoryCompression` and `DisablePagingExecutive` safe on 8 GB rigs while halting non-essential services and background hogs (`CPMINCORES 100` + `PROCTHROTTLEMIN 100` `Low-Core Guard` prevents CPU downclocking).

</details>

---

## 🛡️ Security, Anti-Cheat Safety & Build Verification

1. **100% Safe for Anti-Cheats (FACEIT AC, Riot Vanguard, EasyAntiCheat, BattlEye, VAC):**
   - Never injects DLLs, never reads/writes game process memory, never installs custom kernel drivers, and never intercepts game packets.
   - Game priorities for 15 titles use documented Windows `Image File Execution Options\...\PerfOptions` keys, anti-cheat services (`FACEIT`, `vgk`, `vgc`, `EasyAntiCheat`, `BEService`) stay locked in the immutable whitelist, and `VBS / HVCI` is automatically preserved whenever `vgk`/`vgc` or `FACEIT` is detected.
2. **Windows Hello PIN, Zapret DPI & Media App Protection:**
   - **Windows Hello PIN** services (`NgcSvc`, `NgcCtnrSvc`, `WbioSrvc`, `wlidsvc`, `CredentialEnrollmentManagerUserSvc`, `TextInputManagementService`) are protected at both code and config levels.
   - **Zapret / WinDivert** (`zapret`, `WinDivert`, `WinDivert14`, `winws`, `winws2`) and `RFC 1323 TCP Timestamps` are automatically preserved; `obs64`, `audiodg`, `steamwebhelper`, `NVDisplay.Container`, `UltraGamingMode`, `camsvc`, `CaptureService`, and `cbdhsvc` are unconditionally protected.
3. **Verify Checksums & GitHub Build Provenance Attestation:**
   - The only outbound network request checks `api.github.com/repos/RagTagsky/Win11-Gaming-Optimizer/releases/latest` (enforcing `github.com` host validation, strict TLS, and `SHA-256` verification before launching any update).
   ```powershell
   Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256
   gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
   ```
   - **VirusTotal (`SHA-256`):** Direct SHA-256 hash lookup links (`https://www.virustotal.com/gui/file/<sha256>`) for `UltraGamingMode.exe`, `UltraGamingMode-Setup.exe`, and `UltraGamingMode.msi` are published automatically in every [GitHub Release](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest). See [SECURITY.md](SECURITY.md) for details.

---

## 🧭 Application Overview (5 Tabs)

| Tab | What's Inside |
|:---|:---|
| **1. Overview** | AAA Gaming Mode status, single-button **Enable Gaming Mode / Restore Normal Mode**, PC reboot trigger, 4-stage pipeline summary (`Graphics & DWM`, `Kernel & HID Input`, `Memory & Timer`, `Network & DPI Shield`), `0.500 ms` timer lock, live `RAM / Standby` breakdown bar with 1-click purge, and built-in GitHub Releases updater. |
| **2. Processes** | Aggregated running process list with RAM footprint, **183 bilingual descriptions** (`process_descriptions.json`), **54 target processes** (including the 14-app VRAM hog startup preset), search/filter pills, and locked protection for OS core, anti-cheats, media tools, and `Zapret`. |
| **3. Services** | Hardware presets (`Wi-Fi` with active link check, `Bluetooth`, `FACEIT AC`, `Webcam`, `Xbox / Store`, `VPN / PPPoE`, `Printer`), **328 bilingual service descriptions** (`service_descriptions.json`), **200 target non-essential services**, and immutable protection for **100 core/audio/network/Windows Hello/anti-cheat services**. |
| **4. Settings** | Interface language (`Русский` / `English`), 4×2 grid of **8 opaque themes**, **Tactical HUD** toggle, `Mini HUD` launcher, UAC-free elevated autostart (`--tray`), auto-lock `0.500 ms` timer, `Standby` auto-purge threshold (`512–16384 MB`), and **About & Integrity** modal (with **Copy Session Report**). |
| **5. Maintenance** | `Standby RAM` purge, native engine & config self-diagnostics (`Verify Configs`), service restore from snapshot, GPU shader cache flush (DirectX / NVIDIA / AMD / Intel), `DWM` display stack reset, and reversible **30-Tweak Win11 Debloat**. |

---

## 🔬 Architecture, Silent Gaming Pipeline & Building from Source

<details>
<summary><b>🛡️ Snapshot, System Restore Point & HighestAvailable Watchdog Lifecycle</b></summary>

<br />

```
[Stock Windows] ──(1 Button)──> [Restore Point + active_state.json + debloat_snapshot.json] ──(Reboot)──> [AAA Gaming Mode]
       ▲                                                                                                          │
       └──────────────(1-Click Restore or HighestAvailable / RunOnce Watchdog, converged System+User)─────────────┘
```

Before changing any service or registry key, `Backups\active_state.json` and `Backups\debloat_snapshot.json` capture exact service startup types, origin-segregated startup quarantine (`HKCU`/`HKLM`/`WOW6432Node Run`, `.lnk`/`.url`, `UWP AppModel`), power scheme, `IRQ Affinity`, `Storage/USB/NVMe`, `ADLX`, `UserGpuPreferences`, `NTFS`, `DPC`, `HID`, `BCDedit`, and `TCP/AFD` state, alongside a best-effort Windows System Restore Point (`srclient.dll`). Corrupt `active_state.json` files are automatically backed up to `Backups\active_state.corrupt.bak` and recovered via baseline restore. Immediately after saving the snapshot, the elevated interactive Task Scheduler watchdog `UltraGamingMode_Watchdog` (`HighestAvailable`, `--watchdog-boot`) is armed with `HKLM\...\RunOnce` (`--boot-gaming` / `--watchdog-restore`) as fallback; restoring converges both `System` and `User` scopes cleanly back to `Restored`.

</details>

<details>
<summary><b>⚙️ Full Breakdown of Gaming Mode Hardware, Kernel & Network Modules</b></summary>

<br />

1. **GPU & VRAM (`amd_adlx.rs`, `gpu_preferences.rs`, `registry_tweaks.rs`, `kernel_power_gpu.rs`, `config.rs`):**
   - **AMD ADLX (`amdadlx64.dll` via `LOAD_LIBRARY_SEARCH_SYSTEM32`):** enables Radeon `Anti-Lag`, disables `Chill` / `FRTC` / `MLAA`, and raises discrete RDNA Min Clock floor to `Max - 150 MHz` without altering max clocks, voltages, or fan curves; enforces the **RDNA2 / Source 2 HAGS guard** (never forces `HwSchMode=2`, resets `2 -> 1`) and turns off `EnableUlps=0`, `EnableAspmL0s/L1=0`, `StutterMode=0`, and `PP_SclkDeepSleepDisable=1`.
   - **NVIDIA:** `PowerMizerEnable=1`, `PowerMizerLevel=1`, `PowerMizerLevelAC=1`, `PerfLevelSrc=0x2222` (Prefer Maximum Performance), `RmGpsPsEnablePerCpuCoreDpc=1`, `SendTelemetryData=0`, `HwSchMode=2` (HAGS), and 10 GB shader cache check/override.
   - **DirectX, DWM & Startup:** auto-discovers up to 64 installed games (GameConfigStore, Steam VDF, Riot, known titles) for `DirectX\UserGpuPreferences` (`GpuPreference=2;`), applies `DirectXUserGlobalSettings` (`SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;`), keeps **MPO native** (flicker-free HDR/VRR & OBS compatibility), disables DWM transparency (`EnableTransparency=0`), suppresses `GameBar` / `GameDVR` hooks, and applies the one-time **14-app VRAM hog startup preset** (`VramPresetVersion: 1`).
2. **Kernel, Timer, RAM & Input (`timer.rs`, `kernel_power_gpu.rs`, `storage_input.rs`, `registry_tweaks.rs`):**
   - Locks `NtSetTimerResolution` at `0.500 ms` and enforces the **Ryzen Invariant TSC `bcdedit` guard** (deletes `disabledynamictick` and `tscsyncpolicy` overrides; refuses to restore poisoned timer flags).
   - Activates Ultimate/High Performance power plan (`CPMINCORES=100`, `EPP=0`, `PROCTHROTTLEMAX=100`, `Low-Core Guard` `PROCTHROTTLEMIN=100`).
   - Tunes `Win32PrioritySeparation=0x26`, `PowerThrottlingOff=1`, `MMCSS` (`Games` + `Audio`), `MouseDataQueueSize=100` / `KeyboardDataQueueSize=100` (8000 Hz buffer without altering pointer curve), and `IFEO PerfOptions` (`CpuPriorityClass=3`, `IoPriority=3`, `PagePriority=5`) for 15 games.
   - Purges Standby RAM via `NtSetSystemInformation` (`MemoryPurgeStandbyList`) + `EmptyWorkingSet`, disables `EnableSuperfetch=0` / Memory Compression strictly on `>= 32 GB` RAM, and enforces `LowRamProfile` (`<= 8 GB` / `<= 8.5 GiB`) so low-RAM systems keep `MemoryCompression` and `DisablePagingExecutive` intact.
3. **PCIe IRQ Affinity, USB 8K, NVMe & Network Stack (`irq_affinity.rs`, `storage_input.rs`, `net_stack.rs`):**
   - Configures PCIe MSI + non-Core-0 **IRQ Affinity** (`DevicePolicy=4` + `AssignmentSetOverride`) across separate physical cores for GPU, USB xHCI, NIC, and NVMe on `>= 4` physical cores (NVMe assigned on `>= 5` physical cores).
   - Disables USB Selective Suspend, USB 3 Link Power Management, and `ROOT_HUB30` / xHCI power management for `1000–8000 Hz` peripherals; sets **NVMe APST** idle timeout & latency tolerance to `0 ms`.
   - Applies `TCPNoDelay=1`, `TcpAckFrequency=1`, Winsock **AFD Fast-Path** (`65536`), `MaxNumRssCpus=4` / `rss=enabled` / `ecncapability=disabled`, **11 NIC driver offload/power settings** (`*FlowControl`, `*InterruptModeration`, `*EEE`, `EnableGreenEthernet`, `PowerSavingMode`, `*RscIPv4`, `*RscIPv6`, `*WakeOnMagicPacket`, `*WakeOnPattern`, `*PMARPOffload`, `*PMNSOffload`), PCIe NIC MSI Mode, and automatic `RFC 1323 Timestamps` preservation when `Zapret / WinDivert` is active.
4. **Config, Quarantine, ETW & Debloat (`scm_manager.rs`, `startup_quarantine.rs`, `debloat.rs`, `config.rs`):**
   - **200** non-essential services, **100** protected services, **54** processes with origin-segregated startup quarantine, **6** ETW telemetry autologgers (`ETW_TELEMETRY_AUTOLOGGERS`), and **30** reversible Win11 debloat tweaks (`DEBLOAT_TARGETS` + honest `WSAIFabricSvc` handling).

</details>

<details>
<summary><b>🔨 CLI Flags, Building from Source & Running Tests</b></summary>

<br />

Native GUI launch flags:
```powershell
UltraGamingMode.exe --demo-mode                   # Preview UI without UAC or OS edits
UltraGamingMode.exe --demo-mode --lang=en --hud   # English UI in Tactical HUD mode
UltraGamingMode.exe --demo-mode --mini-hud        # Launch directly in Mini HUD (388×248)
UltraGamingMode.exe --demo-mode --tab=0..4        # Open specific tab (0=Overview .. 4=Maintenance)
UltraGamingMode.exe --tray                        # Start silently in the system tray
UltraGamingMode.exe --watchdog-boot               # Headless boot session & rollback watchdog
```

Requires **Rust (`stable-x86_64-pc-windows-msvc`)** and **Visual Studio C++ Build Tools** (see [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines):

```powershell
$env:RUSTFLAGS = "-D warnings"
cargo check --all-targets --color never
cargo test --color never
Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue

# Build release portable binary & installers
.\Build-Release.ps1 -Tag v5.2.0
```

</details>

---

## ⭐ Support the Project

If **Ultra Gaming Mode** improved your frame pacing and eliminated micro-stutters, consider giving the repository a **⭐ Star** on GitHub, sharing your numbers via the [Benchmark Result form](.github/ISSUE_TEMPLATE/benchmark_result.yml), and sharing it with your squad!

<div align="center">

[![Star History Chart](https://api.star-history.com/svg?repos=RagTagsky/Win11-Gaming-Optimizer&type=Date)](https://star-history.com/#RagTagsky/Win11-Gaming-Optimizer&Date)

</div>

---

## 👤 Author & License

- **Author:** [RagTagsky](https://github.com/RagTagsky) · [ragtagsky.xyz](https://ragtagsky.xyz)
- **Code License:** [**MIT License**](LICENSE)
- **GUI Framework:** [Slint UI](https://slint.dev/) (`LicenseRef-Slint-Royalty-free-2.0`)
