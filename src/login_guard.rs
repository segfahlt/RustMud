//! Slows down password guessing across connections.
//!
//! Each connection already disconnects after a few wrong passwords, but an
//! attacker can simply reconnect. This tracks recent failures by address and by
//! account so that reconnecting doesn't reset anything:
//!
//! - An address with too many recent failures (or attempts still being checked)
//!   is refused outright for a while.
//! - An account with many recent failures, possibly from many addresses, is not
//!   locked, which would let anyone lock a real player out. Instead each further
//!   check waits its turn behind a growing delay.
//!
//! Every allowed attempt is tracked by its ticket until `finish` or `cancel`, so
//! an attempt abandoned by disconnecting gives back its place in the queue. A
//! queued attempt that is abandoned still counts as a failure for its address:
//! otherwise an attacker could hold the queue full for free by repeatedly
//! queueing and hanging up, keeping the real player out.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

pub const WINDOW:                Duration = Duration::from_secs(15 * 60);
pub const MAX_IP_FAILURES:       usize    = 5;
pub const ACCOUNT_FREE_FAILURES: usize    = 5;
pub const MAX_ACCOUNT_DELAY:     Duration = Duration::from_secs(30);
/// Longer than this and the attempt is refused rather than queued.
pub const MAX_ACCOUNT_WAIT:      Duration = Duration::from_secs(60);

const PRUNE_EVERY: u32 = 256;

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Check the password after waiting this long (zero for no wait).
    Go { wait: Duration },
    IpBlocked { retry_in: Duration },
    /// The address has too many checks still running; no failures yet.
    IpBusy,
    AccountBusy { retry_in: Duration },
}

#[derive(Default)]
struct AccountState {
    failures: VecDeque<Instant>,
    /// When each queued check may run, by ticket. A new check queues behind the latest.
    slots:    HashMap<u64, Instant>,
}

struct Attempt {
    ip:      Option<IpAddr>,
    account: String,
    queued:  bool,
}

#[derive(Default)]
pub struct LoginGuard {
    ips:      HashMap<IpAddr, VecDeque<Instant>>,
    accounts: HashMap<String, AccountState>,
    attempts: HashMap<u64, Attempt>,
    records:  u32,
}

fn expire(failures: &mut VecDeque<Instant>, now: Instant) {
    while failures.front().is_some_and(|&t| now.saturating_duration_since(t) >= WINDOW) {
        failures.pop_front();
    }
}

fn account_delay(failures: usize) -> Duration {
    let over = failures.saturating_sub(ACCOUNT_FREE_FAILURES) as u32;
    Duration::from_secs(1u64 << over.min(16)).min(MAX_ACCOUNT_DELAY)
}

impl LoginGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decides whether the password check for `ticket` may run. On `Go` the
    /// attempt is tracked until `finish` or `cancel` is called with its ticket.
    /// `ip` is None for addresses that should not be throttled (unknown, loopback).
    pub fn check(&mut self, ticket: u64, ip: Option<IpAddr>, account: &str, now: Instant) -> Verdict {
        if let Some(ip) = ip {
            let in_flight = self.attempts.values().filter(|a| a.ip == Some(ip)).count();
            let failures = self.ips.get_mut(&ip).map(|f| { expire(f, now); &*f });
            let failed = failures.map_or(0, |f| f.len());
            if let Some(f) = failures.filter(|_| failed >= MAX_IP_FAILURES) {
                return Verdict::IpBlocked {
                    retry_in: (f[failed - MAX_IP_FAILURES] + WINDOW).saturating_duration_since(now),
                };
            }
            if failed + in_flight >= MAX_IP_FAILURES {
                return Verdict::IpBusy;
            }
        }
        let mut wait = Duration::ZERO;
        if let Some(state) = self.accounts.get_mut(account) {
            expire(&mut state.failures, now);
            if state.failures.len() >= ACCOUNT_FREE_FAILURES {
                let start = state.slots.values().copied().filter(|&t| t > now).max().unwrap_or(now);
                let slot = start + account_delay(state.failures.len());
                wait = slot - now;
                if wait > MAX_ACCOUNT_WAIT {
                    return Verdict::AccountBusy { retry_in: wait - MAX_ACCOUNT_WAIT };
                }
                state.slots.insert(ticket, slot);
            }
        }
        self.attempts.insert(ticket, Attempt { ip, account: account.to_string(), queued: !wait.is_zero() });
        Verdict::Go { wait }
    }

    /// The right password clears the account's history. The address keeps its
    /// failures: otherwise logging in to one's own account would reset the
    /// count used against guessing someone else's.
    pub fn finish(&mut self, ticket: u64, ok: bool, now: Instant) {
        let Some(attempt) = self.release(ticket) else { return };
        if ok {
            self.accounts.remove(&attempt.account);
            return;
        }
        self.count_ip_failure(attempt.ip, now);
        self.accounts.entry(attempt.account).or_default().failures.push_back(now);
    }

    /// The client left before seeing a result, so nothing was learned and the
    /// account is not charged.
    pub fn cancel(&mut self, ticket: u64, now: Instant) {
        if let Some(attempt) = self.release(ticket).filter(|a| a.queued) {
            self.count_ip_failure(attempt.ip, now);
        }
    }

    fn count_ip_failure(&mut self, ip: Option<IpAddr>, now: Instant) {
        if let Some(ip) = ip {
            self.ips.entry(ip).or_default().push_back(now);
        }
        self.records = self.records.wrapping_add(1);
        if self.records.is_multiple_of(PRUNE_EVERY) {
            self.prune(now);
        }
    }

    pub fn cancel_all(&mut self) {
        self.attempts.clear();
        for state in self.accounts.values_mut() {
            state.slots.clear();
        }
    }

    fn release(&mut self, ticket: u64) -> Option<Attempt> {
        let attempt = self.attempts.remove(&ticket)?;
        if let Some(state) = self.accounts.get_mut(&attempt.account) {
            state.slots.remove(&ticket);
        }
        Some(attempt)
    }

    /// Drops entries with nothing recent or pending, so memory stays bounded by
    /// recent activity.
    pub fn prune(&mut self, now: Instant) {
        self.ips.retain(|_, f| { expire(f, now); !f.is_empty() });
        self.accounts.retain(|_, s| {
            expire(&mut s.failures, now);
            !s.failures.is_empty() || !s.slots.is_empty()
        });
    }

    #[cfg(test)]
    fn tracked(&self) -> (usize, usize, usize) {
        (self.ips.len(), self.accounts.len(), self.attempts.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> Option<IpAddr> {
        Some(IpAddr::from([10, 0, 0, n]))
    }

    /// Runs `times` complete failed attempts.
    fn fail(g: &mut LoginGuard, next: &mut u64, ip: Option<IpAddr>, account: &str, now: Instant, times: usize) {
        for _ in 0..times {
            *next += 1;
            assert!(matches!(g.check(*next, ip, account, now), Verdict::Go { .. }));
            g.finish(*next, false, now);
        }
    }

    #[test]
    fn fresh_attempt_goes_immediately() {
        let mut g = LoginGuard::new();
        assert_eq!(g.check(1, ip(1), "alice", Instant::now()), Verdict::Go { wait: Duration::ZERO });
    }

    #[test]
    fn address_is_blocked_after_too_many_failures_across_accounts() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        for account in ["a1", "a2", "a3", "a4", "a5"] {
            fail(&mut g, &mut t, ip(1), account, now, 1);
        }
        assert_eq!(g.check(99, ip(1), "a6", now), Verdict::IpBlocked { retry_in: WINDOW });
        assert!(matches!(g.check(100, ip(2), "a6", now), Verdict::Go { .. }), "other addresses unaffected");
    }

    #[test]
    fn address_block_lifts_when_failures_age_out() {
        let mut g = LoginGuard::new();
        let (start, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, ip(1), "a", start, MAX_IP_FAILURES);
        let later = start + WINDOW - Duration::from_secs(60);
        assert_eq!(g.check(99, ip(1), "b", later), Verdict::IpBlocked { retry_in: Duration::from_secs(60) });
        assert!(matches!(g.check(100, ip(1), "b", start + WINDOW), Verdict::Go { .. }));
    }

    #[test]
    fn attempts_in_flight_count_against_the_address() {
        let mut g = LoginGuard::new();
        let now = Instant::now();
        for t in 1..=MAX_IP_FAILURES as u64 {
            assert!(matches!(g.check(t, ip(1), "alice", now), Verdict::Go { .. }), "attempt {t}");
        }
        assert_eq!(g.check(99, ip(1), "alice", now), Verdict::IpBusy);
        g.cancel(1, now);
        assert!(matches!(g.check(100, ip(1), "alice", now), Verdict::Go { .. }), "a cancelled attempt frees its place");
    }

    #[test]
    fn success_on_own_account_does_not_clear_address_failures() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, ip(1), "victim", now, MAX_IP_FAILURES - 2);
        assert!(matches!(g.check(50, ip(1), "attacker", now), Verdict::Go { .. }));
        g.finish(50, true, now);
        fail(&mut g, &mut t, ip(1), "victim", now, 2);
        assert!(matches!(g.check(51, ip(1), "victim", now), Verdict::IpBlocked { .. }));
    }

    #[test]
    fn account_attacked_from_many_addresses_gets_growing_delays_not_a_lock() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        for n in 0..ACCOUNT_FREE_FAILURES as u8 {
            fail(&mut g, &mut t, ip(n), "alice", now, 1);
        }
        assert_eq!(g.check(50, ip(100), "alice", now), Verdict::Go { wait: Duration::from_secs(1) });
        // A second concurrent check queues behind the first.
        assert_eq!(g.check(51, ip(101), "alice", now), Verdict::Go { wait: Duration::from_secs(2) });
    }

    #[test]
    fn abandoned_attempts_give_back_their_place_in_the_queue() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, None, "alice", now, ACCOUNT_FREE_FAILURES + 10); // 30 s per check
        for (n, ticket) in (100..104).enumerate() {
            let attacker = ip(10 + n as u8);
            assert!(matches!(g.check(ticket, attacker, "alice", now), Verdict::Go { .. }));
            g.cancel(ticket, now);
        }
        assert_eq!(g.check(500, ip(8), "alice", now), Verdict::Go { wait: Duration::from_secs(30) },
            "the real player is not pushed behind abandoned attempts");
    }

    #[test]
    fn abandoning_queued_attempts_uses_up_the_address() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, None, "alice", now, ACCOUNT_FREE_FAILURES + 10);
        for ticket in 100..100 + MAX_IP_FAILURES as u64 {
            assert!(matches!(g.check(ticket, ip(7), "alice", now), Verdict::Go { .. }), "ticket {ticket}");
            g.cancel(ticket, now);
        }
        assert!(matches!(g.check(200, ip(7), "alice", now), Verdict::IpBlocked { .. }));
        assert!(matches!(g.check(201, ip(8), "alice", now), Verdict::Go { .. }));
    }

    #[test]
    fn abandoning_an_unqueued_attempt_costs_nothing() {
        let mut g = LoginGuard::new();
        let now = Instant::now();
        for ticket in 1..=20 {
            assert_eq!(g.check(ticket, ip(1), "alice", now), Verdict::Go { wait: Duration::ZERO });
            g.cancel(ticket, now);
        }
        assert_eq!(g.tracked(), (0, 0, 0));
    }

    #[test]
    fn account_delay_is_capped() {
        assert_eq!(account_delay(ACCOUNT_FREE_FAILURES), Duration::from_secs(1));
        assert_eq!(account_delay(ACCOUNT_FREE_FAILURES + 3), Duration::from_secs(8));
        assert_eq!(account_delay(ACCOUNT_FREE_FAILURES + 40), MAX_ACCOUNT_DELAY);
    }

    #[test]
    fn account_queue_refuses_attempts_beyond_the_maximum_wait() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, None, "alice", now, ACCOUNT_FREE_FAILURES + 10);
        assert_eq!(g.check(100, None, "alice", now), Verdict::Go { wait: Duration::from_secs(30) });
        assert_eq!(g.check(101, None, "alice", now), Verdict::Go { wait: Duration::from_secs(60) });
        assert_eq!(g.check(102, None, "alice", now), Verdict::AccountBusy { retry_in: Duration::from_secs(30) });
    }

    #[test]
    fn right_password_clears_the_account() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, None, "alice", now, ACCOUNT_FREE_FAILURES + 2);
        assert!(matches!(g.check(100, None, "alice", now), Verdict::Go { .. }));
        g.finish(100, true, now);
        assert_eq!(g.check(101, None, "alice", now), Verdict::Go { wait: Duration::ZERO });
    }

    #[test]
    fn cancelled_attempt_is_not_counted_as_a_failure() {
        let mut g = LoginGuard::new();
        let now = Instant::now();
        for t in 1..=20 {
            assert!(matches!(g.check(t, None, "alice", now), Verdict::Go { wait } if wait.is_zero()));
            g.cancel(t, now);
        }
        g.finish(1, false, now);
        assert_eq!(g.check(30, None, "alice", now), Verdict::Go { wait: Duration::ZERO });
    }

    #[test]
    fn unknown_address_still_counts_against_the_account() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, None, "alice", now, ACCOUNT_FREE_FAILURES);
        assert_eq!(g.check(100, None, "alice", now), Verdict::Go { wait: Duration::from_secs(1) });
    }

    #[test]
    fn cancel_all_forgets_pending_attempts() {
        let mut g = LoginGuard::new();
        let now = Instant::now();
        for t in 1..=4 {
            g.check(t, ip(1), "alice", now);
        }
        g.cancel_all();
        assert_eq!(g.tracked().2, 0);
    }

    #[test]
    fn prune_forgets_old_entries() {
        let mut g = LoginGuard::new();
        let (now, mut t) = (Instant::now(), 0);
        fail(&mut g, &mut t, ip(1), "alice", now, 2);
        assert_eq!(g.tracked(), (1, 1, 0));
        g.prune(now + WINDOW);
        assert_eq!(g.tracked(), (0, 0, 0));
    }
}
