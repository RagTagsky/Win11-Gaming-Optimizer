<div align="center">

<img src="assets/icons/128x128@2x.png" width="84" height="84" alt="Ultra Gaming Mode" />

# Ultra Gaming Mode

**Нативный оптимизатор фреймтайма, DPC-задержек и планировщика ядра Windows 11 / 10 на Rust + Slint 1.19.0.**  
Одна кнопка → перезагрузка → максимум FPS, ровный `1% Low` и минимальный input lag. Одна кнопка → перезагрузка → Windows в полном стоке.  
Без WebView2, без «стекла» DWM, без runtime PowerShell/WMI, с `0%` нагрузки в трее, двуязычным интерфейсом **RU / EN**, 100% обратимостью через `Backups\active_state.json` и повышенный сторож `UltraGamingMode_Watchdog` (`HighestAvailable`), защитой **Windows Hello PIN**, **Zapret / WinDivert** и полной совместимостью с **FACEIT, Vanguard, EAC и BattlEye**.

[![Release](https://img.shields.io/github/v/release/RagTagsky/Win11-Gaming-Optimizer?style=flat-square&label=%D0%A0%D0%B5%D0%BB%D0%B8%D0%B7&color=2563eb&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/RagTagsky/Win11-Gaming-Optimizer/ci.yml?branch=main&style=flat-square&label=CI%20Build&color=10b981&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/RagTagsky/Win11-Gaming-Optimizer/total?style=flat-square&label=%D0%A1%D0%BA%D0%B0%D1%87%D0%B8%D0%B2%D0%B0%D0%BD%D0%B8%D1%8F&color=0ea5e9&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases)
[![Stars](https://img.shields.io/github/stars/RagTagsky/Win11-Gaming-Optimizer?style=flat-square&label=Stars&color=f59e0b&labelColor=0c0f14)](https://github.com/RagTagsky/Win11-Gaming-Optimizer/stargazers)
[![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20Slint%201.19-3b82f6?style=flat-square&logo=rust&logoColor=white&labelColor=0c0f14)](#-%D0%BF%D0%BE%D1%87%D0%B5%D0%BC%D1%83-ultra-gaming-mode)
[![License: MIT](https://img.shields.io/badge/%D0%9B%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F-MIT-64748b?style=flat-square&labelColor=0c0f14)](LICENSE)

**🇷🇺 Русский (основной)** · [**🇺🇸 English**](README.en.md) · [**📋 История версий (CHANGELOG)**](CHANGELOG.md) · [**🛡️ Безопасность (SECURITY)**](SECURITY.md)

<br />

[**⬇️ Скачать последнюю версию (Portable EXE / Setup / MSI)**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest) · [**📊 Замеры в CS2**](#-%D1%80%D0%B5%D0%B0%D0%BB%D1%8C%D0%BD%D1%8B%D0%B5-%D0%B7%D0%B0%D0%BC%D0%B5%D1%80%D1%8B-%D1%84%D1%80%D0%B5%D0%B9%D0%BC%D1%82%D0%B0%D0%B9%D0%BC%D0%B0-cs2--source-2) · [**🛡️ Проверка сборки и античиты**](#-%D0%B1%D0%B5%D0%B7%D0%BE%D0%BF%D0%B0%D1%81%D0%BD%D0%BE%D1%81%D1%82%D1%8C-%D0%B0%D0%BD%D1%82%D0%B8%D1%87%D0%B8%D1%82%D1%8B-%D0%B8-%D0%BF%D1%80%D0%BE%D0%B2%D0%B5%D1%80%D0%BA%D0%B0-%D1%81%D0%B1%D0%BE%D1%80%D0%BA%D0%B8)

<br />

<img src="assets/screenshots/hero-dashboard.png" width="920" alt="Ultra Gaming Mode — Тактический интерфейс HUD и живая шкала RAM / Standby" />

</div>

---

### Быстрый запуск одной командой (PowerShell)

Скачивает актуальный портативный `UltraGamingMode.exe` из GitHub Releases, сверяет его криптографический хэш `SHA-256` по `SHA256SUMS.txt` и запускает приложение:

```powershell
$rel = "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest/download"
Invoke-WebRequest "$rel/UltraGamingMode.exe" -OutFile "$env:TEMP\UltraGamingMode.exe"
$expected = ((Invoke-WebRequest "$rel/SHA256SUMS.txt" -UseBasicParsing).Content -split "`n" | Select-String "UltraGamingMode\.exe$").Line.Split(" ")[0].Trim()
$actual = (Get-FileHash "$env:TEMP\UltraGamingMode.exe" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected.ToLower()) { Start-Process "$env:TEMP\UltraGamingMode.exe" } else { throw "SHA-256 mismatch!" }
```

Либо скачайте готовый пакет вручную на странице [**GitHub Releases**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest):
- **`UltraGamingMode.exe`** — портативный единый бинарник (все ресурсы и JSON-конфиги вшиты внутрь; 100% нативный движок на Rust + Win32/NTAPI без PowerShell и WMI в рантайме).
- **`UltraGamingMode-Setup.exe`** / **`UltraGamingMode.msi`** — классические установщики NSIS и WiX с ярлыками в меню «Пуск».
- **Безопасный демо-просмотр без прав администратора (`--demo-mode`):** `UltraGamingMode.exe --demo-mode` открывает интерфейс на тестовых данных без UAC и без каких-либо изменений ОС.
- **Winget / Scoop (`TODO`):** шаблоны манифестов подготовлены в [`packaging/`](packaging/README.md) — установка через `ScoopInstaller/Extras` и `microsoft/winget-pkgs` станет доступна после принятия PR в апстрим.

---

## ⚡ Почему Ultra Gaming Mode?

- **Философия одной кнопки:** одна кнопка **«Включить игровой режим»** → перезагрузка → чистая игровая сессия с максимальным FPS, ровным `1% Low` и минимальной задержкой ввода; одна кнопка **«Вернуть штатный режим»** → перезагрузка → Windows полностью в исходном состоянии.
- **100% нативный Rust + Slint 1.19.0 (`0%` простоя в трее):** никаких WebView2, Electron, runtime PowerShell/WMI и размытия DWM (`Mica` / `Acrylic` отключены, все 8 тем строго непрозрачные `alpha == 255`). При сворачивании в трей или переходе на другие вкладки таймеры опроса памяти полностью останавливаются (`0.0%` CPU в простое).
- **Чистый 5-вкладочный интерфейс и `Mini HUD` (`388×248`):** «Обзор», «Процессы», «Службы», «Настройки» и «Обслуживание», компактный режим `Mini HUD` по `F10`, переключение языка **RU / EN** с автоопределением локали, удержание системного таймера `0.500 мс` (`NtSetTimerResolution`), живая шкала `RAM / Standby` с очисткой в 1 клик (`NtSetSystemInformation`) и окно «О программе» с кнопкой **«Копировать отчёт о сессии»** (обезличенная Markdown-сводка для Discord/Reddit).
- **Тихие ребутные оптимизации GPU, VRAM, ядра, PCIe и сети внутри одной кнопки:** `AMD ADLX` (динамическая загрузка `amdadlx64.dll` из `System32`: Anti-Lag ON, Chill/FRTC/MLAA OFF, порог минимальной частоты RDNA `Max - 150 MHz`), `NVIDIA PowerMizer` + `Per-Core DPC` + HAGS, автоназначение дискретного GPU (`DirectX\UserGpuPreferences` `GpuPreference=2;`), `Flip + VRR` со штатным MPO, отключение прозрачности DWM и хуков GameBar/GameDVR, 14-приложенческий пресет пожирателей VRAM, разведение прерываний `IRQ Affinity` (`DevicePolicy=4` вне Core 0 для GPU, USB xHCI, NIC и NVMe), USB 8K, NVMe APST `0 мс`, `Memory Compression` (`>= 32 ГБ`) и тюнинг сетевого стека.
- **100% обратимость, конвергентный откат и точка восстановления:** до любых мутаций движок создаёт `Backups\active_state.json`, `Backups\debloat_snapshot.json` и автоматическую точку восстановления Windows через `srclient.dll` (best-effort), а при запуске взводит повышенную интерактивную задачу Планировщика `UltraGamingMode_Watchdog` (`HighestAvailable`, `--watchdog-boot`) с резервом `HKLM\...\RunOnce` (`--boot-gaming`). Конвергентный откат (`System + User`) и автолечение повреждённого снимка (`active_state.corrupt.bak`) гарантируют возврат Windows в штатное состояние даже после сбоя питания.
- **Жёсткие защитные контуры:** 100 защищённых служб и 54 целевых процесса (+ неизменяемые списки ядра) безусловно берегут вход по **Windows Hello PIN** (`NgcSvc`, `NgcCtnrSvc`, `WbioSrvc`, `wlidsvc`, `CredentialEnrollmentManagerUserSvc`, `TextInputManagementService`), обход DPI **Zapret / WinDivert** (`zapret`, `WinDivert`, `WinDivert14`, `winws`, `winws2` + сохранение `RFC 1323 TCP Timestamps`), античиты (`FACEIT`, `vgk`/`vgc` с защитой `VBS / HVCI`, `EasyAntiCheat`, `BattlEye`), а также `obs64`, `audiodg`, `steamwebhelper`, `NVDisplay.Container` и `UltraGamingMode`.

---

## ⚖️ Сравнение с аналогами

| Критерий | **Ultra Gaming Mode** | **Chris Titus WinUtil** | **AtlasOS / кастомные ISO** | **Твикеры на Electron / WebView2** |
|:---|:---:|:---:|:---:|:---:|
| **Переустановка Windows** | Не нужна | Не нужна | Требуется чистая установка / Playbook | Не нужна |
| **Полный автооткат при сбое / ребуте** | **Да (`active_state.json` + `HighestAvailable` + `RunOnce`)** | Нет (ручные точки восстановления) | Нет (необратимое вырезание ОС) | Редко / частично |
| **Движок и потребление в трее** | **Нативный Rust + Slint 1.19 (`0%` CPU в трее, без PS/WMI)** | PowerShell Runspace GUI | Нет живого контроллера | `180–450 МБ` ОЗУ (Chromium) |
| **Тихий аппаратный тюнинг (`ADLX`, `IRQ`, `NVMe`, `NIC`)** | **Встроен в 1 кнопку с побайтным откатом** | Ограниченно | Статические правки без отката сессий | Часто неполный / без отката |
| **Защита `Zapret` / `WinDivert` и `Windows Hello PIN`** | **Встроена + сохранение `RFC 1323 Timestamps`** | Нет | Риск поломки системных служб | Редко |
| **Контроль `0.500 мс` таймера и `Standby RAM`** | **Встроен (Win32 / NTAPI)** | Нет | Внешние утилиты | Часто через сторонние `.exe` |
| **Совместимость с FACEIT / Vanguard / EAC** | **100% (белый список + VBS/HVCI + IFEO)** | Зависит от выбранных чекбоксов | Частые конфликты с Vanguard / VBS | Зависит от реализации |
| **Открытый код, SHA-256 и Provenance** | **MIT + GitHub Attestation + SHA-256** | MIT | Открытые Playbook | Часто закрытый код |

---

## 🎨 Интерфейс: 5 вкладок, `Mini HUD` и 8 непрозрачных тем

В приложении доступны **8 полностью непрозрачных тем** (`alpha == 255`): 5 тёмных (*Тёмная классика*, *OLED Обсидиан*, *Тактический изумруд*, *Спокойный графит*, *Глубокая ночь*) и 3 светлых (*Светлая классика*, *Тёплая дневная*, *Северный лёд*), а также опциональный **тактический стиль HUD** с чёткими углами `4px`, угловыми скобками и моноширинной телеметрией на шрифте `Cascadia Code`.

| Полное окно (`960×680`, тактический стиль HUD) | Компактный режим `Mini HUD` (`388×248`, `F10`) |
|:---:|:---:|
| <img src="assets/screenshots/hero-dashboard.png" width="540" alt="Главное окно Ultra Gaming Mode" /> | <img src="assets/screenshots/mini-hud.png" width="320" alt="Компактный режим Mini HUD 388x248" /> |

---

## 📊 Реальные замеры фреймтайма (`CS2 · Source 2`)

Замеры сняты встроенным профилировщиком движка **Source 2** на идентичном 121-секундном прогоне в матче 5v5 (`Ryzen 5 5600X · RX 6600 · 32 ГБ DDR4-3600 · NVMe PCIe 4.0 · Windows 11 Pro`):

| Ключевая метрика | Штатная Windows 11 | **Ultra Gaming Mode** | Изменение | Что это даёт в игре |
|:---|:---:|:---:|:---:|:---|
| **Средний FPS (`FPS: Avg`)** | `443.8 FPS` | **`477.1 FPS`** | **`+33.3 FPS (+7.5%)`** | Выше общая кадровая пропускная способность |
| **Вывод кадра `Present_RenderDevice` (`1s max P95`)** | `4.23 мс` | **`2.57 мс`** | **`-1.66 мс (-39.2%)`** | Резкое снижение спайков swapchain и задержки мыши |
| **Синхронизация `Frame Boundary` (`1s max P95`)** | `5.78 мс` | **`3.67 мс`** | **`-2.11 мс (-36.5%)`** | Устранение микрофризов планировщика между кадрами |
| **Клиентский рендер `Client Rendering` (`1s max P95`)** | `6.27 мс` | **`4.04 мс`** | **`-2.23 мс (-35.6%)`** | Стабильный фреймтайм в раундах с плотными смоками |
| **Сетевой стек `Networking` (`Active P99`)** | `0.57 мс` | **`0.45 мс`** | **`-0.12 мс (-21.1%)`** | Быстрее обработка UDP-пакетов (`AFD Fast-Path` + `RSS`) |

<details>
<summary><b>📈 Развернуть полную таблицу из 15 метрик Source 2 и результаты на бюджетном ПК (8 ГБ ОЗУ + HDD)</b></summary>

<br />

#### Полная телеметрия профилировщика CS2 (`121 сек`)

| Метрика | Штатная Windows 11 | Ultra Gaming Mode | Разница |
|:---|:---:|:---:|:---:|
| **Отрисовано кадров за прогон (`121s`)** | `53 636` | `57 504` | `+3 868 (+7.2%)` |
| **Средний FrameTime (`FrameTotal Avg`)** | `2.25 мс` | `2.10 мс` | `-0.15 мс (-6.7%)` |
| **Пики FrameTime за 1с (`FrameTotal P50 / P95`)** | `6.23 / 8.64 мс` | `5.57 / 8.28 мс` | `-0.66 мс (-10.6%)` |
| **`Present_RenderDevice` (`All frames P99`)** | `1.43 мс` | `1.16 мс` | `-0.27 мс (-18.9%)` |
| **`Frame Boundary` (`All frames P99`)** | `2.11 мс` | `1.91 мс` | `-0.20 мс (-9.5%)` |
| **`Client Rendering` (`All frames P99`)** | `2.44 мс` | `2.22 мс` | `-0.22 мс (-9.0%)` |
| **`Client Simulation` (`All frames P99`)** | `1.01 мс` | `0.88 мс` | `-0.13 мс (-12.9%)` |
| **`ClientSimulateTick` (`1s max P95`)** | `0.84 мс` | `0.72 мс` | `-0.12 мс (-14.3%)` |
| **`Server Simulation` (`1s max P95`)** | `3.53 мс` | `3.33 мс` | `-0.20 мс (-5.7%)` |
| **`Panorama UI` (`PanoramaTextPango P99`)** | `0.43 мс` | `0.24 мс` | `-0.19 мс (-44.2%)` |

#### Бюджетный стенд (`Intel Core i3-2100 2C/4T · RX 570 · 8 ГБ DDR3 · 1 ТБ HDD`)
- **Ликвидация 100% загрузки механического HDD:** остановка `SysMain`, `WSearch`, `ScheduledDefrag` и фонового сканирования снижает активность диска в простое со `100%` до **`0–2%`**, убирая зависания при подгрузке локаций.
- **Защита систем до 8 ГБ ОЗУ (`LowRamProfile`):** движок автоматически сохраняет `MemoryCompression` и `DisablePagingExecutive` безопасными при объёме физической памяти `≤ 8.5 ГиБ`, одновременно выгружая лишние фоновые процессы и службы.
- **Удержание частот на слабых ЦП (`Low-Core Guard`):** `CPMINCORES 100` и `PROCTHROTTLEMIN 100` убирают просадки частоты ЦП в перестрелках.

</details>

---

## 🛡️ Безопасность, античиты и проверка сборки

1. **Полная безопасность для античитов (FACEIT AC, Riot Vanguard, EasyAntiCheat, BattlEye, VAC):**
   - Программа **не внедряется** в игровые процессы, не читает память игр, не ставит собственные драйверы ядра и не перехватывает сетевые пакеты игры.
   - Приоритеты для 15 игр задаются исключительно штатным системным механизмом `HKLM\...\Image File Execution Options\<game>.exe\PerfOptions`, службы античитов (`FACEIT`, `vgk`, `vgc`, `EasyAntiCheat`, `BEService`) заблокированы в неизменяемом белом списке, а при наличии `vgk`/`vgc` или `FACEIT` автоматически сохраняется `VBS / HVCI`.
2. **Защита входа в Windows, DPI-обхода и медиа-софта:**
   - Службы **Windows Hello PIN** (`NgcSvc`, `NgcCtnrSvc`, `WbioSrvc`, `wlidsvc`, `CredentialEnrollmentManagerUserSvc`, `TextInputManagementService`) защищены на уровне кода и конфига.
   - При наличии **Zapret / WinDivert** (`zapret`, `WinDivert`, `WinDivert14`, `winws`, `winws2`) сохраняется `RFC 1323 TCP Timestamps`; также защищены `obs64`, `audiodg`, `steamwebhelper`, `NVDisplay.Container`, `UltraGamingMode`, микрофон (`camsvc`) и снимки экрана (`CaptureService`, `cbdhsvc`).
3. **Никакой телеметрии, чистый автообновитель, `SHA-256` и Build Provenance Attestation:**
   - Единственный сетевой запрос — проверка `api.github.com/repos/RagTagsky/Win11-Gaming-Optimizer/releases/latest` (с проверкой домена `github.com`, TLS без ослаблений и обязательной сверкой `SHA-256` перед установкой).
   - Подлинность бинарников подтверждается через `SHA256SUMS.txt` и `actions/attest-build-provenance@v2`:
     ```powershell
     Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256
     gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
     ```
   - **VirusTotal (`SHA-256`):** прямые ссылки `https://www.virustotal.com/gui/file/<sha256>` для всех артефактов публикуются в каждом [GitHub Release](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest). Подробнее — в [SECURITY.md](SECURITY.md).

---

## 🧭 Возможности приложения (5 вкладок)

| Вкладка | Что внутри |
|:---|:---|
| **1. Обзор** | Статус режима AAA, единая кнопка **«Включить игровой режим» / «Вернуть штатный режим»**, перезагрузка ПК, 4-блочный конвейер (`Графика и DWM`, `Ядро и ввод HID`, `Память и таймер`, `Сеть и защита DPI`), фиксация таймера `0.500 мс`, живая шкала `RAM / Standby` с очисткой в 1 клик и встроенная проверка обновлений GitHub Releases. |
| **2. Процессы** | Агрегированный список запущенных приложений с расходом ОЗУ, база из **183 двуязычных описаний** (`process_descriptions.json`), **54 целевых фоновых процесса** (включая пресет из 14 пожирателей VRAM), поиск, фильтры и замок защиты ядра ОС, античитов, медиа и `Zapret`. |
| **3. Службы** | Быстрые пресеты (`Wi-Fi` с детектом активного подключения, `Bluetooth`, `FACEIT AC`, `Веб-камера`, `Xbox / Store`, `VPN / PPPoE`, `Принтер`), список служб с **328 двуязычными описаниями** (`service_descriptions.json`), **200 целевых служб** и неизменяемой защитой **100 служб** ядра, сети, звука, Windows Hello PIN и античитов. |
| **4. Настройки** | Выбор языка (`Русский` / `English`), сетка **8 непрозрачных тем** `4×2`, тактический стиль **HUD**, запуск `Mini HUD`, автозапуск через Планировщик без UAC (`--tray`), автофиксация `0.500 мс`, автоочистка Standby ОЗУ (`512–16384 МБ`) и окно **«О программе и целостность»** (с кнопкой **«Копировать отчёт о сессии»**). |
| **5. Обслуживание** | Очистка кэша ОЗУ (`Standby List`), нативная самодиагностика движка и конфигов (`Verify Configs`), восстановление служб из снимка, очистка кэша шейдеров GPU (DirectX / NVIDIA / AMD / Intel), сброс графического стека `DWM` и обратимый **Win11 Debloat (30 твиков)**. |

---

## 🔬 Техническая архитектура и документация

<details>
<summary><b>🛡️ Жизненный цикл снимка, точки восстановления и сторожа HighestAvailable + RunOnce</b></summary>

<br />

```
[Штатная Windows] ──(1 кнопка)──> [Точка восстановления + active_state.json + debloat_snapshot.json] ──(Ребут)──> [Игровой режим AAA]
        ▲                                                                                                               │
        └──────────────────(1 кнопка возврата или сторож HighestAvailable / RunOnce, конвергенция System+User)─────────┘
```

1. **Предмутационные снимки и точка восстановления (`Backups\active_state.json`, `Backups\debloat_snapshot.json`):** до изменения любой службы или ключа реестра сохраняются точные типы запуска, раздельный карантин автозагрузки (`HKCU`/`HKLM`/`WOW6432Node Run`, `.lnk`/`.url`, `UWP AppModel`), схема питания, `IRQ Affinity`, `Storage/USB/NVMe`, `ADLX`, `UserGpuPreferences`, `NTFS`, `DPC`, `HID`, `BCDedit` и стек `TCP/AFD`; параллельно через `srclient.dll` создаётся точка восстановления Windows (best-effort). Повреждённый `active_state.json` автоматически сохраняется в `Backups\active_state.corrupt.bak` с запуском базового отката.
2. **Двухконтурный сторож и конвергенция (`UltraGamingMode_Watchdog` + `RunOnce`):** сразу после записи снимка регистрируется интерактивная задача `UltraGamingMode_Watchdog` с уровнем `HighestAvailable` (`--watchdog-boot`, резерв `HKLM\...\RunOnce` с `--boot-gaming` / `--watchdog-restore`). После 1-й перезагрузки активна игровая сессия (`GameMode_Active`), а при возврате или следующей перезагрузке выполняются оба контура (`System + User`) до финального состояния `Restored`.

</details>

<details>
<summary><b>⚙️ Полный перечень аппаратных, системных и сетевых оптимизаций Gaming Mode</b></summary>

<br />

1. **Графика и VRAM (`amd_adlx.rs`, `gpu_preferences.rs`, `registry_tweaks.rs`, `kernel_power_gpu.rs`, `config.rs`):**
   - **AMD ADLX (`amdadlx64.dll` через `LOAD_LIBRARY_SEARCH_SYSTEM32`):** включение `Anti-Lag`, отключение `Chill` / `FRTC` / `MLAA`, поднятие минимальной частоты дискретного GPU RDNA до `Max - 150 MHz` без вмешательства в максимальные частоты, напряжение и кривые вентиляторов; защита от статтеров RDNA2 / Source 2 в `HAGS` (не включает `HwSchMode=2` на AMD и сбрасывает `2 -> 1`), отключение `EnableUlps=0`, `EnableAspmL0s/L1=0`, `StutterMode=0` и `PP_SclkDeepSleepDisable=1`.
   - **NVIDIA:** `PowerMizerEnable=1`, `PowerMizerLevel=1`, `PowerMizerLevelAC=1`, `PerfLevelSrc=0x2222` (максимальная производительность), `RmGpsPsEnablePerCpuCoreDpc=1`, `SendTelemetryData=0`, `HwSchMode=2` (HAGS) и проверка/увеличение лимита кэша шейдеров.
   - **DirectX, DWM и автозапуск:** автопоиск до 64 установленных игр (GameConfigStore, Steam VDF, Riot, известные тайтлы) с записью `DirectX\UserGpuPreferences` (`GpuPreference=2;`), `DirectXUserGlobalSettings` (`SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;`), сохранение нативного **MPO**, отключение прозрачности DWM (`EnableTransparency=0`), подавление хуков `GameBar` / `GameDVR` и одноразовый аудит 14 пожирателей VRAM (`VramPresetVersion: 1` в `startup_apps.json`).
2. **Ядро, системный таймер, ОЗУ и ввод (`timer.rs`, `kernel_power_gpu.rs`, `storage_input.rs`, `registry_tweaks.rs`):**
   - Удержание `NtSetTimerResolution` на `0.500 мс` и защита `Invariant TSC` на Ryzen в `bcdedit` (удаление `disabledynamictick` и `tscsyncpolicy` без возврата отравленных значений).
   - Схема `Ultimate / High Performance` (`CPMINCORES=100`, `EPP=0`, `PROCTHROTTLEMAX=100`, `Low-Core Guard` `PROCTHROTTLEMIN=100`).
   - `Win32PrioritySeparation=0x26`, `PowerThrottlingOff=1`, `MMCSS` (`Games` + `Audio`), очереди ввода мыши/клавиатуры `100` (поддержка 8000 Гц без изменения кривой сенсора), `IFEO PerfOptions` (`CpuPriorityClass=3`, `IoPriority=3`, `PagePriority=5`) для 15 игр.
   - Очистка `Standby List` через `NtSetSystemInformation` (`MemoryPurgeStandbyList`) + `EmptyWorkingSet`, отключение `EnableSuperfetch=0` / сжатия памяти строго на системах `>= 32 ГБ` ОЗУ (`LowRamProfile ≤ 8.5 ГиБ` сохраняет `MemoryCompression` и `DisablePagingExecutive`).
3. **PCIe IRQ Affinity, USB 8K, NVMe и сетевой стек (`irq_affinity.rs`, `storage_input.rs`, `net_stack.rs`):**
   - Разведение прерываний `MSI/MSI-X` (`DevicePolicy=4` + `AssignmentSetOverride`) по отдельным физическим ядрам вне Ядра 0 для GPU, USB xHCI, сетевой карты и NVMe (при `>= 4` физических ядер; NVMe при `>= 5`).
   - Отключение USB Selective Suspend, USB 3 Link Power Mgmt и энергосбережения корневых концентраторов `ROOT_HUB30` / xHCI для стабильных `1000–8000 Гц` мышей; перевод таймаутов `NVMe APST` и допусков латентности в `0 мс`.
   - Стек `TCP/AFD`: `TCPNoDelay=1`, `TcpAckFrequency=1`, `AFD Fast-Path` (`65536`), `MaxNumRssCpus=4` / `rss=enabled` / `ecncapability=disabled`, 11 параметров энергосбережения/офлоада драйвера NIC (`*FlowControl`, `*InterruptModeration`, `*EEE`, `EnableGreenEthernet`, `PowerSavingMode`, `*RscIPv4`, `*RscIPv6`, `*WakeOnMagicPacket`, `*WakeOnPattern`, `*PMARPOffload`, `*PMNSOffload`), `MSI Mode` PCIe NIC и автозащита `RFC 1323 Timestamps` при активном `Zapret / WinDivert`.
4. **Службы, процессы, карантин, ETW и Win11 Debloat (`scm_manager.rs`, `startup_quarantine.rs`, `debloat.rs`, `config.rs`):**
   - **200** некритичных служб в чёрном списке, **100** защищённых служб в белом списке, **54** процесса с раздельным карантином автозагрузки (`Run`, ярлыки, `UWP`), **6** диагностических ETW-автологгеров (`ETW_TELEMETRY_AUTOLOGGERS`) и **30** обратимых политик **Win11 Debloat** (+ безопасная обработка `WSAIFabricSvc`).

</details>

<details>
<summary><b>⌨️ Флаги запуска UltraGamingMode.exe и структура проекта</b></summary>

<br />

#### Флаги запуска нативного приложения (`UltraGamingMode.exe`)
```powershell
UltraGamingMode.exe --demo-mode                   # Безопасный просмотр без UAC и изменений ОС
UltraGamingMode.exe --demo-mode --lang=en --hud   # Английский интерфейс в стиле Tactical HUD
UltraGamingMode.exe --demo-mode --mini-hud        # Запуск сразу в компактном Mini HUD (388×248)
UltraGamingMode.exe --demo-mode --tab=0..4        # Открыть нужную вкладку (0=Обзор .. 4=Обслуживание)
UltraGamingMode.exe --tray                        # Скрытый запуск в системный трей (для автозапуска)
UltraGamingMode.exe --watchdog-boot               # Фоновый обработчик перехода сессии и автоотката
```

#### Структура репозитория
```text
Win11-Gaming-Optimizer/
├── Cargo.toml                 # Манифест Rust (Slint 1.19.0, tray-icon, muda; LTO + strip)
├── build.rs                   # Манифест UAC, VERSIONINFO и иконка приложения
├── Build-Release.ps1          # Сборка Portable EXE, NSIS Setup, WiX MSI и SHA256SUMS.txt
├── src/                       # 100% нативный Rust-движок (SCM, реестр, ADLX, IRQ, сеть, ядро/GPU, трей, темы, апдейтер)
├── slint/                     # Декларативный UI Slint (5 вкладок 960×680, Mini HUD 388×248, 8 тем, RU/EN)
├── Config/                    # 200 служб BL, 100 служб WL, 54 процесса, 511 описаний (RU/EN), tuning.json
├── installer/                 # Конфигурации нативных установщиков NSIS и WiX
└── packaging/                 # Шаблоны манифестов Scoop и Winget (1.6)
```

</details>

<details>
<summary><b>🔨 Сборка из исходного кода и запуск тестов</b></summary>

<br />

Требуется установленный **Rust (`stable-x86_64-pc-windows-msvc`)** и **Visual Studio C++ Build Tools** (без Node.js, WebView2 SDK или внешних runtime-скриптов). Подробнее — в [CONTRIBUTING.md](CONTRIBUTING.md).

```powershell
# Строгая проверка компиляции и запуск всех модульных тестов Rust + Slint + движка
$env:RUSTFLAGS = "-D warnings"
cargo check --all-targets --color never
cargo test --color never
Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue

# Релизная сборка портативного UltraGamingMode.exe
cargo build --release

# Полная упаковка релиза (.bin\UltraGamingMode.exe, Setup.exe, .msi и SHA256SUMS.txt)
.\Build-Release.ps1 -Tag v5.2.0
```

</details>

---

## 💻 Системные требования

- **ОС:** Windows 11 (`21H2 – 24H2`) или Windows 10 (`20H2+`) x64.
- **Оборудование:** любые процессоры AMD Ryzen / Intel Core, видеокарты NVIDIA GeForce / AMD Radeon / Intel Arc, мониторы с DisplayPort DSC / HDMI 2.1 / HDR и мыши `1000–8000 Гц`.
- **Права:** запуск от имени администратора для live-управления службами, реестром и `Standby List` (либо любой обычный пользователь для режима `--demo-mode`).

---

## ⭐ Поддержать проект

Если **Ultra Gaming Mode** помог сделать фреймтайм ровнее и убрать микрофризы — поставьте репозиторию **⭐ Star** на GitHub, поделитесь замерами через [форму Benchmark Result](.github/ISSUE_TEMPLATE/benchmark_result.yml) и расскажите тиммейтам. Это напрямую помогает проекту развиваться и оставаться полностью бесплатным и открытым.

<div align="center">

[![Star History Chart](https://api.star-history.com/svg?repos=RagTagsky/Win11-Gaming-Optimizer&type=Date)](https://star-history.com/#RagTagsky/Win11-Gaming-Optimizer&Date)

</div>

---

## 👤 Автор и лицензия

- **Автор:** [RagTagsky](https://github.com/RagTagsky) · [ragtagsky.xyz](https://ragtagsky.xyz)
- **Лицензия кода:** [**MIT License**](LICENSE)
- **Графический фреймворк:** [Slint UI](https://slint.dev/) (`LicenseRef-Slint-Royalty-free-2.0`)
