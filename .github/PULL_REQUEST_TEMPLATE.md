## Summary / Описание изменений

<!-- Describe what this PR changes and why / Кратко опишите суть изменений и причину -->

## Verification / Проверка перед отправкой

- [ ] `$env:RUSTFLAGS="-D warnings"; cargo check --all-targets --color never` passes with 0 warnings
- [ ] `cargo test --color never` passes completely
- [ ] `pwsh -NoProfile -ExecutionPolicy Bypass -File .\Tests\Verify-UniversalEngine.ps1` passes 100%
- [ ] All modified files are valid **UTF-8 without BOM**
- [ ] Zero glass / blur / Mica / Acrylic effects (`alpha == 255` across all 8 themes) and `0%` tray polling preserved
- [ ] Zero telemetry or unprompted network requests added
- [ ] **Zapret / WinDivert / `winws`** and **anti-cheat (FACEIT, Vanguard, EAC, BattlEye)** protection boundaries verified
- [ ] Bilingual UI (`RU` primary + `EN`) verified without clipping at `860×600` and `Mini HUD` (`388×248`)

## Screenshots / Скриншоты (if UI changed)

<!-- Tip: run with `--demo-mode` to capture clean UI screenshots without UAC or touching system state -->
