//! Update state shared by the splash, the settings page and the background check.

use crate::services::{Command, Mailbox, lock};
use clutchboard_platform::updater::{self, Release};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(30 * 60);
/// Limit of a check nobody is waiting at a splash for.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Latest,
    Available,
    /// Fraction 0..1, when the size is known.
    Downloading(Option<f32>),
    Error(String),
}

impl Status {
    fn busy(&self) -> bool {
        matches!(self, Status::Checking | Status::Downloading(_))
    }
}

#[derive(Default)]
pub struct Updates {
    state: Mutex<(Status, Option<Release>)>,
}

/// Leaves `Checking` behind if the check is dropped before it finished.
struct Checking<'a>(&'a Updates);

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        if state.0 == Status::Checking {
            state.0 = if state.1.is_some() { Status::Available } else { Status::Idle };
        }
    }
}

impl Updates {
    pub fn status(&self) -> Status {
        lock(&self.state).0.clone()
    }

    /// The newer version found by the last check.
    pub fn version(&self) -> Option<String> {
        lock(&self.state).1.as_ref().map(|r| r.version.clone())
    }

    fn set(&self, status: Status, mail: &Mailbox) {
        lock(&self.state).0 = status;
        mail.wake();
    }

    /// Moves to `next` unless a check or download runs (one atomic step). Returns the release
    /// found so far.
    fn begin(&self, next: Status, needs_release: bool) -> Option<Option<Release>> {
        let mut state = lock(&self.state);
        if state.0.busy() || (needs_release && state.1.is_none()) {
            return None;
        }
        state.0 = next;
        Some(state.1.clone())
    }

    /// True when a newer version is there.
    pub async fn check(&self, mail: &Mailbox, limit: Duration) -> bool {
        self.check_with(mail, limit, updater::check(CURRENT)).await
    }

    async fn check_with(&self, mail: &Mailbox, limit: Duration, fetch: impl Future<Output = Result<Option<Release>, String>>) -> bool {
        if self.begin(Status::Checking, false).is_none() {
            return false;
        }
        let _reset = Checking(self);
        mail.wake();
        let result = tokio::time::timeout(limit, fetch).await.unwrap_or_else(|_| Err("update check timed out".into()));
        let available = {
            let mut state = lock(&self.state);
            match result {
                Ok(release) => {
                    state.0 = if release.is_some() { Status::Available } else { Status::Latest };
                    state.1 = release;
                }
                // What an earlier check found stays installable.
                Err(error) => {
                    log::warn!("{error}");
                    state.0 = Status::Error(error);
                }
            }
            state.0 == Status::Available
        };
        mail.wake();
        available
    }

    /// Downloads, verifies and starts the installer, then asks the app to exit.
    pub async fn install(self: Arc<Self>, dir: PathBuf, mail: Arc<Mailbox>) {
        let Some(Some(release)) = self.begin(Status::Downloading(None), true) else { return };
        mail.wake();
        let mut shown = 0;
        let result = updater::download(&release, &dir, |received, total| {
            let fraction = total.filter(|t| *t > 0).map(|t| (received as f64 / t as f64).min(1.0) as f32);
            let percent = fraction.map_or(0, |f| (f * 100.0) as i32);
            if percent != shown {
                shown = percent;
                self.set(Status::Downloading(fraction), &mail);
            }
        })
        .await;
        match result.and_then(updater::Installer::launch) {
            Ok(()) => mail.send(Command::Quit),
            Err(error) => {
                log::warn!("{error}");
                self.set(Status::Error(error), &mail);
            }
        }
    }

    /// The periodic check, also while the window is in the tray.
    pub async fn watch(self: Arc<Self>, mail: Arc<Mailbox>) {
        loop {
            tokio::time::sleep(EVERY).await;
            self.check(&mail, CHECK_TIMEOUT).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap()
    }

    #[test]
    fn a_timed_out_or_dropped_check_does_not_stay_checking() {
        runtime().block_on(async {
            let (updates, mail) = (Updates::default(), Mailbox::default());
            let never = std::future::pending::<Result<Option<Release>, String>>;
            assert!(!updates.check_with(&mail, Duration::from_millis(10), never()).await);
            assert!(matches!(updates.status(), Status::Error(_)));

            let dropped = tokio::time::timeout(Duration::from_millis(10), updates.check_with(&mail, Duration::from_secs(60), never())).await;
            assert!(dropped.is_err());
            assert_eq!(updates.status(), Status::Idle);
            assert!(!updates.check_with(&mail, Duration::from_secs(1), async { Ok(None) }).await);
            assert_eq!(updates.status(), Status::Latest);
        });
    }

    #[test]
    fn only_one_check_or_install_at_a_time() {
        let updates = Updates::default();
        assert!(updates.begin(Status::Checking, false).is_some());
        assert!(updates.begin(Status::Checking, false).is_none());
        assert!(updates.begin(Status::Downloading(None), true).is_none());
        drop(Checking(&updates));
        assert!(updates.begin(Status::Downloading(None), true).is_none(), "nothing to install");
    }
}
