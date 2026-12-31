//! One running copy per user (per data folder): a second launch shows the first one's window.

use crate::dirs::Dirs;
use fastframe_instance::{Claim, Guard, Slot};

const NAME: &str = "clutchboard";

/// Result of [`claim`].
#[derive(Debug)]
pub enum Instance {
    /// This is the running copy. Keep the guard until exit.
    First(Guard),
    /// Another copy runs (and was told to show itself): exit now.
    Exit,
}

/// `on_show` runs on the instance thread when a later launch asks for the window: queue it and
/// wake the UI (then restore and focus, see [`crate::overlay::focus_window`]).
/// An `--autostart` launch next to a running copy changes nothing.
pub fn claim(dirs: &Dirs, at_login: bool, on_show: impl Fn() + Send + 'static) -> Instance {
    let slot = Slot::at(dirs.local.join("instance"), NAME);
    let request = if at_login { "ping" } else { "show" };
    if !at_login {
        // This process was started by the user, so it may hand over the right to take focus.
        crate::overlay::allow_foreground();
    }
    let claim = slot.claim(request, move |request| match request {
        "show" => {
            on_show();
            Some("ok".into())
        }
        "ping" => Some("ok".into()),
        _ => None,
    });
    match claim {
        Claim::First(guard) => Instance::First(guard),
        _ => Instance::Exit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn second_launch_hands_over() {
        let home = tempfile::tempdir().unwrap();
        let dirs = Dirs::under(home.path());
        let (tx, rx) = mpsc::channel();
        let first = claim(&dirs, false, move || tx.send(()).unwrap());
        assert!(matches!(first, Instance::First(_)));
        assert!(matches!(claim(&dirs, true, || {}), Instance::Exit));
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "autostart stays quiet");
        assert!(matches!(claim(&dirs, false, || {}), Instance::Exit));
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
    }
}
