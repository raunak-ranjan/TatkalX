# TatkalX Chrome Companion Extension (Manifest V3)

Privacy-first Manifest V3 companion for **TatkalX** on Windows.

## Permissions & Security Boundaries
- **Permissions**: `storage`, `activeTab`, `nativeMessaging` (no broad tab/history/cookies/webRequest permissions).
- **Host Scope**: `https://www.irctc.co.in/*` only.
- **No Credential Access**: Never reads Chrome's password database or password input values; Google Chrome Password Manager remains responsible for IRCTC credentials.
- **User Control**: Login, CAPTCHA, OTP, quota/availability verification, final booking submission, and UPI/payment approval remain strictly user-operated.

## Build
```bash
cd chrome-extension
npm run build
npm test
```
The compiled MV3 extension is output to `chrome-extension/dist/` (ignored by Git).

## Beta Installation (Developer Mode Unpacked)
1. Build the extension (`npm run build` inside `chrome-extension/`).
2. Open Chrome → `chrome://extensions`.
3. Enable **Developer mode**.
4. Click **Load unpacked** and select `chrome-extension/dist`.
5. Copy the generated 32-character **Extension ID**.
6. In **TatkalX Desktop → Booking Copilot → Chrome Companion Extension**, paste the Extension ID and click **Register Native Host**.

## Native Messaging Host (`com.tatkalx.bridge`)
- TatkalX registers `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.tatkalx.bridge` pointing to `%APPDATA%\com.tatkalx.desktop\com.tatkalx.bridge.json` (no admin privileges required, no unauthenticated HTTP server, no `--remote-debugging-port`).
- To remove: click **Unregister Native Host** in TatkalX (or delete the HKCU registry key and `com.tatkalx.bridge.json`) and remove the unpacked extension in `chrome://extensions`.
