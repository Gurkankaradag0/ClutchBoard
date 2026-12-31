# Updates from earlier versions

ClutchBoard up to 0.6.1 was a Tauri app; 0.6.2 was the first native build; 0.7.0 is the native
rewrite without any Tauri code. Installed copies of all of them update from the same GitHub feed, so
the points below must keep holding.

## Feed and signature

- Feed: `https://github.com/Gurkankaradag0/ClutchBoard/releases/latest/download/latest.json`.
- `windows-x86_64` is what Tauri installs read (`ClutchBoard_<version>_x64-setup.exe`);
  `windows-x86_64-native` is what native installs read (`ClutchBoard-Setup.exe`). Both files are the
  same installer, signed separately so each trusted comment names its file. Every release needs both:
  an old installation may skip any number of releases.
- The Minisign key pair never changes (public key in `native-app/platform/src/updater.rs`, private
  key outside the repository). The signature's trusted comment carries the version.
- `tools/release.ts` builds, signs and verifies all of it.

## Installer

`native-app/installer/ClutchBoard.nsi` installs over the existing per-user installation (same folder,
exe name and uninstall key), accepts the flags old updaters pass (`/P`, `/R`, `/UPDATE`), takes over a
"Valo Tracker" installation and removes files left by the Tauri app. App data is left alone.

## Data carried over at first start

`native-app/platform/src/migration.rs` and `services.rs`:

- Folders named after the pre-0.4.1 identifier are moved to `ClutchBoard`.
- Language, recent searches and favorites, known players and read chat state are read from a copy of
  the old WebView2 localStorage, merged with the `native-*.json` files of 0.6.2.
- Only after the new stores are written and read back: `import-backup.json` and the
  `webview-imported` marker are written, then the old WebView folder is deleted. Anything that fails
  leaves the old data in place for the next start.
- The API key, match archive, game settings, startup and overlay files are used where they are.

## Not yet verified

A real update from an installed older version through a published GitHub release.
