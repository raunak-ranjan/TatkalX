# TatkalX Release Checklist, Upgrade Safety & Code-Signing Guide

## 1. Application Data & Upgrade / Uninstall Safety
- **Database Location**: Tauri stores `tatkalx.sqlite3` inside the per-user AppData directory (`%APPDATA%\com.tatkalx.desktop\tatkalx.sqlite3`).
- **Passenger Encryption**: Passenger rosters are encrypted at rest with Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`) bound to the current Windows user account.
- **Upgrades (NSIS & MSI)**: Upgrading TatkalX replaces application binaries in `%LOCALAPPDATA%\TatkalX` (NSIS `currentUser`) or `%ProgramFiles%\TatkalX` (MSI). It does **not** delete or overwrite `%APPDATA%\com.tatkalx.desktop\tatkalx.sqlite3`. Existing journeys, schedules, settings, and DPAPI-encrypted passenger data are preserved automatically, and SQLite schema migrations (`PRAGMA user_version`) run transactionally on first launch of the new version.
- **Uninstall**: Uninstalling via Windows *Apps & Features* removes the TatkalX executable, shortcuts, and Windows startup entry (if disabled). User data in `%APPDATA%\com.tatkalx.desktop\` is preserved by default unless manually deleted by the user.

## 2. Code-Signing Readiness
- **Why Unsigned Installers Trigger SmartScreen**: Windows Defender SmartScreen and Windows Smart App Control warn or block unsigned `.exe` / `.msi` installers that lack an established Microsoft reputation or trusted Authenticode signature.
- **Certificate Required**: A valid **Windows Authenticode Code Signing Certificate** (EV or OV from a Microsoft-trusted Root CA, or Azure Trusted Signing). Self-signed certificates must **never** be shipped to end users.
- **Secret Storage & CI Consumption**:
  - Store certificates/credentials only in **GitHub Actions Encrypted Secrets** (e.g., `WINDOWS_CERT_BASE64`, `WINDOWS_CERT_PASSWORD`, or Azure Trusted Signing OIDC secrets)—never in Git.
  - Until a legitimate certificate is configured, `.github/workflows/release-windows.yml` builds **unsigned** NSIS and MSI bundles and uploads them as workflow artifacts without publishing a public GitHub Release.

## 3. Pre-Release Checklist
- [ ] `npm run build` passes with 0 TypeScript/Vite errors.
- [ ] `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` passes.
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings` passes with 0 warnings.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes all unit & integration tests on Windows.
- [ ] `version` matches across `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json` (`0.1.0`).
- [ ] Manual install, upgrade, and uninstall test procedure completed (using synthetic passenger data only).

## 4. Manual Installation, Upgrade & Uninstall Test Procedure
Use **synthetic test data only** (never real passenger PII):
1. **Fresh Install**: Run the generated NSIS `.exe` (or `.msi`) installer on a Windows 10/11 machine. Verify Start Menu / Desktop shortcuts and launch TatkalX.
2. **Create Journey & Passengers**: Create a journey (e.g., `12301`, `HWH` → `NDLS`, class `3A`), add 1–2 synthetic passengers with berth preferences, confirm origin date and route, and save.
3. **Verify Persistence**: Close TatkalX completely (`Quit`) and reopen. Confirm the journey, passengers, and settings (`notificationsEnabled`, `closeToTray`, `startMinimized`) are intact.
4. **Test Upgrade**: Bump version (e.g., `0.1.0` → `0.1.1` in a test build), run the new installer over the existing installation, and launch TatkalX. Confirm `%APPDATA%\com.tatkalx.desktop\tatkalx.sqlite3` is preserved and DPAPI passenger data decrypts cleanly.
5. **Test Uninstall**: Uninstall TatkalX from Windows *Settings → Apps → Installed apps*. Verify binaries and shortcuts are removed while `%APPDATA%\com.tatkalx.desktop\` remains intact unless manually removed.

## 5. SQLite Backup & Recovery
- **Creating a Backup**: Open **Automation → Database Backup & Recovery → Create Backup**. TatkalX uses SQLite's online backup API (`rusqlite::backup::Backup`) to write a staged `.sqlite3` file, runs `PRAGMA integrity_check` and schema validation, and only then moves it into `%APPDATA%\com.tatkalx.desktop\backups\tatkalx-backup-YYYYMMDD-HHMMSS.sqlite3`.
- **DPAPI Portability**: Passenger rosters remain DPAPI-encrypted inside backups (`dpapi:...`). A backup **cannot decrypt passenger rosters on a different Windows user account** or different Windows machine; TatkalX surfaces a DPAPI warning if any rows are unreadable on the current account.
- **Restoring Safely**: Selecting **Restore** validates the backup file, tests schema migration in a temporary staging file, creates an automatic `pre-restore-*.sqlite3` safety backup of current live data, restores the database, and reconciles schedules without auto-launching missed jobs.

## 6. Beta Release Candidate (`v0.1.0-beta.1`) Notes & Troubleshooting
- **Release Notes Template**:
  - Release Candidate: `v0.1.0-beta.1` (package version `0.1.0`), target platform: Windows x64, installer artifacts: `TatkalX_0.1.0_x64-setup.exe` (NSIS) and `TatkalX_0.1.0_x64_en-US.msi` (WiX), unsigned.
  - Verified checks: `npm run build`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `npm audit`.
  - Known limitations: offline reference train data only, no live running status or seat availability, user-controlled IRCTC login/CAPTCHA/OTP/payment, machine must remain awake, DPAPI bound to current Windows user account.
- **Troubleshooting**:
  - *SmartScreen warning*: Expected for unsigned beta installers until an Authenticode certificate is configured.
  - *Schedule marked Missed*: Machine was asleep, shut down, or TatkalX was closed past the Tatkal opening window; use manual **Open IRCTC** if still needed.
  - *DPAPI Warning on restore*: Backup was created under a different Windows user account; re-enter passenger details under the current account.

## 7. Interactive Windows GUI Smoke-Test Checklist (For Controlled Beta)
Run on a clean Windows 10/11 desktop using **synthetic passenger data only**:
1. Launch TatkalX from Start Menu; verify dashboard loads with 0 console/runtime errors (`PASS / FAIL`).
2. Create journey (`12301`, `HWH` → `NDLS`, `3A`), add synthetic passenger with berth preference, edit, duplicate, and delete (`PASS / FAIL`).
3. Verify station autocomplete, offline train lookup, originating-date confirmation gate, and readiness checklist (`PASS / FAIL`).
4. Arm Automatic Mode, pause/resume/cancel via dashboard & tray menu, verify close-to-tray, start minimized, and autostart toggle (`PASS / FAIL`).
5. Create backup, restore backup, verify safety backup creation, and restart TatkalX to confirm persistence (`PASS / FAIL`).
