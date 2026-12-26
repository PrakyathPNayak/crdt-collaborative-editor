//! Hybrid Logical Clock (HLC) for distributed timestamp generation.
//!
//! Combines physical wall-clock time with a logical counter and replica ID
//! to produce globally unique, monotonically increasing timestamps that
//! respect causality across distributed replicas.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

pub type ReplicaId = u64;

/// Hybrid Logical Clock combining physical wall time with a logical counter.
/// Guarantees unique, monotonically increasing timestamps across replicas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HLC {
    pub wall_time: u64, // milliseconds since epoch
    pub counter: u32,
    pub replica_id: ReplicaId,
}

impl Ord for HLC {
    fn cmp(&self, other: &Self) -> Ordering {
        self.wall_time
            .cmp(&other.wall_time)
            .then(self.counter.cmp(&other.counter))
            .then(self.replica_id.cmp(&other.replica_id))
    }
}

impl PartialOrd for HLC {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns the current wall time in milliseconds since epoch.
/// If the system clock has gone backwards, returns 0 rather than panicking.
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl HLC {
    pub fn new(replica_id: ReplicaId) -> Self {
        let wall_time = now_millis();
        Self {
            wall_time,
            counter: 0,
            replica_id,
        }
    }

    /// Create an HLC with a specific wall time (useful for testing).
    pub fn with_time(replica_id: ReplicaId, wall_time: u64) -> Self {
        Self {
            wall_time,
            counter: 0,
            replica_id,
        }
    }

    /// Advance `counter` without overflow, rolling into `wall_time` if needed.
    /// Saturates at `(u64::MAX, u32::MAX)` instead of wrapping or regressing.
    fn advance_counter(&mut self) {
        match self.counter.checked_add(1) {
            Some(next) => self.counter = next,
            None => {
                if let Some(next_wall) = self.wall_time.checked_add(1) {
                    self.wall_time = next_wall;
                    self.counter = 0;
                } else {
                    self.counter = u32::MAX;
                }
            }
        }
    }

    /// Advance the local clock by incrementing the counter.
    pub fn tick(&mut self) {
        let now = now_millis();

        if now > self.wall_time {
            self.wall_time = now;
            self.counter = 0;
        } else {
            self.advance_counter();
        }
    }

    /// Merge with a remote HLC, ensuring the local clock advances past both.
    pub fn update(&mut self, remote: &HLC) {
        let now = now_millis();

        if now > self.wall_time && now > remote.wall_time {
            self.wall_time = now;
            self.counter = 0;
        } else if self.wall_time == remote.wall_time {
            self.counter = self.counter.max(remote.counter);
            self.advance_counter();
        } else if remote.wall_time > self.wall_time {
            self.wall_time = remote.wall_time;
            self.counter = remote.counter;
            self.advance_counter();
        } else {
            // self.wall_time > remote.wall_time
            self.advance_counter();
        }
    }
}

/// Unique operation identifier: an HLC timestamp paired with a sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OpId(pub HLC, pub u64);

impl Ord for OpId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0).then(self.1.cmp(&other.1))
    }
}

impl PartialOrd for OpId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hlc_ordering_by_wall_time() {
        let a = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let b = HLC {
            wall_time: 200,
            counter: 0,
            replica_id: 1,
        };
        assert!(a < b);
    }

    #[test]
    fn test_hlc_ordering_by_counter() {
        let a = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let b = HLC {
            wall_time: 100,
            counter: 1,
            replica_id: 1,
        };
        assert!(a < b);
    }

    #[test]
    fn test_hlc_ordering_by_replica_id() {
        let a = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let b = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 2,
        };
        assert!(a < b);
    }

    #[test]
    fn test_hlc_new() {
        let hlc = HLC::new(42);
        assert_eq!(hlc.replica_id, 42);
        assert_eq!(hlc.counter, 0);
        assert!(hlc.wall_time > 0);
    }

    #[test]
    fn test_hlc_tick() {
        let mut hlc = HLC {
            wall_time: u64::MAX,
            counter: 0,
            replica_id: 1,
        };
        hlc.tick();
        // wall_time is in the future, so counter should increment
        assert_eq!(hlc.counter, 1);
    }

    #[test]
    fn test_hlc_update_with_remote_ahead() {
        let mut local = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let remote = HLC {
            wall_time: u64::MAX - 1,
            counter: 5,
            replica_id: 2,
        };
        local.update(&remote);
        assert_eq!(local.wall_time, u64::MAX - 1);
        assert_eq!(local.counter, 6);
    }

    #[test]
    fn test_hlc_update_with_same_wall_time() {
        let mut local = HLC {
            wall_time: u64::MAX,
            counter: 3,
            replica_id: 1,
        };
        let remote = HLC {
            wall_time: u64::MAX,
            counter: 5,
            replica_id: 2,
        };
        local.update(&remote);
        assert_eq!(local.counter, 6);
    }

    #[test]
    fn test_hlc_with_time() {
        let hlc = HLC::with_time(1, 12345);
        assert_eq!(hlc.wall_time, 12345);
        assert_eq!(hlc.counter, 0);
        assert_eq!(hlc.replica_id, 1);
    }

    #[test]
    fn test_opid_ordering() {
        let hlc1 = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let hlc2 = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let a = OpId(hlc1, 0);
        let b = OpId(hlc2, 1);
        assert!(a < b);
    }

    #[test]
    fn test_hlc_equality() {
        let a = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let b = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        assert_eq!(a, b);
    }

    #[test]
    fn test_hlc_tick_counter_overflow_carries_wall_time() {
        let mut hlc = HLC {
            wall_time: u64::MAX - 10,
            counter: u32::MAX,
            replica_id: 1,
        };
        hlc.tick();
        assert_eq!(hlc.wall_time, u64::MAX - 9);
        assert_eq!(hlc.counter, 0);
    }

    #[test]
    fn test_hlc_tick_saturates_at_max() {
        let mut hlc = HLC {
            wall_time: u64::MAX,
            counter: u32::MAX,
            replica_id: 1,
        };
        hlc.tick();
        assert_eq!(hlc.wall_time, u64::MAX);
        assert_eq!(hlc.counter, u32::MAX);
    }

    #[test]
    fn test_hlc_update_counter_overflow_does_not_panic() {
        let mut local = HLC {
            wall_time: u64::MAX - 10,
            counter: u32::MAX,
            replica_id: 1,
        };
        let remote = HLC {
            wall_time: u64::MAX - 5,
            counter: u32::MAX,
            replica_id: 2,
        };
        local.update(&remote);
        assert_eq!(local.wall_time, u64::MAX - 4);
        assert_eq!(local.counter, 0);

        let mut at_max = HLC {
            wall_time: u64::MAX,
            counter: u32::MAX,
            replica_id: 1,
        };
        let remote_max = HLC {
            wall_time: u64::MAX,
            counter: u32::MAX,
            replica_id: 2,
        };
        at_max.update(&remote_max);
        assert_eq!(at_max.wall_time, u64::MAX);
        assert_eq!(at_max.counter, u32::MAX);
    }
}
