//! Waiting until the page has reacted, instead of sleeping.

use super::{
    Tab,
    network::LONG,
    state::{Activity, Purpose},
};
use crate::{
    error::{ChromeError, Result},
    page,
};
use std::time::Duration;
use tokio::time::{Instant, sleep, sleep_until, timeout};

const NAVIGATION: Duration = Duration::from_secs(15);
/// How long a page that keeps changing is waited for.
const RESTLESS: Duration = Duration::from_millis(2_500);
/// The same while a request is running.
const LOADING: Duration = Duration::from_secs(6);
/// What the page's own handlers get after a text field was filled.
const FILLED: Duration = Duration::from_millis(25);

impl Purpose {
    /// The time that the page gets to start something.
    fn grace(self) -> Duration {
        Duration::from_millis(if self == Self::Act { 60 } else { 150 })
    }
}

impl Tab {
    pub(super) fn acted(&self) {
        self.update(|state| state.activity.acted(None));
    }

    /// After an action, wait for the navigation and the requests that it started, and for a
    /// page that does not change any more. What was quiet enough for another action can still
    /// be too early to read.
    pub(super) async fn settle(&self, purpose: Purpose) {
        let Activity { count, last, settled_for, busy_since, .. } = self.read(|state| state.activity.clone());
        if settled_for >= Some(purpose) {
            return;
        }
        if let Some(last) = last {
            sleep_until(last + purpose.grace()).await;
        }
        let _ = timeout(NAVIGATION, self.until(|state| !state.is_navigating || state.dialog.is_some())).await;
        self.update(|state| state.is_navigating = false);
        self.quiet(purpose, busy_since).await;
        self.update(|state| {
            if state.activity.count == count {
                (state.activity.settled_for, state.activity.has_waited) = (Some(purpose), true);
            }
        });
    }

    /// Wait until no request runs and the number of changes is the same three times.
    async fn quiet(&self, purpose: Purpose, since: Option<Instant>) {
        let started = Instant::now();
        let (mut last, mut same) = (None, 0);
        while self.read(|state| state.dialog.is_none()) {
            let (is_busy, asked_nothing) = self.read(|state| (state.network.is_busy(since, LONG), state.network.changed < since));
            if started.elapsed() >= if is_busy { LOADING } else { RESTLESS } {
                break;
            }
            let Ok(count @ 0..) = self.evaluate::<i64>(page::MUTATION_COUNT).await else { break };
            same = if last == Some(count) && !is_busy { same + 1 } else { 0 };
            if same == 2 {
                break;
            }
            last = Some(count);
            let is_simple = purpose == Purpose::Act && asked_nothing;
            sleep(Duration::from_millis(if is_simple { 40 } else { 120 })).await;
        }
    }

    /// Whether the last action only filled a text field, and the page asked the network for
    /// nothing because of it. Then the next action need not wait at all.
    pub(super) async fn has_only_filled(&self) -> bool {
        let Activity { filled: Some(filled), settled_for: None, last: Some(last), .. } = self.read(|state| state.activity.clone()) else {
            return false;
        };
        sleep_until(last + FILLED).await;
        self.read(|state| !state.is_navigating && state.dialog.is_none() && state.network.changed < Some(filled))
    }

    /// Repeat a check until it gives a value. An error counts as "not yet": the page is
    /// navigating, or the element is not there.
    // An `AsyncFn` would do, but the compiler cannot see yet that its future can go to another
    // thread (https://github.com/rust-lang/rust/issues/110338).
    pub(super) async fn poll<T, F: Future<Output = Result<Option<T>>>>(
        &self,
        check: impl Fn() -> F,
        limit: Duration,
        interval: Duration,
        what: impl Fn() -> String,
    ) -> Result<T> {
        let deadline = Instant::now() + limit;
        let slowest = interval.max(Duration::from_millis(500));
        let mut pause = interval;
        loop {
            self.hold_dialogs().await;
            let problem = match check().await {
                Ok(Some(value)) => return Ok(value),
                Ok(None) => None,
                Err(error) => Some(error.to_string()),
            };
            if Instant::now() >= deadline {
                return Err(ChromeError::NotInTime { what: what(), limit, problem });
            }
            sleep_until(deadline.min(Instant::now() + pause)).await;
            pause = pause.mul_f64(1.5).min(slowest);
        }
    }
}
