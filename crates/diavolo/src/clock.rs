//! The time of a running dialogue.
//!
//! A dialogue does not read the wall clock: its time only advances when the host calls
//! [`Runner::advance_time`](crate::Runner::advance_time), e.g. by each frame's delta. So
//! typing, fast-forward and choice timeouts stop while the host stops advancing it (e.g.
//! while paused), follow the host's time scale, and are deterministic in tests.

use std::time::{Duration, SystemTime};

/// A point in a dialogue's time: how long the dialogue had run (as advanced by the host)
/// when something happened.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(Duration);

impl Timestamp {
    /// The dialogue time since the dialogue started.
    pub fn since_start(self) -> Duration {
        self.0
    }

    /// The time from `earlier` to `self`, or zero if `earlier` is later.
    pub fn since(self, earlier: Timestamp) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

/// The clock of one dialogue, owned by its [`Data`](crate::Data).
#[derive(Debug)]
pub(crate) struct Clock {
    now: Timestamp,
    /// The wall-clock time the dialogue started at, to show timestamps as dates to JS.
    started_at: SystemTime,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            now: Timestamp::default(),
            started_at: SystemTime::now(),
        }
    }
}

impl Clock {
    pub(crate) fn now(&self) -> Timestamp {
        self.now
    }

    pub(crate) fn advance(&mut self, delta: Duration) {
        self.now.0 = self.now.0.saturating_add(delta);
    }

    /// The wall-clock time of `timestamp`, counting the dialogue time from the start: it
    /// lags behind the real time by however long the dialogue time has been stopped.
    pub(crate) fn to_system_time(&self, timestamp: Timestamp) -> SystemTime {
        self.started_at + timestamp.0
    }
}
