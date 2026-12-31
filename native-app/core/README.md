# clutchboard-core

No UI. Async functions need a tokio runtime. **Never call anything here on the UI thread**: the sync
methods read and write files. Nothing repaints or polls by itself; the UI decides when to call.

## Start

```rust
let mut paths = CorePaths::new(&roaming_clutchboard, &local_clutchboard); // clutchboard_platform::dirs
// paths.local_app_data / paths.downloads: override under CLUTCHBOARD_HOME so tests never touch
// the real Valorant folders.
let core = Core::new(paths); // api, riot, archive, game_settings, assets, stores, lobby
```

`Label { key, args, fallback }` = text to translate (`key` in `tr.json` / `en.json`, else `fallback`).

## Henrik (`core.api`, `core.henrik()`)

- `henrik().has_key()`, `key_state()` (`Loaded|Missing|NoKey|Unreadable`), `set_key(&str)`, `clear_cache()`
- `api.account(name, tag, fresh)`, `account_by_puuid`, `mmr(region, puuid, fresh)`,
  `matches(region, puuid, mode, start, fresh)`, `core.match_detail(region, id)`,
  `stored_matches(region, puuid, mode, fresh)`, `mmr_history(region, puuid, fresh)`
- `Err(ApiError)`: `NoKey`, `NotFound`, `RateLimited { retry_after }`, `Http`, `Network`; `.kind()`
- `api::{MODES, mode_key, parse_mode, queue_label, henrik_region, PAGE_SIZE}`

## Match archive (`core.archive`)

- `set_on_change(repaint)`; `state(puuid, mode) -> ArchiveState { matches, version, is_pending, error,
  syncing, found, has_more, loading_more }` (cheap)
- `ensure(region, puuid, mode, rev)` when a profile page shows (load, then sync if stale; `rev += 1`
  = Refresh); `load_more(region, puuid, mode)`
- Lists hold `listmatch::ListMatch` (no kills/rounds; the full match is `Archive::match_file`). Only the
  `KEPT` profiles read last stay in memory: `state.released` + `reload(puuid, mode)` brings one back,
  `release()` drops all
- Recompute statistics only when `version` changes.

## Stats (`stats`, pure)

`match_result`, `match_lines` + `sort_lines`, `party_groups`, `mvps`, `rank_value`, `round_count`, `kd`,
`day_summary`, `aggregate` / `derived` / `group_by` / `seasons` / `act_label` (stored matches, with
`known_outcomes`), `avg_performance`, `weapon_kills`, `teammates` + `mate_stats` + `relation_of`,
`fmt`, `fmt_int(n, lang)`, `signed`, `mmss`. `time::{parse_ms, time_ago, day_key, day_label, clock,
full_date}`; `DayLabel::Today|Yesterday` are the keys `time.today` / `time.yesterday`.

## Recent, seen, chat read state, preferences (`core.stores`)

- `recent()`, `patch(puuid, |e|)`, `toggle_favorite`; add/remove only through `core.remember_player`,
  `remove_player`, `clear_recent(ClearRecent)` (they also delete the dropped archives)
- `core.suggestions(input)`, `stores::parse_riot_id`, `seen_count()`, `clear_seen()`
- `prefs()`, `update_prefs(|p|)` (`lang: None` = follow the system), `chat_seen()`, `mark_seen(cid, ms)`
- `import_local_storage(&HashMap<key, json string>)` for the WebView migration (merges)
- `core.storage_usage() -> { cache, archive, groups: [others, favorites, all] }`

## Local Riot Client (`core.riot`); `Ok(None)` = not running

- `status()`, `client_status()`, `equipped()` (own loadout), `live(None | Some(puuid))`,
  `riot_id(puuid)`, `friend_list()`, `chat_messages(cid)`, `send_message(pid, text)`,
  `chat_session()` (puuid, session loop state)
- Poll intervals: `local::{STATUS_POLL, LIVE_POLL, CLIENT_POLL}`, `chat::{FRIENDS_POLL, MESSAGES_POLL}`
- `LiveMatch`: `players()`, `teams()`, `my_team()`, `name_of`, `is_hidden`; `local::match_loadouts`,
  `FEATURED_WEAPONS`
- `core.lobby.refresh(&core.api, Some(&core.riot), &live, &repaint)` (while the page/panel is shown),
  `view(&live) -> { names: puuid -> Reveal, parties: puuid -> LobbyParty, loading }`, `reveal(..)` retry
- `chat::{friend_groups(friends, unread), unread_counts(messages, me, &stores.chat_seen())}`

## Game settings (`core.game_settings`)

- `accounts()`, `client()`, `account_view(&acc)`, `state()`, `with_pending_keys`, `catalog()`,
  `action_catalog()`, `backups(puuid)`, `capture_cloud()`, `root.window_mode(puuid)`
- `apply_to(acc, client, data, cats, label, fallback)`, `add_profile`, `edit_crosshairs(ops)`,
  `edit_keybinds(ops)`, `edit_settings(patch, gus)`, `restore_backup`, `local_write`, `delete_account`
- Presets: `Preset::new`, `save_preset`, `delete_preset`, `set_default`, `set_auto_enabled`,
  `set_auto_categories`, `set_excluded`, `remove_pending`, `export` (Downloads), `import(text)`
- Watcher: every `WATCH_EVERY` while `GameSettings::watcher_active(&state)`:
  `watch(client().await?.as_ref(), fallback) -> Vec<WatchEvent>` (toasts)
- Names: `names::{known_names, unnamed}`, `forget_orphan_names`, `lookup_names(api, todo, cancel, progress)`
- Pure: `pick`, `merge_settings`, `present_categories`, `category_of`, `humanize`, `read_profiles`,
  `current_profile`, `profile_match`, `action_rows`, `agent_profiles`, `ue_key(code)`, `ini::*`
- `crosshair::{decode, encode, same, default_profile, preset_colors, layer_color, to_css, from_css,
  is_preset}`

## Content (`core.assets`)

`tiers(lang)`, `agents(lang)`, `title(id, lang)`, `skins(lang) -> SkinIndex { by_id, weapons, order,
resolve() }`; URLs in `assets::img`; `tier_color`, `category_rank`, `BUY_MENU`. Image bytes are the
UI's job.
