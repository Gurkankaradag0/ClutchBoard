//! Mouse scrolling as Chromium on Windows does it, for every viewport: the wheel follows the system
//! settings (100 pt per notch at the default of 3 lines) and the middle button autoscrolls.
//! One egui plugin, so pages, dialogs, dropdowns and panels need nothing but [`Tracked`].

use crate::theme::{CARD, FOREGROUND};
use crate::widgets::keybinds_editor::capturing;
use clutchboard_platform::window::{WHEEL_PAGE, wheel_scroll_amounts};
use egui::scroll_area::ScrollAreaOutput;
use egui::{Context, CursorIcon, Event, Id, Key, LayerId, MouseWheelUnit, Order, PointerButton, Pos2, RawInput, Rect, Shape, Stroke, Ui, Vec2, Vec2b, ViewportId, pos2, vec2};
use std::collections::HashMap;

/// Points per notch at the Windows default of 3 lines (and 3 characters).
const NOTCH: f32 = 100.0;
/// No autoscroll this close to the origin; a release inside it keeps the click style going.
const DEAD_ZONE: f32 = 15.0;

/// Autoscroll speed (points per second) for a pointer `offset` from the origin on one axis.
fn speed(offset: f32) -> f32 {
    let beyond = (offset.abs() - DEAD_ZONE).max(0.0);
    (8.0 * beyond + 0.04 * beyond * beyond).copysign(offset)
}

/// A scroll area with something to scroll, as drawn in the last pass.
#[derive(Clone, Copy)]
struct Area {
    layer: LayerId,
    rect: Rect,
    room: Vec2b,
}

fn areas_id(viewport: ViewportId) -> Id {
    Id::unique(("scroll-areas", viewport))
}

/// Makes a scroll area known to the middle button. Call on the output of `ScrollArea::show`.
pub trait Tracked {
    fn tracked(self, ui: &Ui) -> Self;
}

impl<R> Tracked for ScrollAreaOutput<R> {
    fn tracked(self, ui: &Ui) -> Self {
        let size = self.inner_rect.size();
        let room = Vec2b::new(self.content_size.x > size.x + 0.5, self.content_size.y > size.y + 0.5);
        if room.any() {
            let area = Area { layer: ui.layer_id(), rect: self.inner_rect.intersect(ui.clip_rect()), room };
            let id = areas_id(ui.ctx().viewport_id());
            ui.data_mut(|d| d.get_temp_mut_or_default::<Vec<Area>>(id).push(area));
        }
        self
    }
}

struct Auto {
    origin: Pos2,
    /// The real pointer; egui is kept at `route` meanwhile.
    pointer: Pos2,
    /// Where egui thinks the pointer is, so the scroll goes to the chosen area.
    route: Pos2,
    /// `None` until the next pass has picked an area.
    axes: Option<Vec2b>,
    /// The middle button is still down.
    held: bool,
    /// The pointer left the dead zone while held.
    dragged: bool,
    /// Time of the last scroll step.
    last: Option<f64>,
    /// `route` still has to reach egui.
    reroute: bool,
}

#[derive(Default)]
struct State {
    auto: Option<Auto>,
    /// Buttons whose press ended the autoscroll: their release must not arrive either.
    swallowed: Vec<PointerButton>,
}

pub struct Scrolling {
    states: HashMap<ViewportId, State>,
    /// (lines, characters) per notch of the system.
    amounts: fn() -> (u32, u32),
}

pub fn install(ctx: &Context) {
    ctx.options_mut(|o| o.input_options.line_scroll_speed = NOTCH);
    ctx.add_plugin(Scrolling { states: HashMap::new(), amounts: wheel_scroll_amounts });
}

/// Line deltas come in notches; Windows says how far one goes.
fn scale_wheel(event: &mut Event, (lines, chars): (u32, u32)) {
    let Event::MouseWheel { unit, delta, .. } = event else { return };
    if *unit != MouseWheelUnit::Line {
        return;
    }
    if lines == WHEEL_PAGE && delta.y != 0.0 {
        *unit = MouseWheelUnit::Page;
        return;
    }
    // Horizontal page scrolling keeps the default.
    let factor = |n: u32| if n == WHEEL_PAGE { 1.0 } else { n as f32 / 3.0 };
    *delta = vec2(delta.x * factor(chars), delta.y * factor(lines));
}

impl State {
    fn filter(&mut self, events: Vec<Event>, focused: bool, capturing: bool) -> Vec<Event> {
        let mut out = Vec::with_capacity(events.len() + 1);
        for event in events {
            if let Event::PointerButton { button, pressed: false, .. } = &event
                && let Some(i) = self.swallowed.iter().position(|b| b == button)
            {
                self.swallowed.remove(i);
                continue;
            }
            let Some(auto) = &mut self.auto else {
                match event {
                    Event::PointerButton { pos, button: PointerButton::Middle, pressed: true, .. } if !capturing => {
                        self.auto = Some(Auto { origin: pos, pointer: pos, route: pos, axes: None, held: true, dragged: false, last: None, reroute: false });
                        out.push(Event::PointerMoved(pos));
                    }
                    other => out.push(other),
                }
                continue;
            };
            let mut end = false;
            let mut keep = false;
            match &event {
                Event::PointerMoved(at) => {
                    auto.pointer = *at;
                    auto.dragged |= auto.held && (*at - auto.origin).length() > DEAD_ZONE;
                }
                // Without the focus nothing would ever end it.
                Event::PointerGone => {
                    end = !focused;
                    keep = end;
                }
                Event::PointerButton { pos, button, pressed, .. } => {
                    auto.pointer = *pos;
                    if *pressed {
                        end = true;
                        self.swallowed.push(*button);
                    } else if *button == PointerButton::Middle && auto.held {
                        auto.held = false;
                        end = auto.dragged || (*pos - auto.origin).length() > DEAD_ZONE;
                    } else {
                        keep = true;
                    }
                }
                Event::Key { key: Key::Escape, pressed: true, .. } => end = true,
                Event::MouseWheel { .. } | Event::WindowFocused(false) => {
                    end = true;
                    keep = true;
                }
                _ => keep = true,
            }
            if end {
                out.push(Event::PointerMoved(auto.pointer));
                self.auto = None;
            }
            if keep {
                out.push(event);
            }
        }
        if let Some(auto) = &mut self.auto
            && std::mem::take(&mut auto.reroute)
        {
            out.push(Event::PointerMoved(auto.route));
        }
        out
    }
}

/// The areas under the pointer on its topmost layer, else the page (the largest area) if nothing
/// covers it there.
fn pick(areas: &[Area], top: Option<LayerId>, at: Pos2) -> Option<(Vec2b, Pos2)> {
    let on_top = |a: &&Area| Some(a.layer) == top;
    let under = areas.iter().filter(on_top).filter(|a| a.rect.contains(at)).fold(None, |all: Option<Vec2b>, a| Some(all.map_or(a.room, |r| Vec2b::new(r.x || a.room.x, r.y || a.room.y))));
    if let Some(room) = under {
        return Some((room, at));
    }
    let page = areas.iter().filter(on_top).filter(|a| a.layer.order == Order::Background);
    page.max_by(|a, b| a.rect.area().total_cmp(&b.rect.area())).map(|page| (page.room, page.rect.center()))
}

impl egui::Plugin for Scrolling {
    fn debug_name(&self) -> &'static str {
        "scrolling"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        // Read with the events: cheap, and never stale (panels get no focus event).
        if !capturing() && input.events.iter().any(|e| matches!(e, Event::MouseWheel { unit: MouseWheelUnit::Line, .. })) {
            let amounts = (self.amounts)();
            input.events.iter_mut().for_each(|e| scale_wheel(e, amounts));
        }
        ctx.options_mut(|o| o.input_options.line_scroll_speed = NOTCH);
        self.states.retain(|id, _| input.viewports.contains_key(id));
        let state = self.states.entry(input.viewport_id).or_default();
        let events = std::mem::take(&mut input.events);
        input.events = state.filter(events, input.focused, capturing());
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let viewport = ctx.viewport_id();
        let areas: Vec<Area> = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default(areas_id(viewport))));
        let Some(state) = self.states.get_mut(&viewport) else { return };
        let Some(auto) = &mut state.auto else { return };
        let Some(axes) = auto.axes else {
            match pick(&areas, ctx.layer_id_at(auto.origin), auto.origin) {
                Some((axes, route)) => {
                    auto.axes = Some(axes);
                    auto.reroute = route != auto.origin;
                    auto.route = route;
                    ctx.request_repaint();
                }
                None => state.auto = None,
            }
            return;
        };
        let offset = auto.pointer - auto.origin;
        let velocity = vec2(if axes.x { speed(offset.x) } else { 0.0 }, if axes.y { speed(offset.y) } else { 0.0 });
        if velocity == Vec2::ZERO {
            auto.last = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let dt = auto.last.map_or(1.0 / 60.0, |last| (now - last).min(0.1) as f32);
        auto.last = Some(now);
        // Scrolling down moves the content up.
        ctx.input_mut(|i| i.smooth_scroll_delta -= velocity * dt);
        ctx.request_repaint();
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let Some(Auto { origin, pointer, axes: Some(axes), .. }) = self.states.get(&ctx.viewport_id()).and_then(|s| s.auto.as_ref()) else { return };
        let offset = *pointer - *origin;
        let (x, y) = (if axes.x { speed(offset.x) } else { 0.0 }, if axes.y { speed(offset.y) } else { 0.0 });
        ctx.set_cursor_icon(match (x, y) {
            (0.0, 0.0) => CursorIcon::AllScroll,
            _ if y.abs() >= x.abs() && y > 0.0 => CursorIcon::ResizeSouth,
            _ if y.abs() >= x.abs() => CursorIcon::ResizeNorth,
            _ if x > 0.0 => CursorIcon::ResizeEast,
            _ => CursorIcon::ResizeWest,
        });
        marker(ctx, *origin, *axes);
    }
}

/// The origin: a disc with a dot and an arrow for every direction that can scroll.
fn marker(ctx: &Context, at: Pos2, axes: Vec2b) {
    let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("autoscroll")));
    painter.circle(at, 14.0, CARD, Stroke::new(1.0, FOREGROUND));
    painter.circle_filled(at, 2.0, FOREGROUND);
    let arrow = |dir: Vec2| {
        let tip = at + dir * 11.0;
        let side = pos2(dir.y, dir.x).to_vec2() * 4.0;
        painter.add(Shape::convex_polygon(vec![tip, tip - dir * 4.0 + side, tip - dir * 4.0 - side], FOREGROUND, Stroke::NONE));
    };
    if axes.y {
        arrow(vec2(0.0, -1.0));
        arrow(vec2(0.0, 1.0));
    }
    if axes.x {
        arrow(vec2(-1.0, 0.0));
        arrow(vec2(1.0, 0.0));
    }
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
