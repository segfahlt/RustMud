use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use rustmud::clock::{format_game_time, unix_ms_now, GameClock, TimeConfig};
use rustmud::commands::{parse, Command};
use rustmud::faction::Faction;
use rustmud::game::{area_info, describe_location, execute, teleport, GameState};
use rustmud::login_guard::{LoginGuard, Verdict};
use rustmud::persist::{
    backup_path, backup_world_save, character_belongs_to, character_name_taken, delete_character, remove_bound_from_saves, create_account, has_perm, hash_password, load_account,
    load_all_player_saves, load_character, load_player_with_fallback, load_world_save,
    migrate_character_saves, quarantine_player_save, retire_player_files, PlayerLoad, verify_password, write_account, write_character, write_player_save,
    write_world_save, AccountFile, CharacterFile, CharacterRef, Permission, WorldSave,
};
use rustmud::proto::{GameMsg, GatewayMsg};
use rustmud::world::loader::{flush_room_id_sequence, load_world};
use rustmud::world::mob_gen;
use rustmud::world::{restore_floor, AreaRef, HexCoord, PlayerLocation, World};
use rustmud::creation::{CreationConfig, Draft, Outcome};
use rustmud::ai::{AiConfig, AiReply, DailyCounts};

const SOCKET_PATH:  &str = "/tmp/rustmud.sock";
const ACCOUNTS_DIR: &str = "data/accounts";
const CHARS_DIR:    &str = "data/characters";
const SAVE_PATH:    &str = "data/save/state.json";
const CLOCK_CONFIG: &str = "data/world/clock.json";
const CREATION_CONFIG: &str = "data/world/creation.json";
const PLAYERS_DIR:  &str = "data/state/players";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(60);
const MAX_PASSWORD_ATTEMPTS: u8 = 3;

const INTRO_BANNER: &str = r#"
{K}         .  *  .    .  *  .    .  *  .    .  *  .
     *  .    .  *  .    .  *  .    .  *  .    .  *{/}

{c}                   _______________
                .-'               '-.
              .'   .    *    .  *    '.
             /                         \
            |   .    ___________    .   |
            |       /           \       |
            |   .  |  (  {W}( * ){c}  )  .   |
            |       \___________/       |
            |   .                   .   |
             \                         /
              '.   .    *    .  *    .'
                '-._______________.-'{/}

{Y}                    T H E   E Y E{/}

{g}            A world waking. A light
                 that never sets.{/}

"#;

// Room 1 is the Cryo-Bay aboard the Perihelion — the new player start.
fn start_loc() -> PlayerLocation {
    PlayerLocation::room(1)
}

// ---------------------------------------------------------------------------
// Admin signal — sent from a command handler back to the main loop.
// ---------------------------------------------------------------------------

enum Signal {
    Reboot,         // save + exit; gateway holds connections
    RebootRefresh,  // save at home + disconnect all + exit
    Shutdown,       // save + tell gateway to shut down + exit
}

// ---------------------------------------------------------------------------
// Session state machine — one entry per connected client.
// ---------------------------------------------------------------------------

enum SessionState {
    NeedUsername,
    NeedPassword        { username: String, failures: u8 },
    /// A password hash or check is running off the game loop; input is ignored
    /// until the `AuthDone` carrying this ticket arrives.
    Authenticating { ticket: u64 },
    NeedNewPassword     { username: String },
    NeedPasswordConfirm { username: String, hash: String },
    CharacterSelect     { account_id: String },
    DeleteWhich         { account_id: String },
    DeleteConfirm       { account_id: String, character: CharacterRef },
    /// `draft` is kept when the chosen name was taken during creation, so only
    /// the name has to be chosen again.
    NeedCharName        { account_id: String, draft: Option<Box<Draft>> },
    Creating            { account_id: String, draft: Box<Draft> },
    Playing             { account_id: String, character_id: String, permissions: HashSet<Permission> },
}

// Password hashing is deliberately slow (argon2), so it runs on a blocking
// thread and reports back here instead of stalling every other player.
struct AuthDone {
    client_id: u32,
    /// Matches the session's `Authenticating` ticket. Client ids are reused
    /// (e.g. after a gateway restart), so the id alone could apply an old
    /// result, such as a correct password, to a different connection.
    ticket:    u64,
    outcome:   AuthOutcome,
}

enum AuthOutcome {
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
struct AuthPool {
    tx:          tokio::sync::mpsc::Sender<AuthDone>,
    permits:     Arc<tokio::sync::Semaphore>,
    next_ticket: Arc<std::sync::atomic::AtomicU64>,
    /// Tickets whose client still waits for the result. A job whose ticket is
    /// gone (the client left) is skipped instead of burning an argon2 run.
    live:        Arc<Mutex<HashSet<u64>>>,
    guard:       Arc<Mutex<LoginGuard>>,
    /// Client address as reported by the gateway, for per-address throttling.
    ips:         Arc<Mutex<HashMap<u32, IpAddr>>>,
}

impl AuthPool {
    fn new(tx: tokio::sync::mpsc::Sender<AuthDone>) -> Self {
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).max(2);
        AuthPool {
            tx,
            permits:     Arc::new(tokio::sync::Semaphore::new(n)),
            next_ticket: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            live:        Arc::default(),
            guard:       Arc::default(),
            ips:         Arc::default(),
        }
    }

    fn begin(&self) -> u64 {
        let ticket = self.next_ticket.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.live.lock().unwrap().insert(ticket);
        ticket
    }

    fn run_now(&self, client_id: u32, job: impl FnOnce() -> AuthOutcome + Send + 'static) -> SessionState {
        let ticket = self.begin();
        self.run(ticket, client_id, Duration::ZERO, job)
    }

    fn run(&self, ticket: u64, client_id: u32, delay: Duration,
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
    fn cancel(&self, ticket: u64) {
        self.live.lock().unwrap().remove(&ticket);
        self.guard.lock().unwrap().cancel(ticket, Instant::now());
    }

    fn cancel_all(&self) {
        self.live.lock().unwrap().clear();
        self.guard.lock().unwrap().cancel_all();
    }

    /// The address to throttle by. Loopback is not throttled, matching the
    /// gateway: players behind a local proxy all share it.
    fn ip_of(&self, client_id: u32) -> Option<IpAddr> {
        self.ips.lock().unwrap().get(&client_id).copied().filter(|ip| !ip.is_loopback())
    }

    /// The gateway does not report clients the game closed itself (refused,
    /// kicked, taken over), so addresses are pruned against live sessions.
    fn forget_gone(&self, sessions: &HashMap<u32, SessionState>) {
        self.ips.lock().unwrap().retain(|id, _| sessions.contains_key(id));
    }
}


// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

#[tokio::main]
async fn main() {
    let mut world = load_world(Path::new("data")).unwrap_or_else(|e| {
        eprintln!("Error loading world: {e}");
        std::process::exit(1);
    });
    let time_cfg = TimeConfig::load(Path::new(CLOCK_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading clock settings: {e}");
        std::process::exit(1);
    });
    let creation = CreationConfig::load(Path::new(CREATION_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading character creation settings: {e}");
        std::process::exit(1);
    });
    let ai_cfg = AiConfig::load(Path::new(rustmud::ai::CONFIG_PATH)).unwrap_or_else(|e| {
        eprintln!("Error loading {}: {e}", rustmud::ai::CONFIG_PATH);
        std::process::exit(1);
    });
    let creation_errors = creation.validate(&world.object_registry);
    if !creation_errors.is_empty() {
        for e in &creation_errors {
            eprintln!("{CREATION_CONFIG}: {e}");
        }
        std::process::exit(1);
    }

    let mut save = load_world_save(Path::new(SAVE_PATH)).unwrap_or_else(|e| {
        eprintln!("Error loading save file {SAVE_PATH}: {e}");
        eprintln!("Refusing to start: continuing would overwrite saved progress.");
        let backup = backup_path(Path::new(SAVE_PATH));
        if backup.exists() {
            eprintln!("Repair the file or restore {} and restart.", backup.display());
        } else {
            eprintln!("Repair the file and restart (no backup exists yet).");
        }
        std::process::exit(1);
    });
    backup_world_save(Path::new(SAVE_PATH))
        .unwrap_or_else(|e| eprintln!("Could not back up save file: {e}"));
    match migrate_character_saves(&mut save, Path::new(PLAYERS_DIR)) {
        Ok(0) => {}
        Ok(n) => eprintln!("Moved {n} player record(s) from {SAVE_PATH} into {PLAYERS_DIR}/."),
        Err(e) => {
            eprintln!("Could not move player records into {PLAYERS_DIR}/: {e}");
            std::process::exit(1);
        }
    }

    // Restore floor object state from the saved snapshot. Areas and rooms not
    // present in the save keep their JSON-loaded initial state.
    let world_registry = world.object_registry.clone();
    for zone in world.zones_mut() {
        let coord = zone.coord;
        for area in zone.areas_mut() {
            let key = format!("{}:{}:{}", coord.q, coord.r, area.id);
            if let Some(objects) = save.area_objects.get(&key) {
                area.objects = restore_floor(&area.objects, objects, &world_registry);
            }
            if let Some(evolution) = save.area_evolution.get(&key) {
                area.evolution = evolution.clone();
            }
        }
    }
    for (&room_id, room) in world.rooms.iter_mut() {
        if let Some(objects) = save.room_objects.get(&room_id) {
            room.objects = restore_floor(&room.objects, objects, &world_registry);
        }
    }

    let mut state    = GameState::new(world);
    state.creation   = creation;
    state.ai         = ai_cfg.clone();
    if ai_cfg.testing {
        eprintln!("AI testing mode is on: per-player AI limits are off ({}).", rustmud::ai::CONFIG_PATH);
    }
    let ai = AiRunner::new(ai_cfg);
    state.restore_generated_mobs(save.generated_mob_templates.clone());
    let now_ms = unix_ms_now();
    state.clock = match save.clock {
        Some(c) if c.real_minutes_per_game_day == 0 => {
            eprintln!("Error in save file {SAVE_PATH}: clock.real_minutes_per_game_day is 0.");
            eprintln!("Refusing to start: repair the file and restart.");
            std::process::exit(1);
        }
        Some(mut c) => {
            c.observe(now_ms);
            c.with_day_length(time_cfg.real_minutes_per_game_day, now_ms)
        }
        None => GameClock::start(now_ms, time_cfg.real_minutes_per_game_day),
    };
    state.time_cfg = time_cfg;
    eprintln!("Game time: {} (one game day = {} real minutes).",
        format_game_time(state.clock.now()), state.time_cfg.real_minutes_per_game_day);
    let mut sessions: HashMap<u32, SessionState> = HashMap::new();

    eprintln!("Game loop started. Connecting to gateway at {SOCKET_PATH}...");

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .unwrap_or_else(|e| {
            eprintln!("Could not install SIGTERM handler: {e}");
            std::process::exit(1);
        });
    let mut autosave = tokio::time::interval_at(
        tokio::time::Instant::now() + AUTOSAVE_INTERVAL,
        AUTOSAVE_INTERVAL,
    );
    autosave.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut clock_tick = tokio::time::interval(Duration::from_secs(state.time_cfg.tick_seconds));
    clock_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let (signal_tx, mut signal_rx) = tokio::sync::mpsc::channel::<Signal>(4);
    let (auth_done_tx, mut auth_rx) = tokio::sync::mpsc::channel::<AuthDone>(64);
    let auth_tx = AuthPool::new(auth_done_tx);
    let (ai_tx, mut ai_rx) = tokio::sync::mpsc::channel::<AiReply>(64);

    'outer: loop {
        let stream = tokio::select! {
            s = connect_with_retry() => s,
            _ = &mut ctrl_c => {
                do_save(&state, &sessions, &mut save, false);
                eprintln!("State saved. Shutting down.");
                break 'outer;
            }
            _ = sigterm.recv() => {
                do_save(&state, &sessions, &mut save, false);
                eprintln!("SIGTERM received. State saved. Shutting down.");
                break 'outer;
            }
        };
        eprintln!("Connected to gateway.");

        let (reader, mut writer) = stream.into_split();
        let mut lines = BufReader::new(reader).lines();

        loop {
            tokio::select! {
                biased;

                _ = &mut ctrl_c => {
                    do_save(&state, &sessions, &mut save, false);
                    eprintln!("State saved. Shutting down.");
                    break 'outer;
                }

                _ = sigterm.recv() => {
                    do_save(&state, &sessions, &mut save, false);
                    eprintln!("SIGTERM received. State saved. Shutting down.");
                    break 'outer;
                }

                _ = autosave.tick() => {
                    do_save(&state, &sessions, &mut save, false);
                }

                _ = clock_tick.tick() => {
                    for (area, stage) in state.tick() {
                        eprintln!("Area {},{}:{} is now {stage:?}.", area.zone.q, area.zone.r, area.area_id);
                    }
                    // The hour changes and creatures move without any player acting.
                    send_gmcp(&mut state, &mut writer).await;
                }

                Some(signal) = signal_rx.recv() => {
                    match signal {
                        Signal::Reboot => {
                            do_save(&state, &sessions, &mut save, false);
                            eprintln!("Rebooting game...");
                            std::process::exit(0);
                        }
                        Signal::RebootRefresh => {
                            do_save(&state, &sessions, &mut save, true);
                            send(&mut writer, GatewayMsg::DisconnectAll {
                                message: "Game is rebooting. Reconnect to continue.".to_string(),
                            }).await;
                            eprintln!("Rebooting with player reset...");
                            std::process::exit(0);
                        }
                        Signal::Shutdown => {
                            do_save(&state, &sessions, &mut save, false);
                            send(&mut writer, GatewayMsg::Shutdown).await;
                            eprintln!("Shutting down.");
                            std::process::exit(0);
                        }
                    }
                }

                Some(done) = auth_rx.recv() => {
                    on_auth_done(done, &mut state, &mut sessions, &mut writer, &auth_tx).await;
                    auth_tx.forget_gone(&sessions);
                    send_outbox(&mut state, &mut writer).await;
                    send_gmcp(&mut state, &mut writer).await;
                }

                Some(reply) = ai_rx.recv() => {
                    rustmud::describe::on_reply(&mut state, reply);
                    send_outbox(&mut state, &mut writer).await;
                }

                result = lines.next_line() => {
                    match result {
                        Ok(Some(line)) => {
                            let msg: GameMsg = match serde_json::from_str(&line) {
                                Ok(m)  => m,
                                Err(e) => { eprintln!("Bad message: {e}"); continue; }
                            };
                            handle_msg(msg, &mut state, &mut sessions, &mut writer, &signal_tx, &auth_tx).await;
                            // Events such as a login, logout or teleport leave lines for others.
                            send_outbox(&mut state, &mut writer).await;
                        }
                        _ => break,
                    }
                }
            }
            ai.start(&mut state, &ai_tx);
        }

        eprintln!("Gateway disconnected. Reconnecting...");
        do_save(&state, &sessions, &mut save, false);
        state.players.clear();
        state.more.clear();
        state.reported_windows.clear();
        state.gmcp_views.clear();
        state.gmcp_clients.clear();
        state.gmcp_out.clear();
        state.editing.clear();
        state.held.clear();
        state.proposals.clear();
        sessions.clear();
        auth_tx.cancel_all();
        auth_tx.ips.lock().unwrap().clear();
    }
}

async fn connect_with_retry() -> UnixStream {
    loop {
        match UnixStream::connect(SOCKET_PATH).await {
            Ok(s)  => return s,
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
}

// ---------------------------------------------------------------------------
// Top-level message handler
// ---------------------------------------------------------------------------

async fn handle_msg(
    msg:       GameMsg,
    state:     &mut GameState,
    sessions:  &mut HashMap<u32, SessionState>,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx: &tokio::sync::mpsc::Sender<Signal>,
    auth_tx:   &AuthPool,
) {
    if let GameMsg::Connect { client_id, addr, .. } = &msg {
        match addr.parse::<SocketAddr>() {
            Ok(a)  => { auth_tx.ips.lock().unwrap().insert(*client_id, a.ip()); }
            Err(_) => { auth_tx.ips.lock().unwrap().remove(client_id); }
        }
    }
    match msg {
        GameMsg::Connect { client_id, character_id: Some(cid), .. } => {
            match restore_character(client_id, &cid, state, sessions, writer, false).await {
                Ok(s)  => { sessions.insert(client_id, s); }
                Err(msg) => {
                    send(writer, GatewayMsg::Output { client_id, text: msg }).await;
                    send(writer, GatewayMsg::Disconnect { client_id }).await;
                }
            }
        }
        GameMsg::Connect { client_id, .. } => {
            sessions.insert(client_id, SessionState::NeedUsername);
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("{INTRO_BANNER}(Type 'quit' to leave.)\nUsername: "),
            }).await;
        }
        GameMsg::Input { client_id, line } => {
            if let Some(current) = sessions.remove(&client_id) {
                let next = dispatch(
                    client_id, line.trim().to_string(),
                    current, state, sessions, writer, signal_tx, auth_tx,
                ).await;
                if let Some(s) = next {
                    sessions.insert(client_id, s);
                }
            }
        }
        GameMsg::WindowSize { client_id, width, height } => {
            state.reported_windows.insert(client_id, (width, height));
        }
        GameMsg::GmcpReady { client_id } => {
            state.gmcp_clients.insert(client_id);
            state.gmcp_views.remove(&client_id);
        }
        GameMsg::Gmcp { client_id, message, data } => {
            if matches!(sessions.get(&client_id), Some(SessionState::Playing { .. })) {
                state.gmcp_request(client_id, &message, &data);
            }
        }
        GameMsg::Disconnect { client_id } => {
            eprintln!("Client {client_id} disconnected");
            match sessions.remove(&client_id) {
                Some(SessionState::Playing { character_id, .. }) => save_player(client_id, &character_id, state),
                Some(SessionState::Authenticating { ticket }) => auth_tx.cancel(ticket),
                _ => {}
            }
            state.remove_player(client_id);
            state.gmcp_clients.remove(&client_id);
        }
    }
    auth_tx.forget_gone(sessions);
    state.reported_windows.retain(|id, _| sessions.contains_key(id));
    state.more.retain(|id, _| sessions.contains_key(id));
    send_gmcp(state, writer).await;
}

// ---------------------------------------------------------------------------
// State machine dispatch
// ---------------------------------------------------------------------------

async fn dispatch(
    client_id:  u32,
    input:      String,
    current:    SessionState,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:  &tokio::sync::mpsc::Sender<Signal>,
    auth_tx:    &AuthPool,
) -> Option<SessionState> {
    if quits_before_playing(&current, &input, &state.creation) {
        if let SessionState::Authenticating { ticket } = current {
            auth_tx.cancel(ticket);
        }
        send(writer, GatewayMsg::Output { client_id, text: "Goodbye.\n".to_string() }).await;
        send(writer, GatewayMsg::Disconnect { client_id }).await;
        return None;
    }
    match current {
        SessionState::NeedUsername =>
            on_username(client_id, input, writer).await,
        SessionState::NeedPassword { username, failures } =>
            on_password(client_id, input, username, failures, writer, auth_tx).await,
        SessionState::Authenticating { ticket } =>
            Some(SessionState::Authenticating { ticket }),
        SessionState::NeedNewPassword { username } =>
            on_new_password(client_id, input, username, writer, auth_tx).await,
        SessionState::NeedPasswordConfirm { username, hash } =>
            on_confirm_password(client_id, input, username, hash, auth_tx),
        SessionState::CharacterSelect { account_id } =>
            on_char_select(client_id, input, account_id, state, sessions, writer).await,
        SessionState::DeleteWhich { account_id } =>
            on_delete_which(client_id, input, account_id, state, writer).await,
        SessionState::DeleteConfirm { account_id, character } =>
            on_delete_confirm(client_id, input, account_id, character, state, writer).await,
        SessionState::NeedCharName { account_id, draft } =>
            on_char_name(client_id, input, account_id, draft, state, writer).await,
        SessionState::Creating { account_id, draft } =>
            on_creating(client_id, input, account_id, draft, state, sessions, writer).await,
        SessionState::Playing { account_id, character_id, permissions } =>
            on_command(client_id, input, account_id, character_id, permissions, state, writer, signal_tx).await,
    }
}

// ---------------------------------------------------------------------------
// Individual state handlers
// ---------------------------------------------------------------------------

/// Rounds up to whole minutes, so a player is never told to retry too early.
fn minutes_text(d: Duration) -> String {
    match d.as_secs().div_ceil(60) {
        0 | 1 => "a minute".to_string(),
        n     => format!("{n} minutes"),
    }
}

const ACCOUNT_UNREADABLE: &str =
    "That account can't be loaded right now. Please contact an admin.\nUsername: ";

async fn on_username(
    client_id: u32,
    input:     String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_username(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Username must be 3–24 letters (A–Z) or numbers. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedUsername);
    }
    let id = input.to_lowercase();
    match load_account(Path::new(ACCOUNTS_DIR), &id) {
        Ok(Some(_)) => {
            send(writer, GatewayMsg::Output { client_id, text: "Password: ".to_string() }).await;
            Some(SessionState::NeedPassword { username: id, failures: 0 })
        }
        Ok(None) => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Creating new account '{input}'.\nChoose a password (min 8 chars): "),
            }).await;
            Some(SessionState::NeedNewPassword { username: id })
        }
        Err(e) => {
            eprintln!("Could not load account '{id}': {e}");
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            Some(SessionState::NeedUsername)
        }
    }
}

async fn on_password(
    client_id: u32,
    input:     String,
    username:  String,
    failures:  u8,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    let account = match load_account(Path::new(ACCOUNTS_DIR), &username) {
        Ok(Some(a)) => a,
        Ok(None) => {
            send(writer, GatewayMsg::Output { client_id, text: "Username: ".to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
        Err(e) => {
            eprintln!("Could not load account '{username}': {e}");
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    let ip = auth_tx.ip_of(client_id);
    let ticket = auth_tx.begin();
    let verdict = auth_tx.guard.lock().unwrap().check(ticket, ip, &username, Instant::now());
    if !matches!(verdict, Verdict::Go { .. }) {
        auth_tx.cancel(ticket);
    }
    let wait = match verdict {
        Verdict::Go { wait } => wait,
        Verdict::IpBlocked { retry_in } => {
            eprintln!("Refused password attempt for '{username}' from {ip:?}: too many recent failures");
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Too many failed logins from your address. Try again in {}.\n",
                    minutes_text(retry_in)),
            }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            return None;
        }
        Verdict::IpBusy => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Too many logins are being checked from your address. Try again in a minute.\nUsername: ".to_string(),
            }).await;
            return Some(SessionState::NeedUsername);
        }
        Verdict::AccountBusy { retry_in } => {
            eprintln!("Refused password attempt for '{username}': account under repeated failed logins");
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Too many recent failed logins for this account. Try again in {}.\nUsername: ",
                    minutes_text(retry_in)),
            }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    if !wait.is_zero() {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "This account has had many failed logins; checking your password may take a moment.\n".to_string(),
        }).await;
    }
    Some(auth_tx.run(ticket, client_id, wait, move || {
        let ok = verify_password(&input, &account.password_hash);
        AuthOutcome::Login { account, ok, failures }
    }))
}

async fn on_new_password(
    client_id: u32,
    input:     String,
    username:  String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    if input.len() < 8 {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Password must be at least 8 characters. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedNewPassword { username });
    }
    Some(auth_tx.run_now(client_id, move || {
        let hash = hash_password(&input);
        AuthOutcome::Hashed { username, hash }
    }))
}

fn on_confirm_password(
    client_id: u32,
    input:     String,
    username:  String,
    hash:      String,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    Some(auth_tx.run_now(client_id, move || {
        let ok = verify_password(&input, &hash);
        AuthOutcome::Confirmed { username, hash, ok }
    }))
}

/// Applies a finished password hash/check. Ignored if the client has gone or
/// is no longer waiting on it (e.g. it disconnected while the check ran).
async fn on_auth_done(
    done:     AuthDone,
    state:    &mut GameState,
    sessions: &mut HashMap<u32, SessionState>,
    writer:   &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:  &AuthPool,
) {
    let client_id = done.client_id;
    let waiting = matches!(sessions.get(&client_id),
        Some(SessionState::Authenticating { ticket }) if *ticket == done.ticket);
    if let (true, AuthOutcome::Login { ok, .. }) = (waiting, &done.outcome) {
        auth_tx.guard.lock().unwrap().finish(done.ticket, *ok, Instant::now());
    }
    auth_tx.cancel(done.ticket);
    if !waiting {
        return;
    }
    let next = match done.outcome {
        AuthOutcome::Failed => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Something went wrong checking that password. Please try again.\nUsername: ".to_string(),
            }).await;
            Some(SessionState::NeedUsername)
        }
        AuthOutcome::Login { account, ok: true, .. } => {
            let text = char_select_screen(&account, state);
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id: account.username })
        }
        AuthOutcome::Login { account, ok: false, failures } => {
            let failures = failures + 1;
            eprintln!("Failed login for '{}' from client {client_id} ({failures}/{MAX_PASSWORD_ATTEMPTS})",
                account.username);
            if failures >= MAX_PASSWORD_ATTEMPTS {
                send(writer, GatewayMsg::Output {
                    client_id,
                    text: "Too many failed attempts. Goodbye.\n".to_string(),
                }).await;
                send(writer, GatewayMsg::Disconnect { client_id }).await;
                None
            } else {
                send(writer, GatewayMsg::Output {
                    client_id,
                    text: "Wrong password. Try again: ".to_string(),
                }).await;
                Some(SessionState::NeedPassword { username: account.username, failures })
            }
        }
        AuthOutcome::Hashed { username, hash } => {
            send(writer, GatewayMsg::Output { client_id, text: "Confirm password: ".to_string() }).await;
            Some(SessionState::NeedPasswordConfirm { username, hash })
        }
        AuthOutcome::Confirmed { username, ok: false, .. } => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Passwords don't match. Choose a password: ".to_string(),
            }).await;
            Some(SessionState::NeedNewPassword { username })
        }
        AuthOutcome::Confirmed { username, hash, ok: true } => {
            let account = AccountFile {
                username:      username.clone(),
                password_hash: hash,
                characters:    vec![],
            };
            match create_account(Path::new(ACCOUNTS_DIR), &account) {
                Ok(()) => {
                    let text = char_select_screen(&account, state);
                    send(writer, GatewayMsg::Output { client_id, text }).await;
                    Some(SessionState::CharacterSelect { account_id: username })
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    send(writer, GatewayMsg::Output {
                        client_id,
                        text: "Sorry, that username was just taken. Username: ".to_string(),
                    }).await;
                    Some(SessionState::NeedUsername)
                }
                Err(e) => {
                    eprintln!("Could not create account '{username}': {e}");
                    send(writer, GatewayMsg::Output {
                        client_id,
                        text: "Could not create the account. Please try again later.\nUsername: ".to_string(),
                    }).await;
                    Some(SessionState::NeedUsername)
                }
            }
        }
    };
    match next {
        Some(s) => { sessions.insert(client_id, s); }
        None    => { sessions.remove(&client_id); }
    }
}

async fn on_char_select(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(a)) => a,
        other => {
            if let Err(e) = other {
                eprintln!("Could not load account '{account_id}': {e}");
            }
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    let lower = input.to_lowercase();

    if lower == "n" {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Character name (letters A–Z only, 3–24 chars): ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft: None });
    }

    if lower == "d" {
        if account.characters.is_empty() {
            let text = format!("You have no characters to delete.\n{}", char_select_screen(&account, state));
            send(writer, GatewayMsg::Output { client_id, text }).await;
            return Some(SessionState::CharacterSelect { account_id });
        }
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Delete which character? Type its number, or press Enter to go back: ".to_string(),
        }).await;
        return Some(SessionState::DeleteWhich { account_id });
    }
    if let Some(rest) = lower.strip_prefix("d ") {
        return on_delete_which(client_id, rest.trim().to_string(), account_id, state, writer).await;
    }

    if let Ok(num) = lower.parse::<usize>() {
        if num >= 1 && num <= account.characters.len() {
            let char_ref = account.characters[num - 1].clone();
            if !character_belongs_to(Path::new(CHARS_DIR), &char_ref.id, &account_id) {
                eprintln!("Account '{account_id}' lists '{}', whose character file is missing or not theirs", char_ref.id);
                let text = format!("That character is not available.\n{}", char_select_screen(&account, state));
                send(writer, GatewayMsg::Output { client_id, text }).await;
                return Some(SessionState::CharacterSelect { account_id });
            }
            let takeover = state.client_for_character(&char_ref.id).is_some();
            match restore_character(client_id, &char_ref.id, state, sessions, writer, false).await {
                Ok(s) => {
                    if !takeover {
                        report_login(client_id, state);
                    }
                    send(writer, GatewayMsg::Authenticated {
                        client_id,
                        character_id: char_ref.id,
                    }).await;
                    return Some(s);
                }
                Err(msg) => {
                    let text = format!("{msg}\n{}", char_select_screen(&account, state));
                    send(writer, GatewayMsg::Output { client_id, text }).await;
                    return Some(SessionState::CharacterSelect { account_id });
                }
            }
        }
    }

    let text = format!("Invalid choice.\n\n{}", char_select_screen(&account, state));
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::CharacterSelect { account_id })
}

/// The character a number on the character list stands for.
fn character_by_number<'a>(account: &'a AccountFile, input: &str) -> Option<&'a CharacterRef> {
    let n = input.trim().parse::<usize>().ok()?;
    account.characters.get(n.checked_sub(1)?)
}

/// Back to the character list with a note, or to the login if the account is unreadable.
async fn back_to_select(
    client_id:  u32,
    note:       &str,
    account_id: String,
    state:      &GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(account)) => {
            let text = format!("{note}{}", char_select_screen(&account, state));
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id })
        }
        _ => {
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            Some(SessionState::NeedUsername)
        }
    }
}

async fn on_delete_which(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = load_account(Path::new(ACCOUNTS_DIR), &account_id).ok().flatten();
    let Some(character) = account.as_ref().and_then(|a| character_by_number(a, &input)).cloned() else {
        let note = if input.trim().is_empty() { "" } else { "Invalid choice.\n" };
        return back_to_select(client_id, note, account_id, state, writer).await;
    };
    send(writer, GatewayMsg::Output {
        client_id,
        text: format!(
            "{{R}}Delete {name} permanently?{{/}}\n\
             {name}, everything they carry and every item bound to them will be destroyed.\n\
             {{R}}This cannot be undone.{{/}} The name {name} will become available to other players.\n\
             Type {{W}}{name}{{/}} to confirm, or anything else to keep them: ",
            name = character.name,
        ),
    }).await;
    Some(SessionState::DeleteConfirm { account_id, character })
}

async fn on_delete_confirm(
    client_id:  u32,
    input:      String,
    account_id: String,
    character:  CharacterRef,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if let Some(note) = delete_refusal(&input, &character, state) {
        return back_to_select(client_id, &note, account_id, state, writer).await;
    }
    let deleted = delete_character(
        Path::new(ACCOUNTS_DIR), Path::new(CHARS_DIR), Path::new(PLAYERS_DIR), &account_id, &character.id,
    );
    if let Err(e) = deleted {
        eprintln!("Could not delete character '{}': {e}", character.id);
        let note = if e.kind() == std::io::ErrorKind::PermissionDenied {
            "That character is not available.\n"
        } else {
            "The character could not be deleted. Please contact an admin.\n"
        };
        return back_to_select(client_id, note, account_id, state, writer).await;
    }
    let destroyed = purge_bound(&character.id, state);
    state.forget_character(&character.id);
    eprintln!("Character '{}' deleted by account '{account_id}'; {destroyed} bound item(s) destroyed", character.id);
    let note = format!("{} has been deleted.\n", character.name);
    back_to_select(client_id, &note, account_id, state, writer).await
}

/// Why a confirmed delete must not go ahead, if it must not.
fn delete_refusal(input: &str, character: &CharacterRef, state: &GameState) -> Option<String> {
    if input.trim().to_lowercase() != character.name.to_lowercase() {
        return Some("Not deleted.\n".to_string());
    }
    // Deleting the files under a live session would let its next save bring them back.
    if state.client_for_character(&character.id).is_some() {
        return Some(format!("{} is logged in on another connection. Quit that session first.\n", character.name));
    }
    None
}

/// Destroys every item bound to `owner`, online and in saved characters. Run on
/// delete, and again when a new character takes the id: a new character owns
/// nothing yet, so this also catches items a crash or a failed write left behind.
fn purge_bound(owner: &str, state: &mut GameState) -> usize {
    let purge = remove_bound_from_saves(Path::new(PLAYERS_DIR), owner);
    for file in &purge.failed {
        eprintln!("Could not check {file} for items bound to '{owner}'");
    }
    state.remove_bound(owner) + purge.removed
}

async fn on_char_name(
    client_id:  u32,
    input:      String,
    account_id: String,
    draft:      Option<Box<Draft>>,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_char_name(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Name must be 3–24 letters (A–Z) only. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft });
    }
    if character_name_taken(Path::new(CHARS_DIR), &input.to_lowercase()) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "That name is taken. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft });
    }
    let draft = named_draft(draft, input);
    let text = format!("\n{}", draft.screen(&state.creation, &state.world.object_registry));
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::Creating { account_id, draft })
}

async fn on_creating(
    client_id:  u32,
    input:      String,
    account_id: String,
    mut draft:  Box<Draft>,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    match draft.input(&input, &state.creation, &state.world.object_registry) {
        Outcome::Continue(text) => {
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::Creating { account_id, draft })
        }
        Outcome::Cancel => {
            let text = match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
                Ok(Some(account)) => format!("Character not created.\n{}", char_select_screen(&account, state)),
                _                 => ACCOUNT_UNREADABLE.to_string(),
            };
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id })
        }
        Outcome::Finish => finish_character(client_id, account_id, *draft, state, sessions, writer).await,
    }
}

async fn finish_character(
    client_id:  u32,
    account_id: String,
    draft:      Draft,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let input = draft.name.clone();
    let char_id = input.to_lowercase();
    // Someone else may have taken the name while this player was choosing.
    if character_name_taken(Path::new(CHARS_DIR), &char_id) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "That name was taken while you were choosing. Pick another name: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft: Some(Box::new(draft)) });
    }
    let profession = draft.profession.map(|n| state.creation.professions[n].clone());

    let is_first_character = std::fs::read_dir(Path::new(CHARS_DIR))
        .map(|mut d| d.next().is_none())
        .unwrap_or(true);
    let permissions: HashSet<Permission> = if is_first_character {
        [Permission::Player, Permission::Admin].into()
    } else {
        [Permission::Player].into()
    };

    match retire_player_files(Path::new(PLAYERS_DIR), &char_id) {
        Ok(moved) => for p in moved {
            eprintln!("Moved leftover player file for new character '{char_id}' to {}", p.display());
        },
        Err(e) => eprintln!("Could not move leftover player files for '{char_id}': {e}"),
    }
    let leftover = purge_bound(&char_id, state);
    if leftover > 0 {
        eprintln!("Destroyed {leftover} leftover item(s) bound to an earlier '{char_id}'");
    }

    write_character(Path::new(CHARS_DIR), &CharacterFile {
        id:            char_id.clone(),
        account_id:    account_id.clone(),
        name:          input.clone(),
        home_location: None,
        permissions,
        faction:       Faction::default(),
        profession:    profession.as_ref().map(|p| p.id.clone()),
        appearance:    Some(draft.appearance.clone()),
    }).unwrap_or_else(|e| eprintln!("Could not write character: {e}"));

    match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(mut account)) => {
            account.characters.push(CharacterRef { id: char_id.clone(), name: input.clone() });
            write_account(Path::new(ACCOUNTS_DIR), &account)
                .unwrap_or_else(|e| eprintln!("Could not update account: {e}"));
        }
        Ok(None) => eprintln!("Account '{account_id}' vanished while creating character '{char_id}'"),
        Err(e)   => eprintln!("Could not update account '{account_id}': {e}"),
    }

    let welcome_suffix = if is_first_character {
        " (Admin access granted — you are the first player.)"
    } else {
        ""
    };
    let arrival = profession.as_ref().map_or(String::new(), |p| format!("{{y}}{}{{/}}\n", p.arrival_note));
    send(writer, GatewayMsg::Output {
        client_id,
        text: format!(
            "Welcome to RustMud, {input}!{welcome_suffix} Type 'help' for commands.\n\n{arrival}\
             The pod's display blinks: your belongings are waiting in your locker in Cargo Bay 3, east of here.\n\n"
        ),
    }).await;

    match restore_character(client_id, &char_id, state, sessions, writer, true).await {
        Ok(s) => {
            report_login(client_id, state);
            state.outfit_new_character(client_id, &draft);
            rustmud::describe::ensure_description(state, client_id);
            save_player(client_id, &char_id, state);
            send(writer, GatewayMsg::Authenticated { client_id, character_id: char_id }).await;
            Some(s)
        }
        Err(msg) => {
            send(writer, GatewayMsg::Output { client_id, text: msg }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            None
        }
    }
}

async fn on_command(
    client_id:    u32,
    input:        String,
    account_id:   String,
    character_id: String,
    permissions:  HashSet<Permission>,
    state:        &mut GameState,
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:    &tokio::sync::mpsc::Sender<Signal>,
) -> Option<SessionState> {
    if let Some(text) = rustmud::describe::edit_input(state, client_id, &input) {
        let text = state.page(client_id, text);
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id, permissions });
    }
    if let Some(text) = state.more_input(client_id, &input) {
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id, permissions });
    }
    let text = match parse(&input) {
        Ok(Command::Shutdown) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is shutting down. Goodbye! ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::Shutdown).await;
                "Shutdown signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::Reboot) => {
            if !has_perm(&permissions, Permission::Dev) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is rebooting. Hold tight... ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::Reboot).await;
                "Reboot signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::RebootRefresh) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is rebooting with a player reset. ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::RebootRefresh).await;
                "Reboot refresh signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::EventLog(count)) => format!("{}\n{{c}}>{{/}} ", event_log(count, &permissions, state)),
        Ok(Command::Teleport(loc)) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = teleport(loc, client_id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
        }
        Ok(cmd @ (Command::OFind(_) | Command::MobGen(_) | Command::AreaInfo)) => {
            let output = builder_report(cmd, &permissions, client_id, state);
            format!("{output}\n{{c}}>{{/}} ")
        }
        Ok(Command::Quit) => {
            let (output, _) = execute(Command::Quit, client_id, state);
            send_outbox(state, writer).await;
            send(writer, GatewayMsg::Output { client_id, text: output }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            save_player(client_id, &character_id, state);
            state.remove_player(client_id);
            return None;
        }
        Ok(cmd) => {
            let (output, keep_playing) = execute(cmd, client_id, state);
            send_outbox(state, writer).await;
            if !keep_playing {
                send(writer, GatewayMsg::Output { client_id, text: output }).await;
                send(writer, GatewayMsg::Disconnect { client_id }).await;
                save_player(client_id, &character_id, state);
                state.remove_player(client_id);
                return None;
            }
            let prompt = if state.editing.contains_key(&client_id) { rustmud::describe::EDIT_PROMPT } else { "{c}>{/} " };
            format!("{output}\n{prompt}")
        }
        Err(e) => format!("{e}\n\n{{c}}>{{/}} "),
    };
    let text = state.page(client_id, text);
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::Playing { account_id, character_id, permissions })
}

// ---------------------------------------------------------------------------
// Character restore
// ---------------------------------------------------------------------------

async fn restore_character(
    client_id:    u32,
    character_id: &str,
    state:        &mut GameState,
    sessions:     &mut HashMap<u32, SessionState>,
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    is_new:       bool,
) -> Result<SessionState, String> {
    let char_file    = load_character(Path::new(CHARS_DIR), character_id);
    let display_name = char_file.as_ref().map(|f| f.name.as_str()).unwrap_or(character_id);
    let account_id   = char_file.as_ref().map(|f| f.account_id.clone()).unwrap_or_default();
    let permissions  = char_file.as_ref()
        .map(|f| f.permissions.clone())
        .unwrap_or_else(|| [Permission::Player].into());

    // Already online on another connection: take that session over. Loading a
    // second copy from disk would let the two copies duplicate items.
    let online_elsewhere = if is_new {
        None
    } else {
        state.client_for_character(character_id).filter(|&old| old != client_id)
    };
    if let Some(old) = online_elsewhere {
        if !state.transfer_player(old, client_id) {
            eprintln!("Could not take over {character_id} from client {old} for client {client_id}");
            return Err("That character is already online and could not be taken over. Try again shortly.\n".to_string());
        }
        sessions.remove(&old);
        if let Some(p) = state.players.get_mut(&client_id) {
            p.is_admin = has_perm(&permissions, Permission::Admin);
            p.faction  = char_file.as_ref().map(|f| f.faction).unwrap_or_default();
        }
        send(writer, GatewayMsg::Output {
            client_id: old,
            text: "\nYour character has been logged in from another connection. Goodbye.\n".to_string(),
        }).await;
        send(writer, GatewayMsg::Disconnect { client_id: old }).await;
        eprintln!("Character {character_id} taken over by client {client_id} from client {old}");
        let loc_desc = describe_location(client_id, state);
        let text = format!(
            "Reconnected, {display_name}. Your other connection has been closed.\n\n{loc_desc}\n{{c}}>{{/}} "
        );
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Ok(SessionState::Playing { account_id, character_id: character_id.to_string(), permissions });
    }

    // A new character never inherits a player file left over from a deleted
    // character of the same name. For existing characters, refuse rather than
    // start fresh when nothing is readable: playing on would overwrite the record.
    let mut restore_note = String::new();
    let player_save = if is_new {
        None
    } else {
        match load_player_with_fallback(Path::new(PLAYERS_DIR), character_id) {
            Ok(PlayerLoad::New)        => None,
            Ok(PlayerLoad::Loaded(cs)) => Some(cs),
            Ok(PlayerLoad::FromBackup { save: cs, main_error }) => {
                match main_error {
                    Some(e) => {
                        eprintln!("Player record for {character_id} is damaged ({e}); restored from backup.");
                        match quarantine_player_save(Path::new(PLAYERS_DIR), character_id) {
                            Ok(dest) => eprintln!("Damaged record moved to {}", dest.display()),
                            Err(qe)  => eprintln!("Could not move damaged record aside: {qe}"),
                        }
                    }
                    None => eprintln!("Player record for {character_id} is missing; restored from backup."),
                }
                restore_note = "{Y}Your character record was damaged and has been restored \
                                from the most recent backup. Some recent progress may be lost.{/}\n\n"
                    .to_string();
                Some(cs)
            }
            Err(e) => {
                eprintln!("Could not load player record for {character_id} or its backup: {e}");
                return Err("Your character record could not be loaded. Please contact an admin.\n".to_string());
            }
        }
    };

    let (location, health, max_health) = match &player_save {
        Some(cs) => {
            let loc = if location_exists(cs.location, &state.world) { cs.location } else { start_loc() };
            (loc, cs.health, cs.max_health)
        }
        None => (start_loc(), 100, 100),
    };

    state.more.remove(&client_id);
    state.add_player(client_id, character_id, display_name, location);

    if let Some(cs) = &player_save {
        state.restore_saved(client_id, cs);
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.core.health     = health;
        p.core.max_health = max_health;
        p.is_admin        = has_perm(&permissions, Permission::Admin);
        p.faction         = char_file.as_ref().map(|f| f.faction).unwrap_or_default();
        p.profession      = char_file.as_ref().and_then(|f| f.profession.clone());
        p.appearance      = char_file.as_ref().and_then(|f| f.appearance.clone());
    }
    if !is_new {
        rustmud::describe::ensure_description(state, client_id);
    }

    let loc_desc = describe_location(client_id, state);
    let text = if is_new {
        format!("{loc_desc}\n{{c}}>{{/}} ")
    } else {
        format!("{restore_note}Welcome back, {display_name}!\n\n{loc_desc}\n{{c}}>{{/}} ")
    };
    send(writer, GatewayMsg::Output { client_id, text }).await;

    Ok(SessionState::Playing { account_id, character_id: character_id.to_string(), permissions })
}

fn location_exists(loc: PlayerLocation, world: &World) -> bool {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).is_some()
        }
        PlayerLocation::Room { room_id } => world.get_room(room_id).is_some(),
    }
}

// ---------------------------------------------------------------------------
// Character-select screen
// ---------------------------------------------------------------------------

fn char_select_screen(account: &AccountFile, state: &GameState) -> String {
    let mut out = format!("\nWelcome, {}!\n\n-- Characters --\n", account.username);
    if account.characters.is_empty() {
        out.push_str("  (no characters yet)\n");
    } else {
        for (i, cr) in account.characters.iter().enumerate() {
            let location_name = match load_player_with_fallback(Path::new(PLAYERS_DIR), &cr.id) {
                Ok(PlayerLoad::Loaded(cs)) | Ok(PlayerLoad::FromBackup { save: cs, .. }) =>
                    location_display_name(cs.location, &state.world),
                Ok(PlayerLoad::New) => "The Beginning".to_string(),
                Err(_)              => "(record unreadable)".to_string(),
            };
            out.push_str(&format!("  {}. {} — {}\n", i + 1, cr.name, location_name));
        }
    }
    out.push_str("\n  N. New character\n");
    if !account.characters.is_empty() {
        out.push_str("  D. Delete a character\n");
    }
    out.push_str("\nChoose: ");
    out
}

fn location_display_name(loc: PlayerLocation, world: &World) -> String {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "The Beginning".to_string())
        }
        PlayerLocation::Room { room_id } => {
            world.get_room(room_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "The Beginning".to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// ofind
// ---------------------------------------------------------------------------

/// One entry per copy of `id` in `objects`, at any depth: " x3" for a
/// stack, " (in bag)" naming the container that holds it.
fn count_in_objects(objects: &[rustmud::world::ObjectInstance], id: &str) -> Vec<String> {
    fn walk(objects: &[rustmud::world::ObjectInstance], id: &str, inside: Option<&str>, hits: &mut Vec<String>) {
        for obj in objects {
            if obj.template_id == id {
                let qty = if obj.quantity > 1 { format!(" x{}", obj.quantity) } else { String::new() };
                hits.push(match inside {
                    Some(c) => format!("{qty} (in {c})"),
                    None    => qty,
                });
            }
            walk(&obj.contents, id, Some(&obj.template_id), hits);
        }
    }
    let mut hits = Vec::new();
    walk(objects, id, None, &mut hits);
    hits
}

/// What one character holds of `id`: carried, in their locker, and worn.
fn holder_lines(name: &str, inventory: &[rustmud::world::ObjectInstance], locker: &[rustmud::world::ObjectInstance],
                equipment: &rustmud::mob::Equipment, id: &str) -> Vec<String> {
    let mut lines: Vec<String> = count_in_objects(inventory, id).into_iter()
        .map(|h| format!("    {:<16} inventory{}", name, h))
        .collect();
    lines.extend(count_in_objects(locker, id).into_iter().map(|h| format!("    {:<16} locker{}", name, h)));
    for slot in rustmud::world::object::EquipSlot::all() {
        if let Some(obj) = equipment.slot(slot) {
            for h in count_in_objects(std::slice::from_ref(obj), id) {
                lines.push(format!("    {:<16} equipment [{}]{}", name, slot.label(), h));
            }
        }
    }
    lines
}

fn cmd_ofind(id: &str, state: &GameState) -> String {
    let short = state.world.object_registry.get(id)
        .map(|t| t.short.as_str())
        .unwrap_or("(unregistered template)");

    let mut out = format!("{{Y}}ofind: {id}{{/}}  \"{short}\"\n\n");

    // --- Area floors ---
    let mut floor_lines: Vec<String> = Vec::new();
    for zone in state.world.zones() {
        for area in zone.areas() {
            let hits = count_in_objects(&area.objects, id);
            for h in hits {
                floor_lines.push(format!(
                    "    area {},{},{}  {}{}",
                    zone.coord.q, zone.coord.r, area.id, area.name, h
                ));
            }
        }
    }
    for (&room_id, room) in state.world.rooms() {
        let hits = count_in_objects(&room.objects, id);
        for h in hits {
            let label = if room.breadcrumb_building.is_empty() {
                room.name.clone()
            } else {
                format!("{} — {}", room.name, room.breadcrumb_building)
            };
            floor_lines.push(format!("    room {:<6}  {}{}", room_id, label, h));
        }
    }
    floor_lines.sort();
    if !floor_lines.is_empty() {
        out.push_str("  Floors\n");
        for l in &floor_lines { out.push_str(l); out.push('\n'); }
        out.push('\n');
    }

    // --- Online players ---
    let mut online_lines: Vec<String> = Vec::new();
    for player in state.players.values() {
        let name = capitalize(&player.character_id);
        online_lines.extend(holder_lines(&name, &player.inventory, &player.locker, &player.equipment, id));
    }
    online_lines.sort();
    if !online_lines.is_empty() {
        out.push_str("  Online\n");
        for l in &online_lines { out.push_str(l); out.push('\n'); }
        out.push('\n');
    }

    // --- Offline players ---
    let online_ids: std::collections::HashSet<&str> = state.players.values()
        .map(|p| p.character_id.as_str())
        .collect();
    let mut offline_lines: Vec<String> = Vec::new();
    let (player_saves, unreadable) = load_all_player_saves(Path::new(PLAYERS_DIR));
    for bad_id in unreadable.iter().filter(|id| !online_ids.contains(id.as_str())) {
        offline_lines.push(format!("    {:<16} (record unreadable)", capitalize(bad_id)));
    }
    for (char_id, cs) in &player_saves {
        if online_ids.contains(char_id.as_str()) { continue; }
        let name = capitalize(char_id);
        offline_lines.extend(holder_lines(&name, &cs.inventory, &cs.locker, &cs.equipment, id));
    }
    offline_lines.sort();
    if !offline_lines.is_empty() {
        out.push_str("  Offline\n");
        for l in &offline_lines { out.push_str(l); out.push('\n'); }
        out.push('\n');
    }

    // --- NPCs ---
    let empty: [rustmud::world::ObjectInstance; 0] = [];
    let mut npc_lines: Vec<String> = Vec::new();
    for npc in &state.npcs {
        let name = state.world.npc_templates.get(&npc.id).map_or(npc.id.clone(), |t| t.name.clone());
        npc_lines.extend(holder_lines(&name, &empty, &empty, &npc.equipment, id));
    }
    npc_lines.sort();
    if !npc_lines.is_empty() {
        out.push_str("  NPCs\n");
        for l in &npc_lines { out.push_str(l); out.push('\n'); }
        out.push('\n');
    }

    let total: usize = floor_lines.len() + online_lines.len() + offline_lines.len() + npc_lines.len();
    if total == 0 {
        out.push_str("  No instances found.\n");
    } else {
        out.push_str(&format!("  {} instance{} total\n", total, if total == 1 { "" } else { "s" }));
    }

    out
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None    => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

fn builder_report(cmd: Command, permissions: &HashSet<Permission>, client_id: u32, state: &GameState) -> String {
    if !has_perm(permissions, Permission::Admin) && !has_perm(permissions, Permission::Builder) {
        return "Permission denied.\n".to_string();
    }
    match cmd {
        Command::OFind(id)      => cmd_ofind(&id, state),
        Command::MobGen(coords) => cmd_mobgen(coords, client_id, state),
        Command::AreaInfo       => area_info(client_id, state),
        _                       => String::new(),
    }
}

fn cmd_mobgen(coords: Option<(i32, i32, u32)>, client_id: u32, state: &GameState) -> String {
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    let area_ref = match coords {
        Some((q, r, area_id)) => AreaRef { zone: HexCoord::new(q, r), area_id },
        None => {
            let loc = match state.players.get(&client_id) {
                Some(p) => p.core.location,
                None    => return "You are not in the world.\n".to_string(),
            };
            match loc.as_area_ref() {
                Some(r) => r,
                None    => return "mobgen only works in an outdoor area (not inside a room).\n".to_string(),
            }
        }
    };

    let zone = match state.world.get_zone(area_ref.zone) {
        Some(z) => z,
        None    => return format!("No zone at ({}, {}).\n", area_ref.zone.q, area_ref.zone.r),
    };
    let area = match zone.get_area(area_ref.area_id) {
        Some(a) => a,
        None    => return format!("No area {} in zone ({}, {}).\n", area_ref.area_id, area_ref.zone.q, area_ref.zone.r),
    };

    let ctx   = mob_gen::build_context(zone, area, &state.world.mob_registry, &state.monsters);
    let mut rng = StdRng::from_entropy();

    // Show the formula chance even though we always generate.
    let density   = 1.0f32 - (ctx.existing_count as f32 / 5.0);
    let coherence = ctx.coherence as f32 / 100.0;
    let visit     = 1.0f32 / (ctx.visit_count as f32).sqrt().max(1.0);
    let chance    = 0.50 * density * coherence * visit;

    let tmpl = mob_gen::generate(&ctx, &mut rng);
    let id   = mob_gen::unique_id(&tmpl.id, &state.world.mob_registry);

    let mut out = String::new();
    out.push_str(&format!("=== MOBGEN DRY RUN — {} [area {}] ===\n", area.name, area_ref.area_id));
    out.push_str(&format!("Formula chance: {:.1}%  |  Coherence: {}  |  Visits: {}  |  Existing types: {}\n\n",
        chance * 100.0, ctx.coherence, ctx.visit_count, ctx.existing_count));
    out.push_str(&format!("ID:           {id}\n"));
    out.push_str(&format!("Tier:         {:?}\n", tmpl.food_chain_tier));
    out.push_str(&format!("Names:        {}\n", tmpl.names.join(", ")));
    out.push_str(&format!("Short:        {}\n", tmpl.short));
    out.push_str(&format!("Room look:    {}\n", tmpl.room_look));
    out.push_str(&format!("Description:  {}\n\n", tmpl.description));
    out.push_str(&format!("Health:       {} – {}\n", tmpl.health_min, tmpl.health_max));
    out.push_str(&format!("Attack:       {}  Defense: {}\n", tmpl.combat.attack, tmpl.combat.defense));
    out.push_str(&format!("Damage:       {} – {}  ({:?})\n", tmpl.combat.damage_min, tmpl.combat.damage_max, tmpl.combat.attack_type));
    out.push_str(&format!("XP value:     {}\n", tmpl.combat.xp_value));
    if !tmpl.combat.resistances.is_empty() {
        out.push_str(&format!("Resists:      {:?}\n", tmpl.combat.resistances));
    }
    if !tmpl.combat.immunities.is_empty() {
        out.push_str(&format!("Immune:       {:?}\n", tmpl.combat.immunities));
    }
    out.push('\n');
    let flags: Vec<&str> = [
        tmpl.stationary.then_some("stationary"),
        tmpl.wanders.then_some("wanders"),
        tmpl.aggressive.then_some("aggressive"),
        tmpl.follows_aggressive.then_some("follows-aggressive"),
        tmpl.calls_for_help.then_some("calls-for-help"),
    ].into_iter().flatten().collect();
    out.push_str(&format!("Flags:        {}\n", if flags.is_empty() { "none".to_string() } else { flags.join(", ") }));
    out.push_str(&format!("Detect range: {}  Flee at: {}%  Respawn: {}s\n\n",
        tmpl.detection_range, tmpl.flee_threshold, tmpl.respawn_secs));
    out.push_str(&format!("Loot chance:  {}%\n", tmpl.chance_of_loot));
    out.push_str("Loot table:\n");
    for entry in &tmpl.loot_table {
        out.push_str(&format!("  {:30} {:3}%  qty {}-{}\n",
            entry.template_id, entry.chance, entry.qty_min, entry.qty_max));
    }
    out.push_str("\n(DRY RUN — nothing was added to the world)\n");
    out
}

// ---------------------------------------------------------------------------
// Save helpers
// ---------------------------------------------------------------------------

fn do_save(
    state:    &GameState,
    sessions: &HashMap<u32, SessionState>,
    save:     &mut WorldSave,
    use_home: bool,
) {
    for (client_id, session) in sessions {
        if let SessionState::Playing { character_id, .. } = session {
            if use_home {
                if let Some(s) = state.snapshot_character_at_home(*client_id, home_loc_for(character_id)) {
                    write_player_save(Path::new(PLAYERS_DIR), character_id, &s)
                        .unwrap_or_else(|e| eprintln!("Save failed for {character_id}: {e}"));
                }
            } else {
                save_player(*client_id, character_id, state);
            }
        }
    }
    write_save(state, save);
}

fn save_player(client_id: u32, character_id: &str, state: &GameState) {
    if let Some(s) = state.snapshot_character(client_id) {
        write_player_save(Path::new(PLAYERS_DIR), character_id, &s)
            .unwrap_or_else(|e| eprintln!("Save failed for {character_id}: {e}"));
    }
}

fn write_save(state: &GameState, save: &mut WorldSave) {
    state.capture_world(save);
    write_world_save(save, Path::new(SAVE_PATH))
        .unwrap_or_else(|e| eprintln!("Save failed: {e}"));
    flush_room_id_sequence(Path::new("data"), &state.world)
        .unwrap_or_else(|e| eprintln!("Room ID flush failed: {e}"));
}

fn home_loc_for(character_id: &str) -> PlayerLocation {
    load_character(Path::new(CHARS_DIR), character_id)
        .and_then(|c| c.home_location)
        .unwrap_or_else(start_loc)
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// `quit` closes the connection at any login or creation prompt. It cannot be
/// a password (8 characters minimum). It is left alone while playing (the
/// game's own `quit` runs) and while the player writes about an item, where
/// it may be part of what they wrote.
fn quits_before_playing(current: &SessionState, input: &str, cfg: &CreationConfig) -> bool {
    let writing = matches!(current, SessionState::Creating { draft, .. } if draft.is_writing(cfg));
    input.trim().eq_ignore_ascii_case("quit") && !writing && !matches!(current, SessionState::Playing { .. })
}

// ASCII only: a Cyrillic "А" looks exactly like a Latin "A", so any Unicode
// letter would let one player pass as another under a different save file.
fn is_valid_username(s: &str) -> bool {
    (3..=24).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric()) && !s.eq_ignore_ascii_case("quit")
}

fn is_valid_char_name(s: &str) -> bool {
    (3..=24).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphabetic()) && !s.eq_ignore_ascii_case("quit")
}

/// The draft a name applies to: a new one, or the kept draft of a player
/// whose first choice of name was taken, which goes straight back to its summary.
fn named_draft(draft: Option<Box<Draft>>, name: String) -> Box<Draft> {
    match draft {
        Some(mut d) => {
            d.name = name;
            d
        }
        None => Box::new(Draft::new(name)),
    }
}

// ---------------------------------------------------------------------------
// Wire helper
// ---------------------------------------------------------------------------

async fn send(writer: &mut tokio::net::unix::OwnedWriteHalf, msg: GatewayMsg) {
    let mut line = serde_json::to_string(&msg).unwrap();
    line.push('\n');
    let _ = writer.write_all(line.as_bytes()).await;
}

/// Sends every GMCP message due; the gateway drops those a client did not ask for.
async fn send_gmcp(state: &mut GameState, writer: &mut tokio::net::unix::OwnedWriteHalf) {
    for (client_id, message, data) in state.take_gmcp() {
        send(writer, GatewayMsg::Gmcp { client_id, message, data }).await;
    }
}

/// Runs queued AI calls in the background; each reply comes back on the
/// channel the main loop listens to.
struct AiRunner {
    client: reqwest::Client,
    cfg:    Arc<AiConfig>,
    counts: Arc<Mutex<DailyCounts>>,
}

impl AiRunner {
    fn new(cfg: AiConfig) -> Self {
        AiRunner { client: reqwest::Client::new(), cfg: Arc::new(cfg), counts: Arc::default() }
    }

    fn start(&self, state: &mut GameState, tx: &tokio::sync::mpsc::Sender<AiReply>) {
        for req in std::mem::take(&mut state.ai_queue) {
            let (client, cfg, counts, tx) = (self.client.clone(), self.cfg.clone(), self.counts.clone(), tx.clone());
            tokio::spawn(async move {
                let reply = rustmud::ai::call(&client, &cfg, &counts, req).await;
                let _ = tx.send(reply).await;
            });
        }
    }
}

/// Only a player choosing to enter the game is a login. A game restart
/// re-attaches players who never left, and a takeover moves a live session.
fn report_login(client_id: u32, state: &mut GameState) {
    if let Some(place) = state.players.get(&client_id).map(|p| p.core.location) {
        let login = rustmud::events::Event::player(rustmud::events::EventKind::Login, client_id, place);
        rustmud::events::happened(state, [login]);
    }
}

fn event_log(count: usize, permissions: &HashSet<Permission>, state: &GameState) -> String {
    if has_perm(permissions, Permission::Admin) {
        rustmud::events::log_report(state, count)
    } else {
        "Permission denied.\n".to_string()
    }
}

/// Delivers any messages a command queued for players other than the actor
/// (comms channels, room broadcasts) and clears the queue.
async fn send_outbox(state: &mut GameState, writer: &mut tokio::net::unix::OwnedWriteHalf) {
    for (client_id, text) in state.take_outbox() {
        send(writer, GatewayMsg::Output { client_id, text }).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustmud::creation::Step;

    #[test]
    fn ofind_looks_inside_worn_containers() {
        let mut state = GameState::new(World::new());
        state.add_player(1, "zzofindtest", "Zzofindtest", PlayerLocation::room(1));
        let mut pack = rustmud::world::ObjectInstance::new("pack");
        pack.contents.push(rustmud::world::ObjectInstance::new("pistol"));
        state.players.get_mut(&1).unwrap().equipment.back = Some(pack);
        let out = cmd_ofind("pistol", &state);
        assert!(out.contains("Zzofindtest      equipment [back] (in pack)"), "{out}");
        assert!(cmd_ofind("pack", &state).contains("Zzofindtest      equipment [back]\n"));
        let mut bag = rustmud::world::ObjectInstance::new("bag");
        bag.contents.push(rustmud::world::ObjectInstance::new("pistol"));
        state.players.get_mut(&1).unwrap().locker.push(bag);
        let out = cmd_ofind("pistol", &state);
        assert!(out.contains("Zzofindtest      locker (in bag)"), "lockers, at any depth: {out}");
        let mut npc_gear = rustmud::mob::Equipment::default();
        npc_gear.waist = Some(rustmud::world::ObjectInstance::new("pistol"));
        state.npcs.push(rustmud::npcs::NpcInstance { id: "priya".into(), location: PlayerLocation::room(10), equipment: npc_gear });
        assert!(cmd_ofind("pistol", &state).contains("  NPCs\n    priya            equipment [waist]"), "NPC gear");
    }

    #[tokio::test]
    async fn the_ai_runner_sends_every_queued_request_back_as_a_reply() {
        let runner = AiRunner::new(AiConfig::default());
        let mut state = GameState::new(World::new());
        for character_id in ["a", "b"] {
            state.ai_queue.push(rustmud::ai::AiRequest {
                use_name: "missing".into(), client_id: 1, character_id: character_id.into(),
                purpose: rustmud::ai::Purpose::InitialDescription, system: String::new(), user: String::new(),
            });
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        runner.start(&mut state, &tx);
        assert!(state.ai_queue.is_empty());
        let mut got = [rx.recv().await.unwrap(), rx.recv().await.unwrap()];
        got.sort_by(|x, y| x.character_id.cmp(&y.character_id));
        assert_eq!(got[0].character_id, "a");
        assert_eq!(got[1].result, Err("use not configured".to_string()), "no network call for an unknown use");
    }

    #[test]
    fn quit_leaves_from_any_login_prompt() {
        for state in [
            SessionState::NeedUsername,
            SessionState::NeedPassword { username: "a".into(), failures: 0 },
            SessionState::CharacterSelect { account_id: "a".into() },
            SessionState::Creating { account_id: "a".into(), draft: Box::new(Draft::new("Ann")) },
        ] {
            assert!(quits_before_playing(&state, " QUIT ", &CreationConfig::default()));
            assert!(!quits_before_playing(&state, "quitter", &CreationConfig::default()));
        }
    }

    #[test]
    fn quit_while_describing_an_item_is_part_of_the_answer() {
        let mut draft = Draft::new("Ann");
        draft.step = Step::Describe(0);
        let writing = SessionState::Creating { account_id: "a".into(), draft: Box::new(draft) };
        assert!(!quits_before_playing(&writing, "quit", &CreationConfig::default()));
    }

    fn account_with(names: &[&str]) -> AccountFile {
        let mut a: AccountFile = serde_json::from_str(r#"{"username":"a","password_hash":"x"}"#).unwrap();
        a.characters = names.iter().map(|n| CharacterRef { id: n.to_lowercase(), name: n.to_string() }).collect();
        a
    }

    #[test]
    fn delete_picks_the_character_by_its_list_number() {
        let account = account_with(&["Ann", "Bo"]);
        assert_eq!(character_by_number(&account, " 2 ").map(|c| c.id.as_str()), Some("bo"));
        for bad in ["0", "3", "", "x", "-1"] {
            assert!(character_by_number(&account, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn delete_is_offered_only_when_there_is_a_character() {
        let state = state_with_player();
        assert!(char_select_screen(&account_with(&["Ann"]), &state).contains("D. Delete a character"));
        assert!(!char_select_screen(&account_with(&[]), &state).contains("Delete"));
    }

    #[test]
    fn quit_is_not_a_name() {
        assert!(!is_valid_username("Quit") && !is_valid_char_name("QUIT"));
        assert!(is_valid_username("quitter") && is_valid_char_name("Quinn"));
    }

    #[test]
    fn names_are_ascii_so_lookalikes_cannot_pass() {
        assert!(is_valid_char_name("Ash") && is_valid_username("ash42"));
        assert!(!is_valid_char_name("\u{0410}sh"), "Cyrillic A");
        assert!(!is_valid_username("\u{0430}sh42"), "Cyrillic a");
        assert!(!is_valid_char_name("Zoë") && !is_valid_username("café99"));
    }

    #[test]
    fn a_kept_draft_takes_the_new_name_and_keeps_its_choices() {
        let mut kept = Draft::new("Ava");
        kept.profession = Some(2);
        kept.step = Step::Confirm;
        let d = named_draft(Some(Box::new(kept)), "Avah".into());
        assert_eq!((d.name.as_str(), d.profession, &d.step), ("Avah", Some(2), &Step::Confirm));
        let fresh = named_draft(None, "Bo".into());
        assert_eq!((fresh.name.as_str(), fresh.profession, &fresh.step), ("Bo", None, &Step::Appearance));
    }

    #[test]
    fn quit_while_playing_is_left_to_the_game() {
        let playing = SessionState::Playing {
            account_id: "a".into(), character_id: "c".into(), permissions: HashSet::new(),
        };
        assert!(!quits_before_playing(&playing, "quit", &CreationConfig::default()));
    }

    fn state_with_player() -> GameState {
        let mut world = World::new();
        let mut zone = rustmud::world::Zone::new(HexCoord::new(0, 0), "Z", "");
        zone.add_area(rustmud::world::Area { id: 1, name: "Here".to_string(), ..Default::default() });
        world.add_zone(zone);
        let mut state = GameState::new(world);
        state.add_player(1, "p", "P", PlayerLocation::area(HexCoord::new(0, 0), 1));
        state
    }

    fn cora() -> CharacterRef {
        CharacterRef { id: "c".into(), name: "Åsa".into() }
    }

    #[test]
    fn a_delete_needs_the_exact_name() {
        let state = state_with_player();
        assert_eq!(delete_refusal("Asa", &cora(), &state).as_deref(), Some("Not deleted.\n"));
        assert_eq!(delete_refusal(" åSA ", &cora(), &state), None, "case is ignored, letters beyond ASCII too");
    }

    #[test]
    fn a_character_logged_in_elsewhere_is_not_deleted() {
        let mut state = state_with_player();
        state.add_player(2, "c", "Åsa", PlayerLocation::area(HexCoord::new(0, 0), 1));
        let note = delete_refusal("Åsa", &cora(), &state).unwrap();
        assert!(note.contains("Åsa is logged in on another connection"), "{note}");
    }

    #[test]
    fn the_event_log_is_for_admins_only() {
        let mut state = state_with_player();
        state.remove_player(1);
        assert_eq!(event_log(20, &HashSet::from([Permission::Player, Permission::Builder]), &state), "Permission denied.\n");
        let out = event_log(20, &HashSet::from([Permission::Admin]), &state);
        assert!(out.contains("Last 1 of 1 log entries") && out.contains("Logout  P"), "{out}");
    }

    #[test]
    fn a_login_is_seen_by_those_nearby() {
        let mut state = state_with_player();
        state.add_player(2, "q", "Q", PlayerLocation::area(HexCoord::new(0, 0), 1));
        report_login(2, &mut state);
        assert_eq!(state.take_outbox(), vec![(1, "Q arrives.\n".to_string())]);
    }

    #[test]
    fn areainfo_is_refused_to_plain_players() {
        let state = state_with_player();
        let out = builder_report(Command::AreaInfo, &HashSet::from([Permission::Player]), 1, &state);
        assert_eq!(out, "Permission denied.\n");
    }

    #[test]
    fn areainfo_is_shown_to_builders_and_admins() {
        let state = state_with_player();
        for perm in [Permission::Builder, Permission::Admin] {
            let out = builder_report(Command::AreaInfo, &HashSet::from([perm]), 1, &state);
            assert!(out.contains("AREA INFO — Here"), "got: {out}");
        }
    }

    fn pool() -> AuthPool {
        AuthPool::new(tokio::sync::mpsc::channel(1).0)
    }

    #[test]
    fn minutes_text_rounds_up() {
        assert_eq!(minutes_text(Duration::from_secs(0)), "a minute");
        assert_eq!(minutes_text(Duration::from_secs(59)), "a minute");
        assert_eq!(minutes_text(Duration::from_secs(61)), "2 minutes");
        assert_eq!(minutes_text(Duration::from_secs(15 * 60)), "15 minutes");
    }

    #[test]
    fn cancelled_ticket_is_no_longer_live() {
        let p = pool();
        let (a, b) = (p.begin(), p.begin());
        assert!(p.is_live(a) && p.is_live(b));
        p.cancel(a);
        assert!(!p.is_live(a) && p.is_live(b));
        p.cancel_all();
        assert!(!p.is_live(b));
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
