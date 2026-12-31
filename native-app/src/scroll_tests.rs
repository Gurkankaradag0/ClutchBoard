use super::*;
use egui::{ScrollArea, Sense, TouchPhase};

const DT: f64 = 1.0 / 60.0;

/// A 400x600 window: a page with a button, a horizontal table, a small list and a tall rest.
struct Rig {
    ctx: Context,
    time: f64,
    step: f64,
    page: f32,
    list: f32,
    table: f32,
    clicks: usize,
    middle_seen: bool,
}

const BUTTON: Pos2 = pos2(30.0, 15.0);
const TABLE: Pos2 = pos2(200.0, 80.0);
const LIST: Pos2 = pos2(200.0, 330.0);
const BODY: Pos2 = pos2(200.0, 450.0);

fn rig(amounts: fn() -> (u32, u32)) -> Rig {
    let ctx = Context::default();
    ctx.options_mut(|o| o.input_options.line_scroll_speed = NOTCH);
    ctx.add_plugin(Scrolling { states: HashMap::new(), amounts });
    let mut rig = Rig { ctx, time: 0.0, step: DT, page: 0.0, list: 0.0, table: 0.0, clicks: 0, middle_seen: false };
    rig.run(3, vec![]);
    rig
}

fn windows() -> Rig {
    rig(|| (3, 3))
}

impl Rig {
    fn frame(&mut self, events: Vec<Event>) {
        self.time += self.step;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0))), time: Some(self.time), predicted_dt: self.step as f32, events, ..Default::default() };
        let (mut page, mut list, mut table, mut clicked, mut middle) = (0.0, 0.0, 0.0, false, false);
        let output = self.ctx.run_ui(input, |ui| {
            middle |= ui.input(|i| i.pointer.button_down(PointerButton::Middle));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let out = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                clicked |= ui.add_sized([60.0, 30.0], egui::Button::new("x")).clicked();
                let out = ScrollArea::horizontal().id_salt("table").show(ui, |ui| ui.allocate_exact_size(vec2(2000.0, 100.0), Sense::hover())).tracked(ui);
                table = out.state.clamped_offset().x;
                // Far enough that a notch over the table does not bring the list under the pointer.
                ui.add_space(120.0);
                let out = ScrollArea::vertical().id_salt("list").max_height(150.0).show(ui, |ui| ui.allocate_exact_size(vec2(300.0, 400.0), Sense::hover())).tracked(ui);
                list = out.state.clamped_offset().y;
                ui.allocate_exact_size(vec2(300.0, 8000.0), Sense::hover());
            });
            page = out.tracked(ui).state.clamped_offset().y;
        });
        output.drop_without_applying_deltas();
        (self.page, self.list, self.table) = (page, list, table);
        self.clicks += usize::from(clicked);
        self.middle_seen |= middle;
    }

    /// `events` in one frame, then quiet ones up to `frames`.
    fn run(&mut self, frames: usize, events: Vec<Event>) {
        self.frame(events);
        for _ in 1..frames {
            self.frame(vec![]);
        }
    }

    fn settle(&mut self, events: Vec<Event>) {
        self.run(40, events);
    }

    fn seconds(&mut self, seconds: f64) {
        let frames = (seconds / self.step).round() as usize;
        for _ in 0..frames {
            self.frame(vec![]);
        }
    }

    /// Press and release inside the dead zone: the click style.
    fn autoscroll(&mut self, at: Pos2) {
        self.run(2, vec![to(at)]);
        self.run(2, vec![button(at, PointerButton::Middle, true)]);
        self.run(2, vec![button(at, PointerButton::Middle, false)]);
    }
}

fn to(at: Pos2) -> Event {
    Event::PointerMoved(at)
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE }
}

fn wheel(unit: MouseWheelUnit, x: f32, y: f32) -> Event {
    Event::MouseWheel { unit, delta: vec2(x, y), source: egui::MouseWheelSource::Wheel, phase: TouchPhase::Move, modifiers: egui::Modifiers::NONE }
}

fn notch() -> Event {
    wheel(MouseWheelUnit::Line, 0.0, -1.0)
}

#[test]
fn a_notch_scrolls_what_windows_says() {
    for (amounts, expected) in [((|| (3, 3)) as fn() -> (u32, u32), 100.0), (|| (1, 3), 100.0 / 3.0), (|| (6, 3), 200.0), (|| (0, 3), 0.0), (|| (WHEEL_PAGE, 3), 600.0)] {
        let mut r = rig(amounts);
        r.run(2, vec![to(BODY)]);
        r.settle(vec![notch()]);
        assert!((r.page - expected).abs() <= 1.0, "{:?}: {} != {expected}", amounts(), r.page);
    }
}

#[test]
fn pixel_deltas_are_not_scaled() {
    let mut r = rig(|| (9, 9));
    r.run(2, vec![to(BODY)]);
    r.settle(vec![wheel(MouseWheelUnit::Point, 0.0, -40.0)]);
    assert!((r.page - 40.0).abs() <= 1.0, "{}", r.page);
}

#[test]
fn smoothing_is_short_and_loses_nothing() {
    let mut r = windows();
    r.run(2, vec![to(BODY)]);
    r.frame(vec![notch()]);
    let mut frames = 1;
    while r.page < 90.0 {
        r.frame(vec![]);
        frames += 1;
    }
    let ms = frames as f64 * DT * 1000.0;
    assert!((80.0..=150.0).contains(&ms), "90% of a notch after {ms} ms");
    r.settle(vec![]);
    // Five notches, 33 ms apart, before the first has finished.
    for _ in 0..5 {
        r.run(2, vec![notch()]);
    }
    r.settle(vec![]);
    assert!((r.page - 600.0).abs() <= 1.0, "{}", r.page);
}

#[test]
fn tables_pass_the_wheel_and_lists_hand_it_on() {
    let mut r = windows();
    r.run(2, vec![to(TABLE)]);
    r.settle(vec![notch()]);
    assert!(r.page > 99.0 && r.table == 0.0, "page {} table {}", r.page, r.table);

    let mut r = windows();
    r.run(2, vec![to(LIST)]);
    r.settle(vec![notch()]);
    assert!(r.list > 99.0 && r.page == 0.0, "list {} page {}", r.list, r.page);
    for _ in 0..2 {
        r.settle(vec![notch()]);
    }
    assert!((r.list - 250.0).abs() <= 1.0, "{}", r.list);
    r.settle(vec![notch()]);
    assert!(r.page > 99.0, "the page takes over at the list's end: {}", r.page);
}

#[test]
fn middle_click_scrolls_until_the_next_click_which_does_nothing_else() {
    let mut r = windows();
    r.autoscroll(BODY);
    r.seconds(0.5);
    assert_eq!(r.page, 0.0, "nothing inside the dead zone");
    r.run(1, vec![to(BODY + vec2(0.0, 10.0))]);
    r.seconds(0.5);
    assert_eq!(r.page, 0.0, "10 pt is still inside");

    r.run(1, vec![to(BODY + vec2(0.0, 115.0))]);
    r.seconds(1.0);
    let down = r.page;
    assert!((down - speed(115.0)).abs() < 40.0, "{down} vs {}", speed(115.0));
    r.run(1, vec![to(BODY - vec2(0.0, 65.0))]);
    r.seconds(0.25);
    assert!(r.page < down, "moving above the origin scrolls back up");

    // A click on the button ends it without pressing it.
    r.run(2, vec![to(BUTTON), button(BUTTON, PointerButton::Primary, true)]);
    r.run(2, vec![button(BUTTON, PointerButton::Primary, false)]);
    let at = r.page;
    r.seconds(0.5);
    assert_eq!((r.clicks, r.page), (0, at));
    assert!(!r.middle_seen, "the middle button never reaches the widgets");
}

#[test]
fn esc_wheel_focus_and_a_second_middle_click_end_it() {
    let far = BODY + vec2(0.0, 115.0);
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    for end in [vec![esc], vec![notch()], vec![Event::WindowFocused(false)], vec![button(far, PointerButton::Middle, true), button(far, PointerButton::Middle, false)]] {
        let mut r = windows();
        r.autoscroll(BODY);
        r.run(5, vec![to(far)]);
        assert!(r.page > 0.0);
        r.settle(end.clone());
        let at = r.page;
        r.seconds(0.5);
        assert_eq!(r.page, at, "{end:?}");
    }
}

#[test]
fn holding_the_button_scrolls_only_while_held() {
    let mut r = windows();
    let far = BODY + vec2(0.0, 115.0);
    r.run(2, vec![to(BODY), button(BODY, PointerButton::Middle, true)]);
    r.run(1, vec![to(far)]);
    r.seconds(0.5);
    assert!(r.page > 100.0, "{}", r.page);
    r.run(2, vec![button(far, PointerButton::Middle, false)]);
    let at = r.page;
    r.seconds(0.5);
    assert_eq!(r.page, at);
}

#[test]
fn it_picks_the_area_under_the_pointer_and_falls_back_to_the_page() {
    let mut r = windows();
    r.autoscroll(LIST);
    r.run(1, vec![to(LIST + vec2(0.0, 55.0))]);
    r.seconds(0.2);
    assert!(r.list > 0.0 && r.page == 0.0, "list {} page {}", r.list, r.page);
    r.seconds(2.0);
    assert!(r.page > 0.0, "and hands on at its end");

    // The table only goes sideways: left and right are its, up and down the page's.
    let mut r = windows();
    r.autoscroll(TABLE);
    r.run(1, vec![to(TABLE + vec2(100.0, 0.0))]);
    r.seconds(0.3);
    assert!(r.table > 0.0 && r.page == 0.0, "table {} page {}", r.table, r.page);
}

#[test]
fn speed_does_not_depend_on_the_frame_rate() {
    let after_a_second = |step: f64| {
        let mut r = windows();
        r.step = step;
        r.autoscroll(BODY);
        r.run(1, vec![to(BODY + vec2(0.0, 115.0))]);
        r.seconds(1.0);
        r.page
    };
    let (slow, fast) = (after_a_second(1.0 / 30.0), after_a_second(1.0 / 144.0));
    assert!((slow - fast).abs() < slow * 0.06, "{slow} vs {fast}");
}

#[test]
fn a_key_capture_keeps_the_middle_button() {
    let mut state = State::default();
    let press = vec![button(BODY, PointerButton::Middle, true)];
    assert_eq!(state.filter(press.clone(), true, true), press);
    assert!(state.auto.is_none());
}

#[test]
fn an_unfocused_panel_stops_when_the_pointer_leaves() {
    let mut state = State::default();
    state.filter(vec![button(BODY, PointerButton::Middle, true)], false, false);
    state.filter(vec![button(BODY, PointerButton::Middle, false)], false, false);
    assert!(state.auto.is_some());
    state.filter(vec![Event::PointerGone], false, false);
    assert!(state.auto.is_none());
}

#[test]
fn a_dialog_covers_the_page_and_scrolls_its_own_list() {
    let ctx = Context::default();
    ctx.add_plugin(Scrolling { states: HashMap::new(), amounts: || (3, 3) });
    let (mut time, mut page, mut list, mut inside) = (0.0, 0.0, 0.0, Pos2::ZERO);
    let mut frame = |events: Vec<Event>| {
        time += DT;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0))), time: Some(time), events, ..Default::default() };
        let output = ctx.run_ui(input, |ui| {
            let out = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.allocate_exact_size(vec2(300.0, 8000.0), Sense::hover())).tracked(ui);
            page = out.state.clamped_offset().y;
            egui::Modal::new(Id::unique("dialog")).show(ui.ctx(), |ui| {
                let out = ScrollArea::vertical().max_height(150.0).show(ui, |ui| ui.allocate_exact_size(vec2(200.0, 4000.0), Sense::hover())).tracked(ui);
                list = out.state.clamped_offset().y;
                inside = out.inner_rect.center();
            });
        });
        output.drop_without_applying_deltas();
        (page, list, inside)
    };
    let mut run = |events: Vec<Event>| {
        let mut last = frame(events);
        for _ in 0..20 {
            last = frame(vec![]);
        }
        last
    };
    let (.., inside) = run(vec![]);
    let click = |at: Pos2| vec![to(at), button(at, PointerButton::Middle, true), button(at, PointerButton::Middle, false)];
    // On the backdrop nothing starts.
    let backdrop = pos2(10.0, 10.0);
    run(click(backdrop));
    let (page, list, _) = run(vec![to(backdrop + vec2(0.0, 200.0))]);
    assert_eq!((page, list), (0.0, 0.0));
    run(click(inside));
    let (page, list, _) = run(vec![to(inside + vec2(0.0, 100.0))]);
    assert!(list > 0.0 && page == 0.0, "list {list} page {page}");
}
