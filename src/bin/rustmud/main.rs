//! Each part of the work lives in its own file; this one only starts it.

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
use rustmud::game::{describe_location, execute_caught, may_run_server_command, resolve_exit, GameState};
use rustmud::login_guard::{LoginGuard, Verdict};
use rustmud::persist::{
    backup_path, backup_world_save, character_belongs_to, character_name_taken, delete_character, remove_bound_from_saves, create_account, hash_password, load_account,
    load_character, load_player_with_fallback, load_world_save,
    migrate_character_saves, quarantine_player_save, retire_player_files, PlayerLoad, verify_password, write_account, write_character, write_player_save,
    write_world_save_if_changed, AccountFile, CharacterFile, CharacterRef, WorldSave, PLAYERS_DIR,
};
use rustmud::proto::{GameMsg, GatewayMsg};
use rustmud::world::loader::{flush_room_id_sequence, load_world};
use rustmud::world::{restore_floor, AreaRef, HexCoord, PlayerLocation, World};
use rustmud::creation::{CreationConfig, Draft, Outcome};
use rustmud::skills::SkillsConfig;
use rustmud::stats::StatsConfig;
use rustmud::ai::{AiConfig, AiReply, DailyCounts};

mod ai_runner;
mod auth;
mod characters;
mod login;
mod playing;
mod restore;
mod saves;
mod server;
mod session;
mod startup;
mod wire;
#[cfg(test)]
mod test_support;

use ai_runner::*;
use auth::*;
use characters::*;
use login::*;
use playing::*;
use restore::*;
use saves::*;
use server::*;
use session::*;
use startup::*;
use wire::*;

const ACCOUNTS_DIR: &str = "data/accounts";
use rustmud::persist::CHARS_DIR;
const SAVE_PATH:    &str = "data/save/state.json";
const CLOCK_CONFIG: &str = "data/world/clock.json";
const CREATION_CONFIG: &str = "data/world/creation.json";
const STATS_CONFIG: &str = "data/world/stats.json";
const SKILLS_CONFIG: &str = "data/world/skills.json";
const HELP_TOPICS: &str = "data/world/help.json";

#[tokio::main]
async fn main() {
    let run_dir = Path::new(rustmud::instance::RUN_DIR);
    // Held for the life of the process: a second game would write its own
    // stale world over the live save.
    let _lock = rustmud::instance::prepare_run_dir(run_dir)
        .and_then(|()| rustmud::instance::lock(run_dir, "game"))
        .unwrap_or_else(|e| { eprintln!("Cannot start the game: {e}"); std::process::exit(1) });
    let (state, save, ai) = load_game();
    run(state, save, ai).await;
}
