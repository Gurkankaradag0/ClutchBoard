//! The tray icon: left click shows the window, the menu has Open and Quit.
//!
//! The icon is loaded from the exe resource at the taskbar's exact small-icon size, so it stays
//! crisp at every display scale. Create it on the thread that runs the window event loop.

use crate::window::{ICON_RESOURCE, tray_icon_size};
use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

pub struct Tray {
    icon: tray_icon::TrayIcon,
    open: MenuItem,
    quit: MenuItem,
    size: u32,
    events: Arc<Mutex<Vec<TrayEvent>>>,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tray").field("size", &self.size).finish_non_exhaustive()
    }
}

fn load(size: u32) -> Option<Icon> {
    Icon::from_resource(ICON_RESOURCE, Some((size, size))).ok()
}

impl Tray {
    /// Labels come from the app's translations. `wake` is called on every click.
    /// `None` when Windows gives no tray: then do not hide the window on close.
    pub fn spawn(open: &str, quit: &str, wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let events: Arc<Mutex<Vec<TrayEvent>>> = Arc::default();
        let size = tray_icon_size();
        let open_item = MenuItem::with_id("open", open, true, None);
        let quit_item = MenuItem::with_id("quit", quit, true, None);
        let menu = Menu::new();
        menu.append(&open_item).ok()?;
        menu.append(&quit_item).ok()?;
        let icon = TrayIconBuilder::new().with_tooltip("ClutchBoard").with_icon(load(size)?).with_menu(Box::new(menu)).with_menu_on_left_click(false).build().ok()?;

        let wake = Arc::new(wake);
        let push = {
            let events = events.clone();
            move |event| {
                events.lock().unwrap_or_else(|e| e.into_inner()).push(event);
                wake();
            }
        };
        let click = push.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                click(TrayEvent::Show);
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| match event.id().0.as_str() {
            "open" => push(TrayEvent::Show),
            "quit" => push(TrayEvent::Quit),
            _ => {}
        })));
        Some(Self { icon, open: open_item, quit: quit_item, size, events })
    }

    pub fn events(&self) -> Vec<TrayEvent> {
        std::mem::take(&mut *self.events.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// After a language change.
    pub fn set_labels(&self, open: &str, quit: &str) {
        self.open.set_text(open);
        self.quit.set_text(quit);
    }

    /// Side of the loaded icon in pixels.
    pub fn icon_size(&self) -> u32 {
        self.size
    }

    /// Call after a display scale change: loads the matching icon.
    pub fn refresh_icon(&mut self) {
        let size = tray_icon_size();
        if size != self.size
            && let Some(icon) = load(size)
            && self.icon.set_icon(Some(icon)).is_ok()
        {
            self.size = size;
        }
    }
}
