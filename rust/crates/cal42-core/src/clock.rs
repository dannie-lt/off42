//! The current time, injectable so that exports (DTSTAMP), subscription refresh and tests do not depend on today.

/// Source of the current UTC time.
pub trait Clock: Send + Sync {
    /// Unix seconds.
    fn now_utc(&self) -> i64;
}

/// The system clock (`chrono::Utc::now`, which uses `Date.now()` in browsers).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl SystemClock {
    pub(crate) fn now_nanos(&self) -> u64 {
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64
    }
}

impl Clock for SystemClock {
    fn now_utc(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
}

/// A clock that always returns the same instant (tests, reproducible exports).
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now_utc(&self) -> i64 {
        self.0
    }
}
