//! Watching the project's serial port: connect when it appears (if the
//! project auto-connects), and notice when the connected one goes away.
//!
//! [`Watch`] decides; the workspace lists the ports every [`POLL`] and does
//! what it says. It connects when the port is there at project open or
//! comes back after being gone, not again and again: after a Disconnect it
//! waits for the cable to be pulled and plugged in again, and it gives up
//! after [`TRIES`] failed attempts until then.

use std::time::{Duration, Instant};

pub const POLL: Duration = Duration::from_millis(500);
/// Between failed attempts.
const RETRY: Duration = Duration::from_secs(2);
const TRIES: u8 = 3;
/// Lists in a row without the connected port before it counts as gone.
const GONE_AFTER: u8 = 2;

/// What the workspace sees on one poll.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    /// The project auto-connects, over serial.
    pub enabled: bool,
    /// The project's (or the connected) port is listed.
    pub present: bool,
    /// A real ECU is connected over serial.
    pub connected: bool,
    /// A connect is under way, or the project is loading.
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    Connect,
    /// The connected port went away.
    Lost,
}

#[derive(Debug, Default)]
pub struct Watch {
    /// Connect when the port is there.
    armed: bool,
    failures: u8,
    retry_at: Option<Instant>,
    missing: u8,
}

impl Watch {
    /// A project opened, or auto-connect was turned on: connect when the
    /// port is there.
    pub fn arm(&mut self) {
        self.armed = true;
        self.failures = 0;
        self.retry_at = None;
    }

    /// Disconnected on purpose: wait until the port goes and comes back.
    pub fn disarm(&mut self) {
        self.armed = false;
    }

    pub fn step(&mut self, seen: Seen, now: Instant) -> Step {
        if seen.connected {
            self.armed = false;
            self.failures = 0;
            if seen.present {
                self.missing = 0;
                return Step::Wait;
            }
            self.missing += 1;
            if self.missing >= GONE_AFTER {
                self.missing = 0;
                self.arm();
                return Step::Lost;
            }
            return Step::Wait;
        }
        self.missing = 0;
        if !seen.present {
            // Unplugged: plugging it in again connects.
            self.arm();
            return Step::Wait;
        }
        if !seen.enabled || !self.armed || seen.busy {
            return Step::Wait;
        }
        if self.retry_at.is_some_and(|t| now < t) {
            return Step::Wait;
        }
        // One attempt at a time: the outcome re-arms or not.
        self.armed = false;
        Step::Connect
    }

    /// The attempt [`Step::Connect`] asked for failed.
    pub fn failed(&mut self, now: Instant) {
        self.failures += 1;
        if self.failures < TRIES {
            self.armed = true;
            self.retry_at = Some(now + RETRY);
        }
    }

    /// Whether it will connect once the port shows up (for the status bar).
    pub fn waiting(&self) -> bool {
        self.armed
    }
}

#[cfg(test)]
mod tests {
    use super::{Seen, Step, Watch, RETRY};
    use std::time::Instant;

    fn seen(present: bool, connected: bool) -> Seen {
        Seen {
            enabled: true,
            present,
            connected,
            busy: false,
        }
    }

    #[test]
    fn it_connects_once_when_the_port_is_there_at_open() {
        let now = Instant::now();
        let mut w = Watch::default();
        w.arm();
        assert_eq!(w.step(seen(true, false), now), Step::Connect);
        // The attempt is under way: no second one.
        assert_eq!(w.step(seen(true, false), now), Step::Wait);
    }

    #[test]
    fn after_a_disconnect_it_waits_for_a_replug() {
        let now = Instant::now();
        let mut w = Watch::default();
        w.disarm();
        assert_eq!(w.step(seen(true, false), now), Step::Wait);
        assert_eq!(w.step(seen(false, false), now), Step::Wait);
        assert!(w.waiting());
        assert_eq!(w.step(seen(true, false), now), Step::Connect);
    }

    #[test]
    fn failed_attempts_are_retried_then_given_up() {
        let mut now = Instant::now();
        let mut w = Watch::default();
        w.arm();
        for _ in 0..2 {
            assert_eq!(w.step(seen(true, false), now), Step::Connect);
            w.failed(now);
            assert_eq!(w.step(seen(true, false), now), Step::Wait);
            now += RETRY;
        }
        assert_eq!(w.step(seen(true, false), now), Step::Connect);
        w.failed(now);
        now += RETRY;
        assert_eq!(w.step(seen(true, false), now), Step::Wait);
        assert!(!w.waiting());
    }

    #[test]
    fn nothing_happens_when_off_or_busy() {
        let now = Instant::now();
        let mut w = Watch::default();
        w.arm();
        let off = Seen {
            enabled: false,
            ..seen(true, false)
        };
        assert_eq!(w.step(off, now), Step::Wait);
        let busy = Seen {
            busy: true,
            ..seen(true, false)
        };
        assert_eq!(w.step(busy, now), Step::Wait);
        assert_eq!(w.step(seen(true, false), now), Step::Connect);
    }

    #[test]
    fn a_connected_port_that_goes_away_is_lost_and_comes_back() {
        let now = Instant::now();
        let mut w = Watch::default();
        assert_eq!(w.step(seen(true, true), now), Step::Wait);
        // One missed listing isn't enough.
        assert_eq!(w.step(seen(false, true), now), Step::Wait);
        assert_eq!(w.step(seen(true, true), now), Step::Wait);
        assert_eq!(w.step(seen(false, true), now), Step::Wait);
        assert_eq!(w.step(seen(false, true), now), Step::Lost);
        // The workspace disconnects; plugging it back connects.
        assert_eq!(w.step(seen(false, false), now), Step::Wait);
        assert_eq!(w.step(seen(true, false), now), Step::Connect);
    }
}
