# Политика безопасности (Security Policy)

**🇷🇺 Русский (основной)** · [🇺🇸 English Summary](#english-summary)

---

## Поддерживаемые версии

| Версия | Статус поддержки |
|:---|:---|
| `4.x` (Rust + Slint) | ✅ Активно поддерживается и получает исправления безопасности |
| `< 4.0` (устаревшая ветка) | ❌ Не поддерживается (рекомендуется обновление до `4.3.x`) |

---

## Сообщение об уязвимостях

Если вы обнаружили уязвимость (например, проблему с правами доступа, небезопасной распаковкой при автообновлении, обходом белого списка защищённых процессов/служб или ошибкой отката `RunOnce`), **пожалуйста, не создавайте публичный Issue**.

Отправьте конфиденциальное сообщение через встроенный механизм GitHub:
- 👉 [**GitHub Private Vulnerability Reporting (Security Advisories)**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/security/advisories/new)

Постарайтесь приложить:
1. Версию приложения и способ установки (`Portable EXE`, `NSIS Setup`, `WiX MSI` или сборка из исходников).
2. Последовательность шагов для воспроизведения и описание потенциального воздействия.
3. Логи или патч/рекомендацию, если они есть.

---

## Проверка подлинности сборок (`SHA-256` и Build Provenance)

Все официальные бинарные файлы (`UltraGamingMode.exe`, `UltraGamingMode-Setup.exe`, `UltraGamingMode.msi`) собираются на чистых раннерах **GitHub Actions** (`windows-latest`) непосредственно из публичного исходного кода в этом репозитории.

### 1. Сверка криптографического хэша `SHA-256`
Сравните хэш скачанного файла с официальным `SHA256SUMS.txt` из соответствующего релиза:

```powershell
Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256
```

### 2. Криптографическая проверка происхождения сборки (GitHub Build Provenance Attestation)
Начиная с релизов `v4.3.0+`, рабочий процесс `.github/workflows/release.yml` подписывает артефакты аттестацией `actions/attest-build-provenance@v2`. Вы можете математически доказать через [GitHub CLI (`gh`)](https://cli.github.com/), что бинарник собран именно CI этого репозитория без подмены:

```powershell
gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
gh attestation verify .\UltraGamingMode-Setup.exe --repo RagTagsky/Win11-Gaming-Optimizer
gh attestation verify .\UltraGamingMode.msi --repo RagTagsky/Win11-Gaming-Optimizer
```

### 3. Встроенная защита автообновления
Модуль автообновления (`src/backend/updater.rs`) обращается только к `api.github.com/repos/RagTagsky/Win11-Gaming-Optimizer/releases/latest`, жёстко проверяет домен загрузки (`github.com` / `objects.githubusercontent.com`) и **никогда не запускает** скачанный пакет без совпадения `SHA-256` из `SHA256SUMS.txt`.

---

## Почему антивирусы и SmartScreen могут выдавать эвристическое предупреждение

Иногда Windows Defender SmartScreen или сторонние антивирусы помечают open-source оптимизаторы Windows как `Unknown Publisher` или эвристическое предупреждение (`Generic` / `PUA`). Причины прозрачны и проверяются в исходном коде:

1. **Отсутствие коммерческой EV-подписи кода:** проект распространяется бесплатно под лицензией MIT без платного сертификата Code Signing.
2. **Легитимные низкоуровневые вызовы Windows (NTAPI / Win32):**
   - `NtSetSystemInformation(MemoryPurgeStandbyList = 80)` и `EmptyWorkingSet` для очистки кэша страниц ОЗУ;
   - `NtSetTimerResolution` для удержания системного таймера `0.500 мс`;
   - запись сторожа аварийного отката `HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce\*UltraGamingModeRestore` и задачи Планировщика `UltraGamingMode_Watchdog` (`SYSTEM`);
   - управление службами, `bcdedit` и опциональная пауза сканирования в реальном времени на время игровой сессии (строго с возвратом при откате и без попыток обхода Tamper Protection).

**Гарантии безопасности для античитов и сети:**
- Приложение **не внедряет DLL** в процессы, **не читает и не изменяет память игр**, **не устанавливает собственные драйверы ядра** и не содержит телеметрии.
- Игровые приоритеты задаются документированным путём реестра `Image File Execution Options\<game>.exe\PerfOptions`.
- Если вы не доверяете готовым бинарникам, соберите проект локально из исходного кода командой `cargo build --release`.

---

<a id="english-summary"></a>
## English Summary

### Supported Versions
- **`4.x` (Rust + Slint):** Actively supported with security and reliability updates.
- **`< 4.0`:** End-of-life; please upgrade to `4.3.x`.

### Reporting a Vulnerability
Please do **not** open public GitHub issues for security bugs, privilege escalation vectors, or rollback/whitelist bypasses. Report privately via:
- [**GitHub Private Vulnerability Reporting**](https://github.com/RagTagsky/Win11-Gaming-Optimizer/security/advisories/new)

### Verifying Release Integrity (`SHA-256` & Build Provenance)
All release binaries are compiled directly on GitHub Actions (`windows-latest`) from this public repository:

```powershell
# 1. Verify SHA-256 against SHA256SUMS.txt
Get-FileHash .\UltraGamingMode.exe -Algorithm SHA256

# 2. Verify SLSA / GitHub Build Provenance Attestation (v4.3.0+)
gh attestation verify .\UltraGamingMode.exe --repo RagTagsky/Win11-Gaming-Optimizer
```

### Why Antivirus Heuristics / SmartScreen May Trigger
1. **Unsigned MIT Open-Source Binary:** Published without a paid commercial EV Code Signing certificate.
2. **Low-Level Win32 / NTAPI & Recovery Watchdog Calls:** Uses `NtSetSystemInformation` (Standby purge), `NtSetTimerResolution` (`0.500 ms`), `HKLM\...\RunOnce\*UltraGamingModeRestore`, `UltraGamingMode_Watchdog` scheduled task, and reversible service/registry tuning.
3. **Anti-Cheat & Privacy Guarantees:** Zero DLL injection, zero game memory access, zero custom kernel drivers, zero telemetry, and zero background network activity outside explicit `api.github.com` release checks verified via `SHA-256`. You can audit the full source and compile from source via `cargo build --release`.
