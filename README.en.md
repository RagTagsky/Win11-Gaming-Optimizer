<div align="center">

<img src="assets/icons/128x128@2x.png" width="84" height="84" alt="Ultra Gaming Mode" />

# Ultra Gaming Mode

**Native Rust + Slint frame-pacing, DPC latency, and kernel scheduler optimizer for Windows 11 & 10.**  
Zero WebView2, zero DWM glass/blur overhead, `0%` background polling in tray, bilingual **RU / EN** UI, transparent **Dry-Run Change Preview**, 100% reversible via JSON snapshots and a crash-proof `HKLM\RunOnce` + `SYSTEM` watchdog, with built-in **Zapret / WinDivert** DPI protection and full **FACEIT, Vanguard, EAC & VAC** safety.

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
- **`UltraGamingMode.exe`** — single-file portable executable (100% pure native Rust + Win32 FFI engine; zero PowerShell or WMI runtime dependency).
- **`UltraGamingMode-Setup.exe`** / **`UltraGamingMode.msi`** — native NSIS and WiX installers.
- **Zero-Elevation Preview (`--demo-mode`):** Run `UltraGamingMode.exe --demo-mode` (or `--demo-mode --lang=en`) to explore the full UI, Dry-Run tab, and themes safely without UAC prompts or touching host settings.
- **Winget / Scoop (`TODO`):** Manifest templates live in [`packaging/`](packaging/README.md); upstream submissions to `ScoopInstaller/Extras` and `microsoft/winget-pkgs` are queued pending upstream PR review.

---

## ⚡ Why Ultra Gaming Mode?

- **Pure Native Rust + Slint 1.19 (Zero WebView2, Zero Glass Overhead):** ~15 MB standalone binary rendered with strictly opaque surfaces (no `Mica` / `Acrylic` DWM blur) and `0.0%` background CPU polling when minimized to the system tray.
- **Bilingual `RU / EN` UI with Auto-Detection:** Defaults to Russian on RU/CIS Windows locales and English everywhere else, with an instant `RU / EN` titlebar toggle, Settings selector, and `--lang=ru|en` CLI override.
- **Dry-Run Preview Tab & About / Integrity Modal:** Inspect every service, background process, registry tweak, protection boundary, and rollback mechanism tailored to your hardware *before* applying Gaming Mode.
- **100% Reversible & Crash-Proof (`HKLM\RunOnce` + `SYSTEM` Watchdog):** Captures a complete JSON state snapshot (`Backups\active_state.json`) before touching a single service or registry value. Even after a power outage or BSOD, Windows automatically restores stock settings on next boot/logon.
- **Tactical `Mini HUD` (`388×248`) & Live `RAM / Standby` Bar:** Instant `F10` compact mode, `0.500 ms` system timer lock (`NtSetTimerResolution`), and 1-click kernel `Standby List` purge (`NtSetSystemInformation`).
- **One-Click `Copy Report` for Discord & Reddit:** Copies a clean anonymized Markdown session summary (OS, CPU, GPU, cleared Standby RAM, timer resolution, duration, and Watchdog status — automatically redacting usernames and user paths).
- **Ironclad 95-Service Whitelist & DPI Bypass Protection:** Protects **Zapret / WinDivert / `winws` / `winws2`** (preserving `RFC 1323 TCP Timestamps`), anti-cheat services, microphone permissions (`camsvc`), `PrtSc` Snipping Tool (`CaptureService`, `cbdhsvc`), `1000–8000 Hz` mice, and iPhone USB tethering.
- **Hardware-Aware Auto-Adaptation:** Detects CPU topology (core unparking + `Low-Core Guard`), discrete GPU (`MSI Mode` + AMD `ULPS/DXNAVI` + NVIDIA `Per-Core DPC` + HDR/OBS-safe `Flip Model`), `8 GB Low-RAM Guard`, and mechanical `HDD` thrash protection.

---

## ⚖️ Comparison with Alternatives

| Feature | **Ultra Gaming Mode** | **Chris Titus WinUtil** | **AtlasOS / Custom ISOs** | **Electron / WebView2 Tweakers** |
|:---|:---:|:---:|:---:|:---:|
| **Fresh Windows Reinstall Needed** | No | No | Requires clean OS install / Playbook | No |
| **Crash-Proof Auto-Rollback** | **Yes (`JSON` + `HKLM\RunOnce` + `SYSTEM`)** | No (manual restore points) | No (permanent component removal) | Rare / partial |
| **GUI Footprint & Tray Overhead** | **Native Rust+Slint (`0%` tray CPU)** | PowerShell Runspace GUI | No live controller | `180–450 MB` RAM (Chromium) |
| **Dry-Run Preview Before Applying** | **Built-in (Hardware-Aware Tab)** | Partial | Manual Playbook review | Rare |
| **`Zapret` / `WinDivert` Protection** | **Built-in + preserves TCP Timestamps** | No | No | No |
| **Live `0.500 ms` Timer & `Standby RAM` Bar** | **Built-in (Win32 / NTAPI)** | No | External tools required | Often bundles 3rd-party `.exe` |
| **FACEIT / Vanguard / EAC Compatibility** | **100% (95-service whitelist + IFEO)** | Depends on selected tweaks | Frequent Vanguard / VBS issues | Varies |
| **Open Source, SHA-256 & Provenance** | **MIT + GitHub Attestation + SHA-256** | MIT | Open Playbooks | Frequently closed-source |

---

## 🎨 Tactical HUD, `Mini HUD`, 8 Themes & Dry-Run Preview

Includes **8 opaque themes** (5 dark + 3 light) with instant DWM border synchronization, plus an optional **Tactical HUD** geometry mode (`4px` corners, corner brackets, zero shadow blur, and `Cascadia Code` readouts).

| Full Window (`960×680`, Tactical HUD Mode) | Compact `Mini HUD` (`388×248`, `F10`) |
|:---:|:---:|
| <img src="assets/screenshots/hero-dashboard.png" width="540" alt="Ultra Gaming Mode Dashboard" /> | <img src="assets/screenshots/mini-hud.png" width="320" alt="Compact Mini HUD 388x248" /> |

<!-- TODO: add v4.3.0 --demo-mode screenshots for English UI, Dry-Run Preview tab, About modal, and additional themes -->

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

<!-- TODO: add CapFrameX / PresentMon / LatencyMon 1% Low and 0.1% Low chart screenshots (or submit yours via the Benchmark Result issue form) -->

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

#### Budget Hardware Impact (`Intel Core i3-2100 2C/4T · RX 570 · 8 GB DDR3 · 1 TB HDD`)
- **Mechanical HDD 100% Active Time Eliminated:** halting `SysMain`, `WSearch`, `ScheduledDefrag`, and background scans drops idle disk active time from `100%` to **`0–2%`**.
- **59% Idle RAM Reduction (`Low-RAM Guard`):** idle memory usage drops from **`~5.4 GB` to `~2.2 GB`**, freeing **`~5.8 GB`** of physical RAM for games.

</details>

---

## 🛡️ Security, Anti-Cheat Safety & Build Verification

1. **100% Safe for Anti-Cheats (FACEIT AC, Riot Vanguard, EasyAntiCheat, BattlEye, VAC):**
   - Never injects DLLs, never reads/writes game process memory, never installs custom kernel drivers, and never intercepts game packets.
   - Game priorities use standard documented Windows `Image File Execution Options\...\PerfOptions` registry keys, and all anti-cheat services are locked inside the immutable whitelist.
2. **Zero Telemetry & Zero Silent Network Calls:**
   - The only network call is checking `api.github.com/repos/RagTagsky/Win11-Gaming-Optimizer/releases/latest` for updates (strictly enforcing `github.com` host validation and `SHA-256` verification before running any update).
3. **Verify Checksums & GitHub Build Provenance Attestation (`v4.3.0+`):**
   ```powershell
   Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256
   gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
   ```
   - **VirusTotal (`SHA-256`):** Direct SHA-256 hash lookup links (`https://www.virustotal.com/gui/file/<sha256>`) for `UltraGamingMode.exe`, `UltraGamingMode-Setup.exe`, and `UltraGamingMode.msi` are published automatically in every [GitHub Release](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest). See [SECURITY.md](SECURITY.md) for why unsigned low-level Windows tools can trigger heuristics and how to audit every binary.

---

## 🧭 Application Overview by Tab

| Tab | What's Inside |
|:---|:---|
| **1. Dashboard** | AAA Gaming Mode status, 1-click Enable / Restore, 4-stage pipeline summary, `0.500 ms` timer lock, live `RAM / Standby` breakdown bar with 1-click purge, **Copy Report** button, and quick link to **Preview Changes**. |
| **2. Processes** | Aggregated running process list with RAM footprint, bilingual **181-entry knowledge base** (`process_descriptions.json`), filter tabs, and locked protection for OS core, anti-cheats, and `Zapret` (`winws`/`winws2`). |
| **3. Services** | Hardware presets (`Wi-Fi` with active network check, `Bluetooth`, `FACEIT AC`, `Camera`, `Xbox / Store`, `VPN / PPPoE`, `Printer`), bilingual **328-service database** (`service_descriptions.json`), and immutable 95-service protection. |
| **4. Settings** | Interface language selector (`Русский` / `English`), 4×2 grid of **8 opaque themes**, **Tactical HUD** toggle, `Mini HUD` launcher, UAC-free autostart (`--tray`), `Standby` auto-purge threshold (`1–4 GB`), and **About & Integrity** modal. |
| **5. Maintenance** | `Standby RAM` purge, engine self-check, 1-click Microphone / `PrtSc` / Service repair, GPU shader cache + stale `DriverStore` cleanup, `DisplayPort / MPO` reset, and reversible **29-Tweak Win11 Debloat**. |
| **6. Preview (`Dry-Run`)** | Read-only pre-flight inspection before changing anything: hardware-adaptive profile, staged service/process counts, tweak breakdown, active `Zapret` / anti-cheat / OS protections, and rollback lifecycle. |

---

## 🔬 Architecture, 19 Kernel Modules & Building from Source

<details>
<summary><b>🛡️ Snapshot & HKLM\RunOnce + SYSTEM Watchdog Lifecycle</b></summary>

<br />

```
[Stock Windows] ──(Enable)──> [JSON Snapshot Backups\active_state.json] ──(Reboot)──> [AAA Gaming Mode]
       ▲                                                                                      │
       └──────────────────(1-Click Manual Restore or RunOnce / SYSTEM Rollback)───────────────┘
```

Before changing any service or registry key, exact startup types, quarantined startup shortcuts, power schemes, `MSI Mode`, `ULPS`, NIC parameters, `NTFS`, `DPC`, `mouclass`/`kbdclass` queues, `BCDedit`, `TCP/AFD`, and `HAGS` states are saved to `Backups\active_state.json` and guarded by both `*UltraGamingModeRestore` under `HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce` and the `UltraGamingMode_Watchdog` `SYSTEM` scheduled task.

</details>

<details>
<summary><b>⚙️ Full List of 19 Kernel, Hardware & Network Modules</b></summary>

<br />

1. **205-Service Gaming Blacklist** (`DiagTrack`, `DPS`, Hyper-V/RDP, `WSearch`, `SysMain`, updaters, print, unused UWP templates).
2. **95-Service Immutable Whitelist** (`GameInputSvc`, `hidserv` `1000–8000 Hz`, `Audiosrv`, `camsvc`, `CaptureService`, `cbdhsvc`, `FACEIT`, `vgk`/`vgc`, `EasyAntiCheat`, `BEService`, `zapret`, `WinDivert`, `WinDivert14`).
3. **Temporary Defender Real-Time Scan Suspension** with guaranteed restore on exit/reboot.
4. **Background App Termination & Origin-Segregated Startup Quarantine** (`-LiteralPath` safe).
5. **Windows 11 Widgets & Bing Search Elimination.**
6. **Nagle's Algorithm Off (`TCPNoDelay = 1`, `TcpAckFrequency = 1`) & `*EEE` Power-Saving Off.**
7. **100% CPU Core Unparking (`CPMINCORES 100`), `Low-Core Guard` & 12-Directory GPU Shader Cache Purge.**
8. **Adaptive Discrete GPU Discovery, PCIe `MSI Mode` (`DevicePriority = 3`) & AMD `ULPS` Off.**
9. **`VBS / HVCI` Diagnostics & Safe Registry Toggle.**
10. **NTFS I/O Tuning (`disablelastaccess 1`, `disable8dot3 1`).**
11. **Physical NIC Driver Tuning** (`*FlowControl`, `*InterruptModeration`, `RSC`, `WoL`, PCIe NIC `MSI Mode`, protecting iPhone USB Ethernet & Wintun).
12. **Native Win32 / NTAPI Memory Purge** (`EmptyWorkingSet` + `NtSetSystemInformation(MemoryPurgeStandbyList)`).
13. **1-Click Emergency Repair Toolkit** (`DisplayPort / MPO` reset & microphone / `PrtSc` / services unblock).
14. **Kernel DPC & Scheduler Tuning** (`DisablePagingExecutive = 1`, `Win32PrioritySeparation = 0x26`, `PowerThrottlingOff = 1`).
15. **Peripheral Input Queues** (`100` packets, `>= 32` safety floor).
16. **`BCDedit` Hardware Invariant TSC Preservation.**
17. **TCP Gaming Stack with Automatic `Zapret` RFC 1323 Timestamp Protection.**
18. **Hardware-Accelerated GPU Scheduling (`HAGS`)** with AMD Polaris/RDNA2 Source 2 stutter guard.
19. **AAA Frame Pacing Pipeline (`v4.0+`):** `Winsock AFD Fast-Path (64 KB)`, `DirectX Flip Model + VRR + MPO Safe`, `NVIDIA Per-Core DPC`, `AMD DXNAVI anti-stutter`, `Ring-0 IFEO` priorities for 15 games, `NVMe/SATA` IRQ de-contention, `USB/HID` sleep block, and declarative **29-Tweak Win11 Debloat** (`debloat_snapshot.json`).

</details>

<details>
<summary><b>🔨 CLI Flags, Building from Source & Running Tests</b></summary>

<br />

Native GUI launch flags:
```powershell
UltraGamingMode.exe --demo-mode                   # Preview UI without UAC or OS edits
UltraGamingMode.exe --demo-mode --lang=en --hud   # English UI in Tactical HUD mode
UltraGamingMode.exe --demo-mode --mini-hud        # Launch directly in Mini HUD (388×248)
UltraGamingMode.exe --demo-mode --tab=5           # Open Dry-Run Preview tab directly
UltraGamingMode.exe --tray                        # Start silently in the system tray
UltraGamingMode.exe --watchdog-boot               # Headless boot session & rollback watchdog
```

Requires **Rust (`stable-x86_64-pc-windows-msvc`)** and **Visual Studio C++ Build Tools** (see [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines):

```powershell
$env:RUSTFLAGS = "-D warnings"
cargo check --all-targets
cargo test
Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue

# Build release portable binary & installers
.\Build-Release.ps1 -Tag v5.0.5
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
