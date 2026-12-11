//! Password checks run on blocking threads so they never stall the game loop.

use super::*;

// Password hashing is deliberately slow (argon2), so it runs on a blocking
// thread and reports back here instead of stalling every other player.
pub(super) struct AuthDone {
    pub(super) client_id: u32,
    /// Matches the session's `Authenticating` ticket. Client ids are reused
    /// (e.g. after a gateway restart), so the id alone could apply an old
    /// result, such as a correct password, to a different connection.
    pub(super) ticket:    u64,
    pub(super) outcome:   AuthOutcome,
}

pub(super) enum AuthOutcome {
    Login     { account: AccountFile, ok: bool, failures: u8 },
    Hashed    { username: String, hash: String },
    Confirmed { username: String, hash: String, ok: bool },
    /// The hashing job itself failed (panicked). The client is sent back to the
    /// username prompt rather than left waiting forever.
    Failed,
}

/// Where password jobs report back, plus a cap on how many run at once. Each
/// argon2 run uses ~19 MiB, so unbounded parallelism from many connections
/// could exhaust memory.
#[derive(Clone)]
pub(super) struct AuthPool {
    tx:          tokio::sync::mpsc::Sender<AuthDone>,
    permits:     Arc<tokio::sync::Semaphore>,
    next_ticket: Arc<std::sync::atomic::AtomicU64>,
    /// Tickets whose client still waits for the result. A job whose ticket is
    /// gone (the client left) is skipped instead of burning an argon2 run.
    live:        Arc<Mutex<HashSet<u64>>>,
    pub(super) guard:       Arc<Mutex<LoginGuard>>,
    /// Client address as reported by the gateway, for per-address throttling.
    pub(super) ips:         Arc<Mutex<HashMap<u32, IpAddr>>>,
    /// Lines typed while a check ran, replayed when it finishes.
    held:        Arc<Mutex<HashMap<u32, Vec<String>>>>,
}

/// Enough for a quick choice typed ahead (a character number, a menu
/// answer); more is someone pasting, and is dropped.
const MAX_HELD_LINES: usize = 5;

impl AuthPool {
    pub(super) fn new(tx: tokio::sync::mpsc::Sender<AuthDone>) -> Self {
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).max(2);
        AuthPool {
            tx,
            permits:     Arc::new(tokio::sync::Semaphore::new(n)),
            next_ticket: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            live:        Arc::default(),
            guard:       Arc::default(),
            ips:         Arc::default(),
            held:        Arc::default(),
        }
    }

    /// Keeps a line typed while this client's check runs.
    pub(super) fn hold(&self, client_id: u32, line: String) {
        let mut held = self.held.lock().unwrap();
        let lines = held.entry(client_id).or_default();
        if lines.len() < MAX_HELD_LINES {
            lines.push(line);
        }
    }

    /// The lines held for this client, in the order typed.
    pub(super) fn take_held(&self, client_id: u32) -> Vec<String> {
        self.held.lock().unwrap().remove(&client_id).unwrap_or_default()
    }

    pub(super) fn begin(&self) -> u64 {
        let ticket = self.next_ticket.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.live.lock().unwrap().insert(ticket);
        ticket
    }

    pub(super) fn run_now(&self, client_id: u32, job: impl FnOnce() -> AuthOutcome + Send + 'static) -> SessionState {
        let ticket = self.begin();
        self.run(ticket, client_id, Duration::ZERO, job)
    }

    pub(super) fn run(&self, ticket: u64, client_id: u32, delay: Duration,
           job: impl FnOnce() -> AuthOutcome + Send + 'static) -> SessionState
    {
        let pool = self.clone();
        tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            if !pool.is_live(ticket) { return; }
            let Ok(permit) = Arc::clone(&pool.permits).acquire_owned().await else { return };
            if !pool.is_live(ticket) { return; }
            let outcome = tokio::task::spawn_blocking(job).await.unwrap_or_else(|e| {
                eprintln!("Password job for client {client_id} failed: {e}");
                AuthOutcome::Failed
            });
            // The send can wait while the game reconnects; don't hold a hashing slot meanwhile.
            drop(permit);
            let _ = pool.tx.send(AuthDone { client_id, ticket, outcome }).await;
        });
        SessionState::Authenticating { ticket }
    }

    fn is_live(&self, ticket: u64) -> bool {
        self.live.lock().unwrap().contains(&ticket)
    }

    /// A no-op for tickets already finished.
    pub(super) fn cancel(&self, ticket: u64) {
        self.live.lock().unwrap().remove(&ticket);
        self.guard.lock().unwrap().cancel(ticket, Instant::now());
    }

    /// Also drops held lines: a new gateway numbers its clients from 1 again,
    /// and a reused id must not inherit someone else's typing.
    pub(super) fn cancel_all(&self) {
        self.live.lock().unwrap().clear();
        self.held.lock().unwrap().clear();
        self.guard.lock().unwrap().cancel_all();
    }

    /// The address to throttle by. Loopback is not throttled, matching the
    /// gateway: players behind a local proxy all share it.
    pub(super) fn ip_of(&self, client_id: u32) -> Option<IpAddr> {
        self.ips.lock().unwrap().get(&client_id).copied().filter(|ip| !ip.is_loopback())
    }

    /// The gateway does not report clients the game closed itself (refused,
    /// kicked, taken over), so addresses are pruned against live sessions.
    pub(super) fn forget_gone(&self, sessions: &HashMap<u32, SessionState>) {
        self.ips.lock().unwrap().retain(|id, _| sessions.contains_key(id));
        self.held.lock().unwrap().retain(|id, _| sessions.contains_key(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    

    fn pool() -> AuthPool {
        AuthPool::new(tokio::sync::mpsc::channel(1).0)
    }

    #[test]
    fn lines_typed_during_a_check_are_held_in_order_up_to_a_limit() {
        let p = pool();
        for n in 0..8 {
            p.hold(7, n.to_string());
        }
        assert_eq!(p.take_held(7), ["0", "1", "2", "3", "4"]);
        assert!(p.take_held(7).is_empty(), "taken once");
        p.hold(7, "1".into());
        p.forget_gone(&HashMap::new());
        assert!(p.take_held(7).is_empty(), "a client that left has nothing held");
    }

    #[test]
    fn cancelled_ticket_is_no_longer_live() {
        let p = pool();
        let (a, b) = (p.begin(), p.begin());
        assert!(p.is_live(a) && p.is_live(b));
        p.cancel(a);
        assert!(!p.is_live(a) && p.is_live(b));
        p.hold(3, "1".into());
        p.cancel_all();
        assert!(!p.is_live(b));
        assert!(p.take_held(3).is_empty(), "a gateway restart drops held lines");
    }

    #[test]
    fn cancelling_releases_the_guard_attempt() {
        let p = pool();
        let ip = Some(IpAddr::from([10, 0, 0, 1]));
        let now = Instant::now();
        for _ in 0..rustmud::login_guard::MAX_IP_FAILURES {
            let t = p.begin();
            assert!(matches!(p.guard.lock().unwrap().check(t, ip, "alice", now), Verdict::Go { .. }));
            p.cancel(t);
        }
        let t = p.begin();
        assert!(matches!(p.guard.lock().unwrap().check(t, ip, "alice", now), Verdict::Go { .. }));
    }

    #[test]
    fn loopback_addresses_are_not_throttled() {
        let p = pool();
        p.ips.lock().unwrap().insert(1, IpAddr::from([127, 0, 0, 1]));
        p.ips.lock().unwrap().insert(2, IpAddr::from([10, 0, 0, 2]));
        assert_eq!(p.ip_of(1), None);
        assert_eq!(p.ip_of(2), Some(IpAddr::from([10, 0, 0, 2])));
        assert_eq!(p.ip_of(3), None);
    }

    #[test]
    fn address_is_forgotten_once_the_session_is_gone() {
        let p = pool();
        p.ips.lock().unwrap().insert(1, IpAddr::from([10, 0, 0, 1]));
        p.ips.lock().unwrap().insert(2, IpAddr::from([10, 0, 0, 2]));
        p.forget_gone(&HashMap::from([(1, SessionState::NeedUsername)]));
        assert!(p.ips.lock().unwrap().contains_key(&1));
        assert!(!p.ips.lock().unwrap().contains_key(&2));
    }

    #[tokio::test]
    async fn finished_job_reports_its_ticket() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let p = AuthPool::new(tx);
        let state = p.run_now(7, || AuthOutcome::Failed);
        let SessionState::Authenticating { ticket } = state else { panic!("not waiting") };
        let done = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
        assert_eq!((done.client_id, done.ticket), (7, ticket));
    }

    #[tokio::test]
    async fn cancelled_job_never_runs() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let p = AuthPool::new(tx);
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let ticket = p.begin();
        p.run(ticket, 7, Duration::from_millis(50), move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            AuthOutcome::Failed
        });
        p.cancel(ticket);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
        assert!(rx.try_recv().is_err());
    }
}
