# Руководство для контрибьюторов (Contributing Guide)

**🇷🇺 Русский (основной)** · [🇺🇸 English Summary](#english-summary)

Спасибо за интерес к развитию **Ultra Gaming Mode**! Чтобы проект оставался быстрым, безопасным для античитов и на 100% обратимым, пожалуйста, соблюдайте описанные ниже правила архитектуры и проверки перед отправкой Pull Request.

---

## 1. Настройка среды разработки (Windows)

Никакого Node.js, Electron или WebView2 SDK не требуется. Для сборки нужны только:
1. **Rust (`stable-x86_64-pc-windows-msvc`)** через [rustup.rs](https://rustup.rs/).
2. **Visual Studio Build Tools** с компонентом *Разработка классических приложений на C++* (`Desktop development with C++`) и Windows 10/11 SDK.
3. *(Опционально для полной упаковки установщиков)* **NSIS** (`makensis.exe`) и **WiX Toolset v3.14** (`candle.exe`, `light.exe`).

### Быстрая проверка UI без прав администратора (`--demo-mode`)
Для разработки интерфейса, тестирования локализации (`RU / EN`) и снятия чистых скриншотов используйте безопасный режим без UAC и без записи на диск или в реестр:

```powershell
cargo run -- --demo-mode
cargo run -- --demo-mode --lang=en --hud
cargo run -- --demo-mode --mini-hud
cargo run -- --demo-mode --theme=oled-obsidian --tab=3
```

---

## 2. Обязательные проверки перед Pull Request

Перед каждым PR обе проверки должны проходить с кодом возврата `0`:

```powershell
# 1. Строгая проверка компиляции Rust без предупреждений
$env:RUSTFLAGS = "-D warnings"
cargo check --all-targets --color never

# 2. Модульные тесты Rust, Slint и встроенной самодиагностики движка / JSON-конфигов
cargo test --color never
Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue
```

Если в системе установлен `cargo-clippy`, также выполните:
```powershell
cargo clippy --all-targets --color never -- -D warnings
```

---

## 3. Строгие архитектурные инварианты

Изменения, нарушающие следующие правила, не будут приняты:

1. **Zero WebView2 & Zero Glass/Blur:**
   - Никаких встраиваемых браузеров и никакого DWM-размытия (`Mica`, `Acrylic`, `DwmExtendFrameIntoClientArea`, `DWMWA_SYSTEMBACKDROP_TYPE`).
   - Все 8 тем в `src/themes.rs` обязаны оставаться полностью непрозрачными (`alpha == 255`).
2. **Нулевая нагрузка в трее (`0%` Polling):**
   - Таймеры опроса памяти и статуса (`ram_poll_timer`) должны останавливаться при сворачивании в трей, минимизации окна или на вкладках без живой шкалы RAM.
3. **100% обратимость:**
   - Любой новый твик реестра, службы или сети обязан предварительно сохранять исходное значение в `Backups\active_state.json` (или `debloat_snapshot.json`) и корректно откатываться при выходе или срабатывании `HKLM\RunOnce` / `UltraGamingMode_Watchdog` (`LogonType=InteractiveToken`, `RunLevel=HighestAvailable`).
4. **Защита Zapret / WinDivert и античитов:**
   - Службы и процессы `zapret`, `WinDivert`, `WinDivert14`, `winws`, `winws2`, а также античиты (`FACEIT`, `vgk`, `vgc`, `EasyAntiCheat`, `BEService`) и ядро Windows (`RpcSs`, `Audiosrv`, `Dhcp`, `Dnscache`, `camsvc`, `CaptureService`, `cbdhsvc`) **никогда** не должны попадать в чёрный список или отключаться.
   - При наличии Zapret/WinDivert параметр `RFC 1323 TCP Timestamps` должен сохраняться включённым.
5. **Нулевая телеметрия:**
   - Никакой скрытой аналитики, пингов или отправки отчётов. Отчёт для Discord/Reddit формируется локально в буфер обмена с автоматическим вырезанием имени пользователя и локальных путей.
6. **Локализация (`RU` основной + `EN`) и кодировка:**
   - Все видимые строки UI должны поддерживать оба языка (`ThemeTokens.is-en` в Slint и `AppLanguage` в Rust) и корректно помещаться без обрезания при минимальном размере окна (`860×600`) и в `Mini HUD` (`388×248`), для всех 5 вкладок (`--tab=0..4`).
   - Все текстовые файлы (`.rs`, `.slint`, `.ps1`, `.json`, `.yml`, `.md`, `.html`) должны сохраняться строго в **UTF-8 без BOM** с окончаниями строк **LF (`\n`)** по умолчанию, кроме 6 файлов с обязательным **CRLF (`\r\n`)**:
     - `Config/process_descriptions.json`
     - `Config/service_descriptions.json`
     - `src/backend/debloat.rs`
     - `src/backend/repairs.rs`
     - `src/backend/scm_manager.rs`
     - `src/backend/startup_quarantine.rs`

---

<a id="english-summary"></a>
## English Summary

Thank you for contributing to **Ultra Gaming Mode**!

### Local Dev Setup (Windows)
- Install **Rust (`stable-x86_64-pc-windows-msvc`)** and **Visual Studio C++ Build Tools** (Desktop development with C++ + Windows SDK). No Node.js, WebView2 SDK, or external runtime scripts are needed.
- Use `--demo-mode` to iterate on UI, themes, and localization without UAC prompts or modifying host state:
  ```powershell
  cargo run -- --demo-mode --lang=en --hud
  ```

### Mandatory Verification Gates
Every PR must pass both checks with zero warnings/failures:
1. `$env:RUSTFLAGS = "-D warnings"; cargo check --all-targets --color never`
2. `$env:RUSTFLAGS = "-D warnings"; cargo test --color never`

### Non-Negotiable Architecture Rules
- **Zero WebView2 / Zero Glass:** Strictly opaque rendering (`alpha == 255`), no `Mica`/`Acrylic`/`DWM` backdrop blur.
- **0% Background Tray Polling:** Live RAM timers must stop when minimized, hidden in tray, or off the Dashboard.
- **100% Reversible State:** Every tweak must snapshot previous state into `Backups\active_state.json` (or `debloat_snapshot.json`) and restore cleanly via `HKLM\RunOnce` / `UltraGamingMode_Watchdog` (`InteractiveToken` + `HighestAvailable`).
- **Zapret / Anti-Cheat Safety:** Never disable or terminate `zapret`, `WinDivert`, `winws`/`winws2`, `FACEIT`, `Vanguard`, `EAC`, `BattlEye`, or immutable OS core services; always preserve `RFC 1323 TCP Timestamps` when DPI bypass is detected.
- **Zero Telemetry & Clean Encoding:** Keep all files **UTF-8 without BOM** (using **LF** everywhere except the 6 **CRLF** files: `Config/process_descriptions.json`, `Config/service_descriptions.json`, `src/backend/debloat.rs`, `src/backend/repairs.rs`, `src/backend/scm_manager.rs`, `src/backend/startup_quarantine.rs`) and provide complete **RU + EN** localization across all 5 tabs (`--tab=0..4`) without UI clipping.
