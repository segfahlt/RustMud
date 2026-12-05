use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use rustmud::commands::{parse, Command};
use rustmud::faction::Faction;
use rustmud::game::{describe_location, execute, teleport, GameState};
use rustmud::persist::{
    backup_path, backup_world_save, character_name_taken, has_perm, hash_password, load_account,
    load_all_player_saves, load_character, load_player_with_fallback, load_world_save,
    migrate_character_saves, quarantine_player_save, retire_player_files, PlayerLoad, verify_password, write_account, write_character, write_player_save,
    write_world_save, AccountFile, CharacterFile, CharacterRef, Permission, WorldSave,
};
use rustmud::proto::{GameMsg, GatewayMsg};
use rustmud::world::loader::{flush_room_id_sequence, load_world};
use rustmud::world::mob_gen;
use rustmud::world::{AreaRef, HexCoord, PlayerLocation, World};

const SOCKET_PATH:  &str = "/tmp/rustmud.sock";
const ACCOUNTS_DIR: &str = "data/accounts";
const CHARS_DIR:    &str = "data/characters";
const SAVE_PATH:    &str = "data/save/state.json";
const PLAYERS_DIR:  &str = "data/state/players";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(60);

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
    NeedPassword        { username: String },
    NeedNewPassword     { username: String },
    NeedPasswordConfirm { username: String, hash: String },
    CharacterSelect     { account_id: String },
    NeedCharName        { account_id: String },
    Playing             { account_id: String, character_id: String, permissions: HashSet<Permission> },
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

    // Restore floor object state: replace each area/room's objects with the saved snapshot.
    // Areas and rooms not present in the save keep their JSON-loaded initial state.
    for zone in world.zones_mut() {
        let coord = zone.coord;
        for area in zone.areas_mut() {
            let key = format!("{}:{}:{}", coord.q, coord.r, area.id);
            if let Some(objects) = save.area_objects.get(&key) {
                area.objects = objects.clone();
            }
        }
    }
    for (&room_id, room) in world.rooms.iter_mut() {
        if let Some(objects) = save.room_objects.get(&room_id) {
            room.objects = objects.clone();
        }
    }

    let mut state    = GameState::new(world);
    state.restore_generated_mobs(save.generated_mob_templates.clone());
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

    let (signal_tx, mut signal_rx) = tokio::sync::mpsc::channel::<Signal>(4);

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

                result = lines.next_line() => {
                    match result {
                        Ok(Some(line)) => {
                            let msg: GameMsg = match serde_json::from_str(&line) {
                                Ok(m)  => m,
                                Err(e) => { eprintln!("Bad message: {e}"); continue; }
                            };
                            handle_msg(msg, &mut state, &mut sessions, &mut writer, &signal_tx).await;
                        }
                        _ => break,
                    }
                }
            }
        }

        eprintln!("Gateway disconnected. Reconnecting...");
        do_save(&state, &sessions, &mut save, false);
        state.players.clear();
        sessions.clear();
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
) {
    match msg {
        GameMsg::Connect { client_id, character_id: Some(cid), .. } => {
            match restore_character(client_id, &cid, state, writer, false).await {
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
                text: format!("{INTRO_BANNER}Username: "),
            }).await;
        }
        GameMsg::Input { client_id, line } => {
            if let Some(current) = sessions.remove(&client_id) {
                let next = dispatch(
                    client_id, line.trim().to_string(),
                    current, state, writer, signal_tx,
                ).await;
                if let Some(s) = next {
                    sessions.insert(client_id, s);
                }
            }
        }
        GameMsg::Disconnect { client_id } => {
            eprintln!("Client {client_id} disconnected");
            if let Some(SessionState::Playing { character_id, .. }) = sessions.remove(&client_id) {
                save_player(client_id, &character_id, state);
            }
            state.remove_player(client_id);
        }
    }
}

// ---------------------------------------------------------------------------
// State machine dispatch
// ---------------------------------------------------------------------------

async fn dispatch(
    client_id:  u32,
    input:      String,
    current:    SessionState,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:  &tokio::sync::mpsc::Sender<Signal>,
) -> Option<SessionState> {
    match current {
        SessionState::NeedUsername =>
            on_username(client_id, input, writer).await,
        SessionState::NeedPassword { username } =>
            on_password(client_id, input, username, state, writer).await,
        SessionState::NeedNewPassword { username } =>
            on_new_password(client_id, input, username, writer).await,
        SessionState::NeedPasswordConfirm { username, hash } =>
            on_confirm_password(client_id, input, username, hash, state, writer).await,
        SessionState::CharacterSelect { account_id } =>
            on_char_select(client_id, input, account_id, state, writer).await,
        SessionState::NeedCharName { account_id } =>
            on_char_name(client_id, input, account_id, state, writer).await,
        SessionState::Playing { account_id, character_id, permissions } =>
            on_command(client_id, input, account_id, character_id, permissions, state, writer, signal_tx).await,
    }
}

// ---------------------------------------------------------------------------
// Individual state handlers
// ---------------------------------------------------------------------------

async fn on_username(
    client_id: u32,
    input:     String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_username(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Username must be 3–24 letters or numbers. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedUsername);
    }
    let id = input.to_lowercase();
    if load_account(Path::new(ACCOUNTS_DIR), &id).is_some() {
        send(writer, GatewayMsg::Output { client_id, text: "Password: ".to_string() }).await;
        Some(SessionState::NeedPassword { username: id })
    } else {
        send(writer, GatewayMsg::Output {
            client_id,
            text: format!("Creating new account '{input}'.\nChoose a password (min 8 chars): "),
        }).await;
        Some(SessionState::NeedNewPassword { username: id })
    }
}

async fn on_password(
    client_id: u32,
    input:     String,
    username:  String,
    state:     &mut GameState,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = load_account(Path::new(ACCOUNTS_DIR), &username)?;
    if verify_password(&input, &account.password_hash) {
        let text = char_select_screen(&account, state);
        send(writer, GatewayMsg::Output { client_id, text }).await;
        Some(SessionState::CharacterSelect { account_id: username })
    } else {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Wrong password. Try again: ".to_string(),
        }).await;
        Some(SessionState::NeedPassword { username })
    }
}

async fn on_new_password(
    client_id: u32,
    input:     String,
    username:  String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if input.len() < 8 {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Password must be at least 8 characters. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedNewPassword { username });
    }
    let hash = hash_password(&input);
    send(writer, GatewayMsg::Output { client_id, text: "Confirm password: ".to_string() }).await;
    Some(SessionState::NeedPasswordConfirm { username, hash })
}

async fn on_confirm_password(
    client_id: u32,
    input:     String,
    username:  String,
    hash:      String,
    state:     &mut GameState,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !verify_password(&input, &hash) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Passwords don't match. Choose a password: ".to_string(),
        }).await;
        return Some(SessionState::NeedNewPassword { username });
    }
    let account = AccountFile {
        username:      username.clone(),
        password_hash: hash,
        characters:    vec![],
    };
    write_account(Path::new(ACCOUNTS_DIR), &account)
        .unwrap_or_else(|e| eprintln!("Could not write account: {e}"));
    let text = char_select_screen(&account, state);
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::CharacterSelect { account_id: username })
}

async fn on_char_select(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = load_account(Path::new(ACCOUNTS_DIR), &account_id)?;
    let lower = input.to_lowercase();

    if lower == "n" {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Character name (letters only, 3–24 chars): ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id });
    }

    if let Ok(num) = lower.parse::<usize>() {
        if num >= 1 && num <= account.characters.len() {
            let char_ref = account.characters[num - 1].clone();
            match restore_character(client_id, &char_ref.id, state, writer, false).await {
                Ok(s) => {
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

async fn on_char_name(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_char_name(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Name must be 3–24 letters only. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id });
    }
    let char_id = input.to_lowercase();
    if character_name_taken(Path::new(CHARS_DIR), &char_id) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "That name is taken. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id });
    }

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

    write_character(Path::new(CHARS_DIR), &CharacterFile {
        id:            char_id.clone(),
        account_id:    account_id.clone(),
        name:          input.clone(),
        home_location: None,
        permissions,
        faction:       Faction::default(),
    }).unwrap_or_else(|e| eprintln!("Could not write character: {e}"));

    if let Some(mut account) = load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        account.characters.push(CharacterRef { id: char_id.clone(), name: input.clone() });
        write_account(Path::new(ACCOUNTS_DIR), &account)
            .unwrap_or_else(|e| eprintln!("Could not update account: {e}"));
    }

    let welcome_suffix = if is_first_character {
        " (Admin access granted — you are the first player.)"
    } else {
        ""
    };
    send(writer, GatewayMsg::Output {
        client_id,
        text: format!("Welcome to RustMud, {input}!{welcome_suffix} Type 'help' for commands.\n\n"),
    }).await;

    match restore_character(client_id, &char_id, state, writer, true).await {
        Ok(s) => {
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
        Ok(Command::Teleport(loc)) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = teleport(loc, client_id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
        }
        Ok(Command::OFind(id)) => {
            if !has_perm(&permissions, Permission::Admin)
                && !has_perm(&permissions, Permission::Builder)
            {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = cmd_ofind(&id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
        }
        Ok(Command::MobGen(coords)) => {
            if !has_perm(&permissions, Permission::Admin)
                && !has_perm(&permissions, Permission::Builder)
            {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = cmd_mobgen(coords, client_id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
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
            format!("{output}\n{{c}}>{{/}} ")
        }
        Err(e) => format!("{e}\n\n{{c}}>{{/}} "),
    };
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
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    is_new:       bool,
) -> Result<SessionState, String> {
    let char_file    = load_character(Path::new(CHARS_DIR), character_id);
    let display_name = char_file.as_ref().map(|f| f.name.as_str()).unwrap_or(character_id);
    let account_id   = char_file.as_ref().map(|f| f.account_id.clone()).unwrap_or_default();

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

    state.add_player(client_id, character_id, display_name, location);
    let permissions = char_file.as_ref()
        .map(|f| f.permissions.clone())
        .unwrap_or_else(|| [Permission::Player].into());

    if let Some(p) = state.players.get_mut(&client_id) {
        p.core.health     = health;
        p.core.max_health = max_health;
        p.is_admin        = has_perm(&permissions, Permission::Admin);
        p.faction         = char_file.as_ref().map(|f| f.faction).unwrap_or_default();
        if let Some(cs) = &player_save {
            p.inventory  = cs.inventory.clone();
            p.equipment  = cs.equipment.clone();
            p.last_area  = cs.last_area;
        }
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
    out.push_str("\n  N. New character\n\nChoose: ");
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

fn count_in_objects(objects: &[rustmud::world::ObjectInstance], id: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for obj in objects {
        if obj.template_id == id {
            let qty = if obj.quantity > 1 { format!(" x{}", obj.quantity) } else { String::new() };
            hits.push(qty);
        }
        for nested in &obj.contents {
            if nested.template_id == id {
                let qty = if nested.quantity > 1 { format!(" x{}", nested.quantity) } else { String::new() };
                hits.push(format!("{} (in {})", qty, nested.template_id));
            }
        }
    }
    hits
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
        let inv_hits = count_in_objects(&player.inventory, id);
        for h in inv_hits {
            online_lines.push(format!("    {:<16} inventory{}", name, h));
        }
        for slot in rustmud::world::object::EquipSlot::all() {
            if let Some(obj) = player.equipment.slot(slot) {
                if obj.template_id == id {
                    online_lines.push(format!("    {:<16} equipment [{}]", name, slot.label()));
                }
            }
        }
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
        let inv_hits = count_in_objects(&cs.inventory, id);
        for h in inv_hits {
            offline_lines.push(format!("    {:<16} inventory{}", name, h));
        }
        for slot in rustmud::world::object::EquipSlot::all() {
            if let Some(obj) = cs.equipment.slot(slot) {
                if obj.template_id == id {
                    offline_lines.push(format!("    {:<16} equipment [{}]", name, slot.label()));
                }
            }
        }
    }
    offline_lines.sort();
    if !offline_lines.is_empty() {
        out.push_str("  Offline\n");
        for l in &offline_lines { out.push_str(l); out.push('\n'); }
        out.push('\n');
    }

    let total: usize = floor_lines.len() + online_lines.len() + offline_lines.len();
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

fn is_valid_username(s: &str) -> bool {
    let len = s.len();
    len >= 3 && len <= 24 && s.chars().all(|c| c.is_alphanumeric())
}

fn is_valid_char_name(s: &str) -> bool {
    let len = s.len();
    len >= 3 && len <= 24 && s.chars().all(|c| c.is_alphabetic())
}

// ---------------------------------------------------------------------------
// Wire helper
// ---------------------------------------------------------------------------

async fn send(writer: &mut tokio::net::unix::OwnedWriteHalf, msg: GatewayMsg) {
    let mut line = serde_json::to_string(&msg).unwrap();
    line.push('\n');
    let _ = writer.write_all(line.as_bytes()).await;
}

/// Delivers any messages a command queued for players other than the actor
/// (comms channels, room broadcasts) and clears the queue.
async fn send_outbox(state: &mut GameState, writer: &mut tokio::net::unix::OwnedWriteHalf) {
    for (client_id, text) in state.take_outbox() {
        send(writer, GatewayMsg::Output { client_id, text }).await;
    }
}
