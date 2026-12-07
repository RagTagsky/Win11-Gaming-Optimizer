# Публикация пакетов в Scoop и Winget (Packaging Guide)

**🇷🇺 Русский (основной)** · [🇺🇸 English](#english-guide)

Шаблоны в каталоге `packaging/` готовы к отправке в официальные репозитории пакетов **после публикации релиза `v4.3.1` на GitHub Releases**. До принятия PR в апстрим вместо фиктивных хэшей в манифестах стоят явные заполнители `TODO`.

---

## 1. Обновление SHA-256 после публикации релиза `v4.3.1`

Скачайте `SHA256SUMS.txt` со страницы релиза или сгенерируйте команды подстановки в PowerShell:

```powershell
$tag = "v4.3.1"
$sums = (Invoke-WebRequest "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/$tag/SHA256SUMS.txt" -UseBasicParsing).Content
$sums
```

### Подготовка Scoop (`packaging/scoop/win11-gaming-optimizer.json`)
1. Замените `TODO_REPLACE_WITH_RELEASE_SHA256` на реальный 64-символьный хэш для `UltraGamingMode.exe` (в нижнем регистре).
2. Удалите из массива `"notes"` строку-напоминание про `TODO`.
3. Проверьте манифест локально:
   ```powershell
   scoop install .\packaging\scoop\win11-gaming-optimizer.json
   ```
4. Скопируйте файл как `bucket/win11-gaming-optimizer.json` в форк [`ScoopInstaller/Extras`](https://github.com/ScoopInstaller/Extras) и откройте Pull Request.

### Подготовка Winget (`packaging/winget/*.yaml`)
1. В `RagTagsky.UltraGamingMode.installer.yaml` замените оба заполнителя `TODO_REPLACE_WITH_64_CHAR_SHA256` на 64-символьные хэши для:
   - `UltraGamingMode-Setup.exe` (`nullsoft`)
   - `UltraGamingMode.msi` (`wix`)
   *(Winget принимает хэш в верхнем регистре, например `.ToUpperInvariant()`).*
2. Проверьте манифесты штатным валидатором Windows Package Manager:
   ```powershell
   winget validate --manifest .\packaging\winget\
   ```
3. Проверьте локальную установку (опционально с включённой политикой локальных манифестов):
   ```powershell
   winget settings --enable LocalManifestFiles
   winget install --manifest .\packaging\winget\
   ```
4. Разместите файлы в форке [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs) по пути `manifests/r/RagTagsky/UltraGamingMode/4.3.1/` и откройте Pull Request (либо используйте `wingetcreate submit`).

---

<a id="english-guide"></a>
## English Guide

The manifests under `packaging/` are pre-configured templates ready for submission to **ScoopInstaller/Extras** and **microsoft/winget-pkgs** once the `v4.3.1` GitHub Release is published. Explicit `TODO` placeholders are used until real release hashes exist.

### 1. Fetch Real SHA-256 Checksums
```powershell
$tag = "v4.3.1"
(Invoke-WebRequest "https://github.com/RagTagsky/Win11-Gaming-Optimizer/releases/download/$tag/SHA256SUMS.txt" -UseBasicParsing).Content
```

### 2. Scoop (`ScoopInstaller/Extras`)
1. Replace `TODO_REPLACE_WITH_RELEASE_SHA256` in `packaging/scoop/win11-gaming-optimizer.json` with the 64-character lowercase SHA-256 hash of `UltraGamingMode.exe` and remove the `TODO` note line.
2. Validate locally via `scoop install .\packaging\scoop\win11-gaming-optimizer.json`.
3. Submit a PR to `ScoopInstaller/Extras` adding `bucket/win11-gaming-optimizer.json`.

### 3. Winget (`microsoft/winget-pkgs`)
1. Replace both `TODO_REPLACE_WITH_64_CHAR_SHA256` placeholders in `packaging/winget/RagTagsky.UltraGamingMode.installer.yaml` with the uppercase 64-character SHA-256 hashes of `UltraGamingMode-Setup.exe` and `UltraGamingMode.msi`.
2. Validate with `winget validate --manifest .\packaging\winget\`.
3. Copy the 4 YAML files into `manifests/r/RagTagsky/UltraGamingMode/4.3.1/` in a fork of `microsoft/winget-pkgs` and open a Pull Request.
