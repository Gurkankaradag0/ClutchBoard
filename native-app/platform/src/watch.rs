//! What the panels do when the local game session changes.
//! Pure logic: the caller polls the Riot client, feeds the answer in and runs the actions.

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Signed out or another account: close every `chat-*` window.
    CloseChats,
    /// Signed in, out or switched: panels refresh right away.
    SessionChanged,
    /// Agent select: show the live match panel.
    ShowLive,
    /// The match started: hide the live and friends panels.
    HidePanels,
}

#[derive(Debug, Default)]
pub struct GameWatch {
    state: String,
    me: Option<String>,
    misses: u32,
}

impl GameWatch {
    /// `session`: `(puuid, sessionLoopState)` from the client, `None` when signed out or closed.
    /// `windowed(puuid)`: the account's game is not in exclusive fullscreen (asked only in agent
    /// select, since a window popping up there minimizes the game).
    /// Returns the actions and when to poll again.
    pub fn poll(&mut self, session: Option<(String, Option<String>)>, windowed: impl FnOnce(&str) -> bool) -> (Vec<Action>, Duration) {
        let wait = Duration::from_secs(if session.is_some() { 2 } else { 5 });
        let (me, state) = match session {
            Some((me, state)) => (Some(me), state.unwrap_or_default()),
            None => (None, String::new()),
        };
        // Signed out only after two misses in a row, so one slow reply doesn't close chats.
        self.misses = if me.is_none() { self.misses.saturating_add(1) } else { 0 };
        let mut actions = Vec::new();
        let switched = me.is_some() && self.me.is_some() && me != self.me;
        if switched || (self.misses == 2 && self.me.is_some()) {
            actions.push(Action::CloseChats);
        }
        // A single miss changes nothing: neither the account nor the game phase.
        if me.is_none() && self.misses < 2 {
            return (actions, wait);
        }
        if me != self.me {
            actions.push(Action::SessionChanged);
        }
        self.me = me;
        if state != self.state {
            match state.as_str() {
                "PREGAME" if self.me.as_deref().is_some_and(windowed) => actions.push(Action::ShowLive),
                "INGAME" => actions.push(Action::HidePanels),
                _ => {}
            }
            self.state = state;
        }
        (actions, wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn step(watch: &mut GameWatch, who: Option<(&str, &str)>, windowed: bool) -> Vec<Action> {
        let session = who.map(|(me, state)| (me.to_string(), Some(state.to_string())));
        watch.poll(session, |_| windowed).0
    }

    #[test]
    fn phases_act_only_on_change() {
        let mut w = GameWatch::default();
        assert_eq!(step(&mut w, Some(("a", "MENUS")), true), [SessionChanged]);
        assert_eq!(step(&mut w, Some(("a", "PREGAME")), true), [ShowLive]);
        assert!(step(&mut w, Some(("a", "PREGAME")), true).is_empty());
        assert_eq!(step(&mut w, Some(("a", "INGAME")), true), [HidePanels]);
        assert!(step(&mut w, Some(("a", "INGAME")), true).is_empty());
    }

    #[test]
    fn fullscreen_keeps_the_panel_closed() {
        let mut w = GameWatch::default();
        assert_eq!(step(&mut w, Some(("a", "PREGAME")), false), [SessionChanged]);
    }

    #[test]
    fn one_miss_is_ignored_two_sign_out() {
        let mut w = GameWatch::default();
        step(&mut w, Some(("a", "INGAME")), true);
        assert!(step(&mut w, None, true).is_empty());
        assert!(step(&mut w, Some(("a", "INGAME")), true).is_empty());
        assert!(step(&mut w, None, true).is_empty());
        assert_eq!(step(&mut w, None, true), [CloseChats, SessionChanged]);
        assert!(step(&mut w, None, true).is_empty());
    }

    #[test]
    fn account_switch_closes_chats() {
        let mut w = GameWatch::default();
        step(&mut w, Some(("a", "MENUS")), true);
        assert_eq!(step(&mut w, Some(("b", "MENUS")), true), [CloseChats, SessionChanged]);
    }
}
