# ClutchBoard app

A native Windows app: Rust, egui/eframe 0.38 and [fastframe](https://github.com/crmne/fastframe). No WebView.

| Path | What |
| --- | --- |
| `src/` | The UI crate `clutchboard` ([guide](src/README.md)) |
| `core/` | `clutchboard-core`: Henrik, match archive, local Riot Client, stats, game settings ([README](core/README.md)) |
| `platform/` | `clutchboard-platform`: single instance, tray, autostart, hotkeys, overlay windows, updater, signing ([README](platform/README.md)) |
| `installer/` | Per-user NSIS installer |
| `assets/` | Fonts, translations, icons, installer artwork |

Commands are run from the repository root (see the root README). Use `bun run dev`, `bun run test` and
`bun run format`. Keep Cargo's working directory inside the repository so `.cargo/config.toml` applies.

Never run a development copy against real data: set `CLUTCHBOARD_HOME` to a scratch folder.
