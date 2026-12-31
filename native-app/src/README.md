# UI crate cheat sheet

Build: `export CARGO_TARGET_DIR=E:/clutchboard-build-tmp; cargo build -p clutchboard --features shots`
Shot: `CLUTCHBOARD_HOME=<copy> clutchboard --shot p/Name/TAG --out x.png --lang tr --wait 3000
[--size 1280x820] [--scroll 600] [--click x,y] [--hover x,y] [--type text] [--overlay live]`
Routes: `search p/n/t[/matches|/players[/mate]][?mode=] match/region/id settings me live game-settings gallery`

## Page
`fn ui(&mut self, ui, cx: &mut Cx)` in `pages/*.rs`; the shell scrolls, the page only lays out.
`widgets::page(ui, max_width, pad_x, top, bottom, |ui| …)` = `mx-auto max-w-* px-* pt-* pb-*`.
Item spacing starts at 8; set `ui.spacing_mut().item_spacing` for Tailwind gaps.
`Cx { route, nav, q, services, viewport, ctx }`; `cx.navigate(Route)`, `cx.nav.replace/back`,
`cx.error(ui, err, not_found, retry) -> retry pressed`. Profile tabs live in `pages/profile/`.
A new page variant goes in `pages/mod.rs` (`new`, `accepts`, `ui`).

## Data (`query.rs`)
`cx.q.get(key, Options::stale(d).every(d).enabled(b).on_focus(), move || async move { … })`
-> `Query { data: Option<Arc<T>>, error: Option<Arc<E>>, fetching, version }`, `is_pending()`.
`Options::forever()`, `q.pages(key, opts, |i| fut)`, `q.fetch_next(key)`, `q.peek/set`,
`q.invalidate(prefix)`, `q.remove(prefix)`. Clone what the future needs from `cx.services`
(`core: Arc<Core>`, `runtime`, `http`, `dirs`). Never do IO in `ui`.

## Text, colour, pictures, icons
`text::txt(s)` (Barlow 14/20) / `heading(s)` (Chakra bold): `.xs() .sm() .base() .lg() .xl() .xl2()
.xl3() .xl4() .px(n) .medium() .semibold() .bold() .display() .color(c) .muted() .tracking(em)
.uppercase() .wrap() .truncate()`; `ui.add(t)`, `t.paint(ui, pos, align)`, `t.galley(ui, w)`,
`rich(&[a, b], width)`. Never `.uppercase()` a player's name.
`theme::{BACKGROUND, CARD, BORDER, PRIMARY, MUTED_FOREGROUND, WIN, LOSS, GOLD, PARTY, …}`,
`alpha(c, a)`, `over(bottom, top)`, `parse_hex`, `RADIUS*`.
`images::img(url).size([w,h]) | .square(n)` `.rounding(r) .contain() .opacity(o) .grayscale(true)`
`.position(..) .tint(c) .bare()` then `.ui(ui)` or `.paint_at(ui, rect)`. URLs: `core::assets::img`.
`icons::Icon::X.show(ui, size, color)`, `.paint(ui, center, size, color)`, `.paint_spinning`,
`.plain(size)` for `Button::icon`.

## i18n
`i18n::t("a.b")`, `t_args("a.b", &[("n", &n)])` ({{n}}, `count` picks _one/_other), `has`,
`upper/lower/capitalize`, `fmt, fmt_int, fmt_bytes, time_ago, day_label, clock, full_date`,
`label(&core Label)`, `queue_label(id, name)`. New keys go in `assets/i18n/{tr,en}.json`.

## Widgets (`widgets::*`)
`button::{primary, secondary, outline, ghost, destructive, link}(label)` -> fastframe `Button`
(`.small() .xsmall() .large() .icon(..) .full_width()`); `button::icon(ui, Variant, Icon, tip, size)`.
`card(ui, pad, ..)`, `card::frame(pad)`, `Panel::new(title).aside(..).padding(p).show(ui, ..)`,
`stat_big`, `stat_small`, `segmented(ui, &mut i, labels)`, `underline_tabs(ui, rect, labels, i)`,
`select(ui, id, &mut value, &[(v, label)], w, h)`, `TextField::new(id, &mut s).hint().icon().password()`,
`checkbox(ui, &mut on, label, hint)`, `badge`, `skeleton`, `skeleton_at`, `spinner`,
`tooltip(ui, &response, text, Side)`, `empty`, `error_state`, `dialog(ctx, id, &mut open, w, title,
desc, body)`, `toast::{success, error, info, sticky}(ctx, ..)`, `virtual_rows(ui, n, height, row)`,
`cells(rect, &[Col::fill(), Col::num(80.0)])` + `cell_text`, `riot_id`, `tiers(cx)`,
`tier_name(cx, tier, fallback)`, `rank_icon`, `rank_badge`, `RiotSearch`.

## Main process
`main.rs` claims the single instance, `app.rs` owns the window, tray and hotkeys, `services.rs` is
the shared state. Other threads and windows talk to the main loop with `services.send(Command)`.
Overlays: one deferred viewport per panel (`overlays/mod.rs`).
