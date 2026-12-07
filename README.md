<div align="center">

<img src="assets/icons/128x128@2x.png" width="84" height="84" alt="Ultra Gaming Mode" />

# Ultra Gaming Mode

**Нативный оптимизатор фреймтайма, DPC-задержек и планировщика ядра Windows 11 / 10 на Rust + Slint.**  
Без WebView2 и «стекла» DWM, с `0%` нагрузки в трее, двуязычным интерфейсом **RU / EN**, прозрачным предпросмотром изменений **Dry-Run**, 100% обратимостью через JSON-снимки и сторож `HKLM\RunOnce`, встроенной защитой **Zapret / WinDivert** и полной совместимостью с **FACEIT, Vanguard, EAC и VAC**.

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
- **`UltraGamingMode.exe`** — портативная версия в одном файле (не требует установки, все скрипты и конфиги вшиты внутрь).
- **`UltraGamingMode-Setup.exe`** / **`UltraGamingMode.msi`** — классические установщики NSIS и WiX с ярлыками в меню «Пуск».
- **Безопасный демо-просмотр без прав администратора (`--demo-mode`):** `UltraGamingMode.exe --demo-mode` открывает интерфейс на тестовых данных без запроса UAC и без каких-либо изменений ОС (подходит для ознакомления и снятия скриншотов).
- **Winget / Scoop (`TODO`):** локальные манифесты уже подготовлены в [`packaging/`](packaging/README.md) — установка через официальные репозитории `ScoopInstaller/Extras` и `microsoft/winget-pkgs` станет доступна после принятия PR в апстрим.

---

## ⚡ Почему Ultra Gaming Mode?

- **Чистый нативный Rust + Slint 1.19 без WebView2 и размытия DWM:** интерфейс весит ~15 МБ на диске, рендерится строго непрозрачно (без `Mica` / `Acrylic`) и при закрытии в системный трей полностью останавливает фоновые таймеры UI (`0` системных вызовов и `0.0%` CPU в простое).
- **Двуязычный интерфейс (`RU / EN`) с автоопределением:** автоматически выбирает русский язык на системах RU/CIS и английский на зарубежных локалях; переключатель `RU / EN` доступен в шапке окна, в настройках и через `--lang=ru|en`.
- **Предпросмотр изменений (`Dry-Run`) и окно «О программе»:** до нажатия кнопки оптимизации можно открыть 6-ю вкладку и увидеть точный список служб, процессов, твиков реестра, защит и план отката именно под текущее железо.
- **100% обратимость и сторож ядра `HKLM\RunOnce` + `SYSTEM` Watchdog:** перед применением игрового режима создаётся полный JSON-снимок исходного состояния (`Backups\active_state.json`). Даже при отключении света или синем экране Windows сама восстановит штатное состояние при следующем запуске или входе.
- **Тактический `Mini HUD` (`388×248`) и живая шкала `RAM / Standby`:** быстрое переключение режима по `F10`, удержание разрешения системного таймера `0.500 мс` (`NtSetTimerResolution`) и прямая очистка кэша страниц `Standby List` через `NtSetSystemInformation` в 1 клик.
- **Кнопка «Поделиться отчётом» (`Copy Report`) для Discord и Reddit:** в 1 клик копирует обезличенную Markdown-сводку (ОС, ЦП, GPU, очищенный Standby RAM, таймер, длительность сессии и статус Watchdog — с автоматическим вырезанием имени пользователя и локальных путей).
- **Встроенная защита Zapret / WinDivert и периферии:** жёсткий белый список из **95 компонентов** защищает обход DPI (`zapret`, `WinDivert`, `winws`, `winws2` + сохранение `RFC 1323 TCP Timestamps`), античиты, микрофон (`camsvc`), скриншоты `PrtSc` (`CaptureService`, `cbdhsvc`), мыши `1000–8000 Гц` и USB-модем iPhone.
- **Умная адаптация под конкретное железо:** движок сам распознаёт топологию процессора (распарковка ядер + `Low-Core Guard`), дискретную видеокарту (`MSI Mode` + AMD `ULPS/DXNAVI` + NVIDIA `Per-Core DPC` + безопасный `Flip Model` для HDR и OBS), бюджет памяти (`8 ГБ Low-RAM Guard`) и механические `HDD` (защита от 100% загрузки шпинделя).

---

## ⚖️ Сравнение с аналогами

| Критерий | **Ultra Gaming Mode** | **Chris Titus WinUtil** | **AtlasOS / кастомные ISO** | **Твикеры на Electron / WebView2** |
|:---|:---:|:---:|:---:|:---:|
| **Переустановка Windows** | Не нужна | Не нужна | Требуется чистая установка / Playbook | Не нужна |
| **Полный автооткат при сбое / ребуте** | **Да (`JSON` + `HKLM\RunOnce` + `SYSTEM`)** | Нет (ручные точки восстановления) | Нет (необратимое вырезание ОС) | Редко / частично |
| **Потребление ОЗУ и нагрузка в трее** | **Нативный Rust+Slint (`0%` CPU в трее)** | PowerShell Runspace GUI | Нет фонового процесса | `180–450 МБ` ОЗУ (Chromium) |
| **Предпросмотр (`Dry-Run`) до запуска** | **Встроен (вкладка с адаптивным планом)** | Частично | Только чтение Playbook | Редко |
| **Защита `Zapret` / `WinDivert` (DPI)** | **Встроена + сохранение TCP Timestamps** | Нет | Нет | Нет |
| **Контроль `0.500 мс` таймера и `Standby RAM`** | **Встроено (Win32 / NTAPI)** | Нет | Внешние утилиты | Часто через сторонние `.exe` |
| **Совместимость с FACEIT / Vanguard / EAC** | **100% (белый список + Ring-0 IFEO)** | Зависит от выбранных чекбоксов | Частые проблемы с Vanguard / VBS | Зависит от реализации |
| **Открытый код, SHA-256 и Provenance** | **MIT + GitHub Attestation + SHA-256** | MIT | Открытые Playbook | Часто закрытый код |

---

## 🎨 Интерфейс: `Mini HUD`, 8 тем и предпросмотр `Dry-Run`

В приложении доступны **8 полностью непрозрачных тем** (5 тёмных: *Тёмная классика*, *OLED Обсидиан*, *Изумрудный тактик*, *Графит и янтарь*, *Полуночный фиолет* — и 3 светлых: *Светлая классика*, *Тёплый день*, *Морозный сланец*), а также опциональный **тактический стиль HUD** с чёткими углами `4px`, угловыми скобками и табличными метриками на шрифте `Cascadia Code`.

| Полное окно (`960×680`, тактический стиль HUD) | Компактный режим `Mini HUD` (`388×248`, `F10`) |
|:---:|:---:|
| <img src="assets/screenshots/hero-dashboard.png" width="540" alt="Главное окно Ultra Gaming Mode" /> | <img src="assets/screenshots/mini-hud.png" width="320" alt="Компактный режим Mini HUD 388x248" /> |

<!-- TODO: добавить сетку скриншотов v4.3.0 (--demo-mode) для новых вкладок и тем: Dry-Run Preview, About Modal, EN-локализация, OLED Обсидиан и Графит и янтарь -->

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

<!-- TODO: добавить скриншоты CapFrameX / PresentMon / LatencyMon (1% Low / 0.1% Low) от автора и сообщества (см. Issue-форму "Benchmark Result") -->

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
- **Ликвидация 100% загрузки механического HDD:** остановка `SysMain`, `WSearch`, `ScheduledDefrag` и фонового сканирования снижает активность диска в простое со `100%` до **`0–2%`**, убирая зависания на 5–10 секунд при подгрузке локаций.
- **Освобождение ОЗУ на 8 ГБ системах (`Low-RAM Guard`):** потребление памяти на рабочем столе падает с **`~5.4 ГБ` до `~2.2 ГБ`**, оставляя **`~5.8 ГБ`** чистой физической памяти без ухода в своп.
- **Удержание частот на 2 ядрах / 4 потоках (`Low-Core Guard`):** `CPMINCORES 100` и `PROCTHROTTLEMIN 100` убирают просадки частоты ЦП в перестрелках.

</details>

---

## 🛡️ Безопасность, античиты и проверка сборки

1. **Полная безопасность для античитов (FACEIT AC, Riot Vanguard, EasyAntiCheat, BattlEye, VAC):**
   - Программа **не внедряется** в игровые процессы, не читает память игр, не ставит собственные драйверы ядра и не модифицирует сетевые пакеты игры.
   - Приоритеты для игр задаются исключительно документированным системным механизмом `HKLM\...\Image File Execution Options\<game>.exe\PerfOptions` до запуска процесса, а все службы античитов (`FACEIT`, `vgk`, `vgc`, `EasyAntiCheat`, `BEService`) заблокированы от отключения в неизменяемом белом списке.
2. **Никакой телеметрии и скрытой сетевой активности:**
   - Единственный сетевой запрос приложения — обращение к публичному API `api.github.com/repos/RagTagsky/Win11-Gaming-Optimizer/releases/latest` для проверки обновлений (с жёсткой проверкой домена `github.com` и сверкой `SHA-256` перед установкой).
3. **Прозрачная сборка, `SHA-256` и GitHub Build Provenance Attestation:**
   - Код полностью открыт под лицензией MIT и проверяется автоматическими тестами в [GitHub Actions](https://github.com/RagTagsky/Win11-Gaming-Optimizer/actions), а релизы `v4.3.0+` дополнительно подписываются криптографической аттестацией `actions/attest-build-provenance@v2`.
   - Проверить подлинность скачанного файла можно через `SHA256SUMS.txt` и `gh attestation verify`:
     ```powershell
     Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256
     gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
     ```
   - **VirusTotal (`SHA-256`):** прямые ссылки проверки по хэшу `https://www.virustotal.com/gui/file/<sha256>` для `UltraGamingMode.exe`, `UltraGamingMode-Setup.exe` и `UltraGamingMode.msi` автоматически публикуются в описании каждого релиза на [GitHub Releases](https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/latest). Подробнее о том, почему эвристика AV иногда реагирует на неподписанные системные утилиты, читайте в [SECURITY.md](SECURITY.md).

---

## 🧭 Возможности приложения по вкладкам

| Вкладка | Что внутри |
|:---|:---|
| **1. Обзор** | Статус режима AAA, включение / возврат штатной Windows в 1 клик, карточка конвейера (`Графика и DWM`, `Ядро и ввод HID`, `Память и таймер`, `Сеть и защита DPI`), фиксация таймера `0.500 мс`, живая шкала `RAM / Standby` с мгновенной очисткой, кнопка **«Поделиться отчётом»** и быстрый переход в **«Предпросмотр»**. |
| **2. Процессы** | Агрегированный список запущенных программ с расходом ОЗУ, базой из **181 описания (`RU / EN`)** (`process_descriptions.json`), фильтром и защитой ядра Windows, античитов и `Zapret` (`winws`/`winws2`). |
| **3. Службы** | Быстрые пресеты оборудования (`Wi-Fi` с автопроверкой активной сети, `Bluetooth`, `FACEIT AC`, `Камера`, `Xbox / Store`, `VPN / PPPoE`, `Принтер`), список служб с **328 описаниями (`RU / EN`)** (`service_descriptions.json`) и защитой 95 критических служб. |
| **4. Настройки** | Выбор языка интерфейса (`Русский` / `English`), сетка из **8 тем 4×2**, тумблер **«Тактический стиль HUD»**, быстрый вход в `Mini HUD`, автозапуск вместе с Windows без окна UAC (`--tray`), настройка автоочистки Standby ОЗУ (`1–4 ГБ`) и кнопка **«О программе и целостность»**. |
| **5. Обслуживание** | Очистка Standby-кэша ОЗУ, самопроверка движка, ремонт микрофона / `PrtSc` / служб, очистка кэша шейдеров GPU (AMD / NVIDIA / Intel / DirectX + неактивных пакетов `DriverStore`), сброс DisplayPort / DWM и обратимый **Win11 Debloat (29 твиков)**. |
| **6. Предпросмотр (`Dry-Run`)** | Полный аудит будущих изменений **без касания системы**: адаптивный профиль железа, точное количество служб и процессов, список твиков (`Таймер`, `ЦП/ОЗУ`, `Планировщик/HID`, `GPU/Сеть`, `ETW`), активная защита (`Zapret`, античиты, ядро ОС) и жизненный цикл отката. |

---

## 🔬 Техническая архитектура и документация

<details>
<summary><b>🛡️ Жизненный цикл снимка состояния и сторожа HKLM\RunOnce + SYSTEM Watchdog</b></summary>

<br />

```
[Штатная Windows] ──(Включение)──> [JSON-снимок Backups\active_state.json] ──(Перезагрузка)──> [Игровой режим AAA]
        ▲                                                                                              │
        └────────────────────(Ручной возврат в 1 клик или автооткат RunOnce / SYSTEM)──────────────────┘
```

1. **Предполётный снимок (`Backups\active_state.json`):** до изменения любой службы или ключа реестра сохраняются точные типы запуска всех целевых служб, карантин ярлыков автозагрузки (`User` и `ProgramData` раздельно), схема питания, `MSI Mode`, `ULPS`, параметры сетевых адаптеров, `NTFS`, `DPC`, буферы `mouclass`/`kbdclass`, `BCDedit`, стек `TCP/AFD` и `HAGS`.
2. **Двухконтурный автономный сторож (`HKLM\RunOnce` + `UltraGamingMode_Watchdog`):** взводится при входе в игровой режим. Если ПК перезагрузился штатно, завис или потерял питание — сторож автоматически распаковывает `active_state.json` при старте/входе и возвращает все параметры Windows на место.

</details>

<details>
<summary><b>⚙️ Полный перечень 19 низкоуровневых модулей оптимизации</b></summary>

<br />

1. **Целевая выгрузка 205 фоновых служб:** телеметрия (`DiagTrack`, `DPS`), Hyper-V/RDP, индексация (`WSearch`, `SysMain`), фоновые апдейтеры, печать и неиспользуемые UWP-шаблоны.
2. **Неизменяемый белый список (95 служб):** `GameInputSvc`, `hidserv` (`1000–8000 Гц`), `Audiosrv`, `camsvc` (микрофон), `CaptureService` + `cbdhsvc` (`PrtSc`), `Dhcp`, `Dnscache`, `FACEIT`, `vgk`/`vgc`, `EasyAntiCheat`, `BEService`, `zapret`, `WinDivert`, `WinDivert14`.
3. **Временная пауза сканирования в реальном времени** на время игровой сессии с автоматическим включением при откате.
4. **Выгрузка фонового софта и изолированный карантин автозагрузки** с сохранением путей со спецсимволами (`-LiteralPath`).
5. **Отключение виджетов панели задач и онлайн-поиска Bing** (минус до 6 фоновых процессов `msedgewebview2.exe`).
6. **Отключение алгоритма Нагла (`TCPNoDelay = 1`, `TcpAckFrequency = 1`) и энергосбережения `*EEE`.**
7. **Распарковка 100% ядер ЦП (`CPMINCORES 100`), `Low-Core Guard` (`PROCTHROTTLEMIN 100`) и очистка 12 папок кэша шейдеров GPU.**
8. **Адаптивный GPU-движок:** поиск активной дискретной карты и перевод в `MSI Mode` (`MSISupported = 1`, `DevicePriority = 3`) + отключение `AMD ULPS`.
9. **Диагностика и безопасное переключение `VBS / HVCI` (Изоляция ядра).**
10. **Оптимизация ввода-вывода `NTFS` (`disablelastaccess 1`, `disable8dot3 1`).**
11. **Твики физических сетевых адаптеров:** отключение `*FlowControl`, `*InterruptModeration`, `RSC`, `WoL` + `MSI Mode` для PCIe NIC (с защитой `Apple Mobile Device Ethernet` и `Wintun`).
12. **Нативная очистка памяти (`EmptyWorkingSet` + `NtSetSystemInformation(MemoryPurgeStandbyList)`).**
13. **Инструменты экстренного ремонта:** сброс топологии `DisplayPort / MPO` и мгновенное восстановление микрофона, поиска и `PrtSc`.
14. **Тюнинг DPC ядра и планировщика:** `DisablePagingExecutive = 1` (на `>= 16 ГБ`), `Win32PrioritySeparation = 0x26`, `PowerThrottlingOff = 1`.
15. **Очереди ввода мыши и клавиатуры (`100` пакетов, защитный порог `>= 32`)** без изменения кривой сенсора.
16. **Синхронизация системных таймеров `BCDedit`** (сохранение аппаратного `Invariant TSC`).
17. **Стек TCP Gaming с автозащитой Zapret:** сохранение `RFC 1323 timestamps=enabled` при наличии обхода DPI, `rss=enabled`, `ecncapability=disabled`.
18. **Аппаратное планирование GPU (`HAGS`)** с автозащитой от статтеров Source 2 на картах AMD Polaris / RDNA2.
19. **Конвейер AAA Frame Pacing (`v4.0+`):** `Winsock AFD Fast-Path (64 КБ)`, `DirectX Flip Model + VRR + MPO Safe`, `NVIDIA Per-Core DPC`, `AMD DXNAVI anti-stutter`, `Ring-0 IFEO` приоритеты для 15 игр, разгрузка прерываний `NVMe/SATA`, запрет сна `USB/HID` и декларативный **Win11 Debloat (29 твиков)** с отдельным снимком `debloat_snapshot.json`.

</details>

<details>
<summary><b>⌨️ Флаги запуска GUI, консольный режим (PowerShell CLI) и структура проекта</b></summary>

<br />

#### Флаги запуска нативного приложения (`UltraGamingMode.exe`)
```powershell
UltraGamingMode.exe --demo-mode                   # Безопасный просмотр без UAC и изменений ОС
UltraGamingMode.exe --demo-mode --lang=en --hud   # Английский интерфейс в стиле Tactical HUD
UltraGamingMode.exe --demo-mode --mini-hud        # Запуск сразу в компактном Mini HUD (388×248)
UltraGamingMode.exe --demo-mode --tab=5           # Открыть сразу вкладку предпросмотра (Dry-Run)
UltraGamingMode.exe --tray                        # Скрытый запуск в системный трей (для автозапуска)
```

#### Консольный режим движка (от имени администратора)
```powershell
# Статус системы и активных оптимизаций
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action Status

# Подготовить игровой режим / вернуть штатную Windows
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action Enable
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action Restore

# Очистить Standby-кэш ОЗУ / кэш шейдеров и старые пакеты видеодрайверов
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action CleanMemory
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action FlushShaderCache

# Экстренный ремонт DisplayPort или микрофона / служб
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action RepairDisplay
powershell.exe -ExecutionPolicy Bypass -File .\UltraGamingMode.ps1 -Action RepairServices
```

#### Структура репозитория
```text
Win11-Gaming-Optimizer/
├── Cargo.toml                 # Манифест Rust (Slint 1.19, tray-icon, muda; LTO + strip)
├── build.rs                   # Компиляция Slint, VERSIONINFO и иконка приложения
├── Build-Release.ps1          # Сборка Portable EXE, NSIS Setup, WiX MSI и SHA256SUMS.txt
├── src/                       # Нативный Rust-бэкенд (Win32/NTAPI, Dry-Run, трей, темы, апдейтер)
├── slint/                     # Декларативный UI Slint (окно 960×680, Mini HUD 388×248, 8 тем, RU/EN)
├── Core/                      # Модули движка состояний, служб и аппаратных оптимизаций
├── Config/                    # Списки служб/процессов и двуязычные базы (509 описаний)
├── installer/                 # Конфигурации нативных установщиков NSIS и WiX
├── packaging/                 # Готовые шаблоны манифестов Scoop и Winget (1.6)
└── Tests/                     # Автоматические тесты универсального движка
```

</details>

<details>
<summary><b>🔨 Сборка из исходного кода и запуск тестов</b></summary>

<br />

Требуется установленный **Rust (`stable-x86_64-pc-windows-msvc`)** и **Visual Studio C++ Build Tools** (никаких Node.js или WebView2 SDK). Подробнее о правилах разработки — в [CONTRIBUTING.md](CONTRIBUTING.md).

```powershell
# Проверка компиляции и запуск модульных тестов Rust + движка
$env:RUSTFLAGS = "-D warnings"
cargo check --all-targets
Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue
cargo test
pwsh -NoProfile -ExecutionPolicy Bypass -File .\Tests\Verify-UniversalEngine.ps1

# Релизная сборка портативного UltraGamingMode.exe
cargo build --release

# Полная упаковка релиза (.bin\UltraGamingMode.exe, Setup.exe, .msi и SHA256SUMS.txt)
.\Build-Release.ps1 -Tag v4.3.1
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
