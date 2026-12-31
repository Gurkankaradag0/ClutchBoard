# clutchboard-platform

Windows and lifecycle layer. No egui; window handles are `isize` HWNDs.

## Start order (app `main`)

```rust
let dirs = Dirs::from_env();                        // CLUTCHBOARD_HOME => <home>/{Roaming,Local}/ClutchBoard
let at_login = autostart::launched_at_login();
let _guard = match instance::claim(&dirs, at_login, on_show) {
    Instance::First(g) => g,                        // keep until exit
    Instance::Exit => return,                       // the running copy was asked to show itself
};
migration::move_old_folders(&dirs);                 // before anything opens the data folders
match migration::import(&dirs) {                    // Err: log it, retried next start
    Ok(old) => { save(&old.values)?; migration::finish_webview_cleanup(&dirs, &old)?; }
    Err(e) => log(e),
}
let prefs = autostart::Prefs::load(&dirs);
let _ = prefs.sync_run_entry();                     // no-op unless installed
updater::remove_old_downloads(&dirs.updates());
```

## Modules

- `dirs::Dirs { roaming, local, sandboxed }`: `cache()`, `logs()`, `updates()`; `dirs::sandboxed()`.
- `migration`: `values` keys `clutchboard:{lang,recent,seen,chat-seen}`; `lang` is `tr`/`en`,
  the rest are the JSON strings the React stores wrote (`recent` = `{"state":{"entries":[..]},"version":1}`).
  Save only if `values` has the key. Call `finish_webview_cleanup` only after saving (also when empty).
- `autostart`: `Prefs::{autostart, close_to_tray, put_autostart, put_close_to_tray, save, sync_run_entry}`,
  `launched_at_login()`, `installed_exe()`, `start_window(at_login, close_to_tray)` ->
  `Shown | Hidden | Minimized`. Use `Shown`/`Minimized` if the tray is `None`.
- `tray`: `Tray::spawn(open, quit, wake) -> Option<Tray>`, `events() -> Vec<TrayEvent::{Show,Quit}>`,
  `set_labels(open, quit)`, `icon_size()`, `refresh_icon()` (after a scale change). Built on `tray-icon`;
  the icon is the exe resource at the exact tray size. Spawn on the event loop thread.
- `window`: `find_own(title)`, `rect`/`set_rect`, `cursor`, `scale`, `apply_icons` (exe icon at the window's DPI).
- `hotkeys`: `Hotkeys::spawn(on_press(panel_id)) -> Option<_>` (None when sandboxed, unless `CLUTCHBOARD_TEST_HOTKEYS` is set),
  `register(Vec<(id, "ctrl+shift+KeyL")>) -> Vec<refused>`, `parse(text)` for the settings input.
- `overlay` config: `OverlayConfig::load(dirs.roaming.join("overlay.json"))`, `hotkey`, `set_hotkey`
  (then `register(config.bindings())`; if the new key is returned, show "in use"), `bindings`,
  `opacity`, `set_opacity`, `bounds(id, min_physical)`, `set_bounds` (true when changed; outer position, inner size,
  physical px). Setters only change memory: `contents()` is what `write()` puts on disk. `PANELS`, `player_window(id)`.
- `overlay` Win32: `apply_styles(hwnd, focusable)` (panels false, chat true; reapply after winit
  changes styles), `show_no_activate`, `hide`, `is_visible`, `focus_window` (main window on "show"),
  `watch_foreground()` once at start, `release_focus(&[overlay_hwnds])` after send / Esc.
- `watch`: `GameWatch::poll(Option<(puuid, Option<loop_state>)>, |puuid| windowed) ->
  (Vec<Action::{CloseChats,SessionChanged,ShowLive,HidePanels}>, next_delay)`.
  `windowed` = `LastConfirmedFullscreenMode` is 1 or 2.
- `updater`: `check(env!("CARGO_PKG_VERSION")).await -> Option<Release{version, notes}>` (None unless
  installed), `download(&release, &dirs.updates(), |got, total|).await -> Installer`,
  `Installer::launch()` then exit the app at once. `enabled()` for the settings screen.

## The app exe

Needs an icon and version resource (`winresource` in the app's `build.rs`): shortcuts, taskbar and
the uninstall entry use `clutchboard.exe,0`. `release-tool check-exe` fails the release otherwise.

## Release

`bun run release -- "notes"` (tools/release.ts): cargo build (`tools/build.ts`, without local paths in the binaries), `check-exe`, NSIS
(`installer/ClutchBoard.nsi`), sign both installer names, `release/latest.json`, verify.
`release-tool` (feature `release-tools`): `sign <file> <version>`, `verify <dir>`, `check-exe <exe>` (icon and version resource, no VC++ runtime import, no path of the building user).
Key: `TAURI_SIGNING_PRIVATE_KEY`, else `CLUTCHBOARD_SIGNING_KEY` (path), else
`~/.tauri/clutchboard.key`; password `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (default empty).

## Installer test build

```
makensis /DTEST_MODE /DTEST_ROOT=<dir> /DVERSION=9.9.9 /DAPP_EXE=<dummy.exe>
         /DASSETS=<native-app/assets> /DOUT_FILE=<setup.exe> ClutchBoard.nsi
```
Uses `HKCU\Software\ClutchBoardTest` and folders under `<dir>` only.

## Tests

`cargo test -p clutchboard-platform --features release-tools`. Real-data migration on a copy:
`CLUTCHBOARD_TEST_HOME=<copy> cargo test -p clutchboard-platform real_copy -- --ignored --nocapture`.
