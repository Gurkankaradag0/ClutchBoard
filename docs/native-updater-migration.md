# Native updater migration

This document is the release contract for replacing the Tauri/WebView app with the egui/fastframe native app. The current signed Tauri release flow remains authoritative until the native app is feature-complete and can install a release itself.

## Current release contract

- `tools/release.ts` builds the Tauri localStorage exporter and one native app/NSIS installer, then signs that same native installer under the legacy and native asset filenames.
- `release/latest.json` keeps separate `windows-x86_64` (legacy Tauri) and `windows-x86_64-native` entries, each with its matching installer signature from its `.sig` sidecar.
- Existing installations trust the Tauri Minisign public key in `src-tauri/tauri.conf.json` and only know this feed and installer behavior.
- Both platform entries in `latest.json` point to the native installer during cutover: existing Tauri clients use `windows-x86_64`, and native clients use `windows-x86_64-native`.
- Keep the private key outside the repository. Do not read it into logs, commit it, or replace the public key as part of the UI migration.

## Native updater contract

Keep the existing `latest.json` and Minisign key for both old and native clients. Legacy Tauri clients use the `windows-x86_64` platform entry; the native updater uses `windows-x86_64-native`. During native cutover both filenames resolve to identical native NSIS bytes, signed separately so each Minisign trusted comment names the matching asset. This lets a 0.6.1 Tauri client install native directly in one update. The native Rust updater verifies exact NSIS bytes with the existing public key, then runs the native installer with `/S /UPDATE /R`.

The native NSIS package installs `clutchboard.exe` under the existing per-user install folder. The old Tauri updater and native updater consume the same native package through their respective feed entries. Do not change the feed or signing key during the UI migration.

## Required cutover

1. **Preserve old-app upgrades.** A release that old ClutchBoard builds can see must still publish a higher-version Tauri-compatible `latest.json`. Its `windows-x86_64` URL may point to the native NSIS installer, signed by the existing Tauri Minisign key. Keep that native package available in later releases while older installs can still skip the migration release.
2. **Export WebView state before removal.** The React app persists recent searches, favorites, language, and preferences in WebView `localStorage`. A user may skip a transitional Tauri release, so the native installer includes the matching Tauri executable and WebView2 loader as a one-shot helper. If the existing WebView2 localStorage directory exists and there is no prior export/import marker, it starts the helper invisibly and waits for the allowlisted JSON export. An exporter failure aborts before the installed app executable is replaced. Do not parse WebView2's LevelDB files directly. Native startup validates supported keys, writes native settings atomically, and records a migration marker. Keep existing archive, game-settings, API-key, and WebView2 directories in place.
3. **Keep one signed update format.** Publish a Tauri-compatible `latest.json` and a Minisign-signed NSIS package containing the native executable. Existing Tauri installs use `tauri-plugin-updater`; the native app verifies the same manifest and signature itself. Every later GitHub latest release must retain a matching NSIS package so old installations that skipped an earlier release are not stranded.
4. **Keep identity and handoff stable.** Install the native app under the existing `clutchboard.exe` name and the existing per-user installation folder so shortcuts, startup registration, and installer hooks continue to work. The current signed NSIS package owns replacement and restart; the native client verifies the exact bytes before launching it with `/S /UPDATE /R`.
5. **Keep package managers and user data safe.** The native Windows package must install per-user into the running install folder and retain `%APPDATA%\ClutchBoard` and `%LOCALAPPDATA%\ClutchBoard`. Verify the existing NSIS replacement and failure behavior with the native executable before cutover; do not claim rollback support unless the installer implements and verifies it.
6. **Keep publisher signing stable.** Use the existing public key and private-key handling in `tools/release.ts`. The native verifier must accept only the same Minisign signature format as the Tauri updater. Never derive, print, or commit private signing material.
7. **Only then switch the app entry point.** After native parity and updater compatibility checks pass, make the native binary the installed/started app. React, Vite, Tauri runtime, WebView assets, and the old `setup` wrapper can be removed only after the dual-format release path is exercised and the user-data migration is verified.

## Release verification checklist

- Legacy 0.6.1 install discovers, verifies, and installs the transition NSIS package from `latest.json`.
- Transition install preserves API key, recent searches/favorites, archive files, game-settings, startup, and overlay preferences.
- Direct update from an older Tauri install that skipped the exporter transition still imports localStorage state before WebView removal.
- Native install verifies the signed `latest.json` NSIS artifact before launching it.
- Native update restarts into the expected version and leaves user data intact.
- An older Tauri install that skips the first native release can still update from a later dual-format release.
- No release tool prints or copies private signing material into `release/` or the repository.

## Current status

The native app is an experimental separate crate. The native NSIS source installs under the existing per-user ClutchBoard path and leaves app data intact. It embeds the legacy Tauri executable as a temporary exporter and runs it only when WebView2 localStorage exists without a prior JSON snapshot; export failure stops replacement. `native-app/assets` contains the copied Tauri app icon set and branded NSIS header/sidebar images; native main/overlay/tray windows and installer use them. `tools/release.ts` builds the exporter and native installer, signs the same native bytes for both updater platform entries, and runs `verify-updater-signatures` against both exact packages and the generated manifest. Local v0.6.2 signatures verified. The native client has always-on-top My Account, Live Match, Friends/DM, and Career panels; Ctrl+Shift+F7/F8/F9 toggle the first three and Ctrl+Shift+F10 toggles persisted click-through. Cloud settings include primary/ADS/sniper crosshair controls with live preview, plus structured keybind edits and agent profile create/remove. Installing an update and migrating a real legacy profile still need validation before publication.
