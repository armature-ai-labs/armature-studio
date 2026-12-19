//! One clock per robot. Every reading and every command carries a [`Stamp`] from the same [`RobotClock`], so
//! recordings can be lined up for training and logs can be lined up for debugging.

use std::time::{Duration, Instant};

use serde::Serialize;

/// Nanoseconds since the robot's clock started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Stamp(pub u64);

impl Stamp {
    pub fn secs(self) -> f64 {
        self.0 as f64 * 1e-9
    }

    /// Time from `earlier` to `self` (zero if `earlier` is later).
    pub fn since(self, earlier: Stamp) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }
}

/// A monotonic clock. Clones share the same start, so every part of one robot agrees on the time.
#[derive(Clone, Copy, Debug)]
pub struct RobotClock {
    start: Instant,
}

impl Default for RobotClock {
    fn default() -> Self {
        Self::new()
    }
}

impl RobotClock {
    pub fn new() -> Self {
        Self { start: Instant::now() }
    }

    pub fn now(&self) -> Stamp {
        self.at(Instant::now())
    }

    pub fn at(&self, i: Instant) -> Stamp {
        Stamp(i.saturating_duration_since(self.start).as_nanos() as u64)
    }

    pub fn instant(&self, s: Stamp) -> Instant {
        self.start + Duration::from_nanos(s.0)
    }
}

/// A value and when it was taken.
#[derive(Clone, Debug, Serialize)]
pub struct Stamped<T> {
    pub t: Stamp,
    pub value: T,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_increase_and_measure() {
        let c = RobotClock::new();
        let a = c.now();
        std::thread::sleep(Duration::from_millis(2));
        let b = c.now();
        assert!(b > a);
        assert!(b.since(a) >= Duration::from_millis(2));
        assert_eq!(a.since(b), Duration::ZERO);
        let copy = c;
        assert!(copy.now() >= b);
        assert_eq!(c.at(c.instant(b)), b);
    }
}
