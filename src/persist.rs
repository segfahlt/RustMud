use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use serde::{Deserialize, Serialize};

use crate::clock::GameClock;
use crate::faction::Faction;
use crate::world::evolution::Evolution;
use crate::mob::Equipment;
use crate::world::{MonsterTemplate, ObjectInstance, PlayerLocation};

/// One permanent file per account.
pub const ACCOUNTS_DIR: &str = "data/accounts";

/// One permanent file per character: name, account, roles, appearance.
pub const CHARS_DIR: &str = "data/characters";

/// One save file per character, written on logout and autosave.
pub const PLAYERS_DIR: &str = "data/state/players";

// --- Account file (one per account, permanent) ---

/// A character name + id stored inside the account file,
/// so the character-select screen doesn't need to open each char file.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CharacterRef {
    pub id:   String,  // = name.to_lowercase()
    pub name: String,  // display name, original case
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AccountFile {
    pub username:      String,
    pub password_hash: String,
    #[serde(default)]
    pub characters:    Vec<CharacterRef>,
}

// --- Character file (one per character, permanent) ---

#[derive(Debug, Serialize, Deserialize)]
pub struct CharacterFile {
    pub id:         String,
    pub account_id: String,
    pub name:       String,
    // Where the character returns on a reboot-refresh or explicit /home command.
    // None → START_LOC until explicitly set.
    #[serde(default)]
    pub home_location: Option<PlayerLocation>,
    /// Role names (`design/roles.md`).
    #[serde(default)]
    pub roles: std::collections::BTreeSet<String>,
    /// Read from files made before roles, and turned into roles on load.
    #[serde(default, skip_serializing)]
    pub permissions: Vec<crate::roles::LegacyPermission>,
    #[serde(default)]
    pub faction: Faction,
    /// Profession chosen at creation; None for characters made before professions existed.
    #[serde(default)]
    pub profession: Option<String>,
    /// Chosen at creation; None for characters made before appearances existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<crate::appearance::Appearance>,
}

// --- Player state (one file per character in data/state/players/) ---

/// The parts of a character that change during play. Kept in its own file per
/// character so saving a departing player touches nothing else.
fn is_zero(n: &u8) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterSave {
    pub location:   PlayerLocation,
    pub health:     u32,
    pub max_health: u32,
    #[serde(default)]
    pub inventory:  Vec<ObjectInstance>,
    #[serde(default)]
    pub equipment:  Equipment,
    #[serde(default)]
    pub preferred_page_length: Option<u16>,
    #[serde(default)]
    pub preferred_page_width:  Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt:     Option<String>,
    #[serde(default)]
    pub bank_balance: u64,
    #[serde(default)]
    pub locker:     Vec<ObjectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Facts from creation still waiting for a first description, so a player
    /// who leaves before it arrives gets it from them at the next login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_facts: Option<String>,
    /// First descriptions asked for from `description_facts` so far.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub description_tries: u8,
    /// What each NPC remembers of this character, by NPC id.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub npc_history: HashMap<String, crate::npcs::NpcHistory>,
    /// None for characters saved before stats existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<crate::stats::CharacterStats>,
    /// None for characters saved before skills existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<crate::skills::CharacterSkills>,
    #[serde(default, skip_serializing_if = "crate::skills::StudyBank::is_empty")]
    pub study:  crate::skills::StudyBank,
    /// What teachers have added to each skill today.
    #[serde(default, skip_serializing_if = "crate::game::teaching::Taught::is_empty")]
    pub taught: crate::game::teaching::Taught,
}

// --- World save (data/save/state.json) ---

/// A live creature saved in `data/save/state.json` so its age, stage,
/// cooldowns and lineage survive restarts (with no offline aging).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedMonster {
    pub id:                      u32,
    pub template_id:             String,
    pub location:                PlayerLocation,
    pub health:                  u32,
    pub max_health:              u32,
    pub age_game_secs:           f64,
    #[serde(default)]
    pub stage:                   crate::world::LifeStage,
    #[serde(default)]
    pub mate_cooldown_game_secs: f64,
    #[serde(default)]
    pub parent_ids:              Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats:                   Option<crate::world::MobStats>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory:                  Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_hand:               Option<ObjectInstance>,
}

/// A defeated creature's body left on the floor until skinned or butchered.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Corpse {
    pub id:          u32,
    pub template_id: String,
    pub name:        String,
    pub location:    PlayerLocation,
    #[serde(default)]
    pub loot:        Vec<ObjectInstance>,
}

/// A player-blazed outdoor area saved in `data/save/state.json` so forged
/// wilderness trails survive server restarts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedArea {
    pub zone:        crate::world::HexCoord,
    pub id:          u32,
    pub name:        String,
    pub description: String,
    pub stride:      u32,
    pub offset:      u32,
    pub exits:       HashMap<crate::world::Direction, crate::world::AreaRef>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct WorldSave {
    /// Legacy: player state used to live here. Read only so `migrate_character_saves`
    /// can move it into per-player files; empty (and omitted) once migrated.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub characters: HashMap<String, CharacterSave>,
    /// Objects on Area floors, keyed by "zone_q:zone_r:area_id".
    #[serde(default)]
    pub area_objects: HashMap<String, Vec<ObjectInstance>>,
    /// Objects on Room floors, keyed by room_id.
    #[serde(default)]
    pub room_objects: HashMap<u32, Vec<ObjectInstance>>,
    /// Procedurally generated mob templates, keyed by template id.
    #[serde(default)]
    pub generated_mob_templates: HashMap<String, MonsterTemplate>,
    /// Live creatures in the world, preserved across restarts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monsters: Vec<SavedMonster>,
    /// Defeated creature corpses waiting to be skinned or butchered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corpses: Vec<Corpse>,
    /// Outdoor areas forged with `blaze`, preserved across restarts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blazed_areas: Vec<SavedArea>,
    /// Area evolution (stage, traffic, timers), keyed by "zone_q:zone_r:area_id".
    #[serde(default)]
    pub area_evolution: HashMap<String, Evolution>,
    /// None until the world has first been saved; the clock then starts at dawn of day 1.
    #[serde(default)]
    pub clock: Option<GameClock>,
    /// Fingerprint of what was last written, and when, so an unchanged world
    /// is not written again. Not saved.
    #[serde(skip)]
    pub written: Option<(u64, std::time::Instant)>,
}

/// An unchanged world is still written this often, so the clock's `seen_ms`
/// on disk stays recent enough to catch the host clock stepping back.
const REWRITE_UNCHANGED: std::time::Duration = std::time::Duration::from_secs(600);

// --- Password hashing (argon2id) ---

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .expect("argon2 hash failed")
        .to_string()
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

// --- Account I/O ---

/// `Ok(None)` only when no account file exists. An unreadable or unparseable
/// file is an error, so it is never mistaken for a free username.
pub fn load_account(accounts_dir: &Path, id: &str) -> io::Result<Option<AccountFile>> {
    let path = accounts_dir.join(format!("{id}.json"));
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Creates a new account file, failing with `AlreadyExists` if the username was
/// taken in the meantime. The file is written in full under a temp name and
/// then hard-linked into place, which is atomic and never replaces an existing file.
pub fn create_account(accounts_dir: &Path, account: &AccountFile) -> io::Result<()> {
    create_account_with(accounts_dir, account, |from, to| fs::hard_link(from, to))
}

/// `create_account` with the linking step given, so a file system without
/// hard links can be tested. There it writes the file straight into place
/// with `create_new`, which still never replaces an existing account but is
/// not atomic: a crash mid-write could leave a partial file (a failed write
/// removes it).
fn create_account_with(accounts_dir: &Path, account: &AccountFile,
                       link: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    fs::create_dir_all(accounts_dir)?;
    let path = accounts_dir.join(format!("{}.json", account.username));
    let tmp = accounts_dir.join(format!("{}.json.new-{}", account.username, std::process::id()));
    let text = serde_json::to_string_pretty(account)?;
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        match link(&tmp, &path) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                eprintln!("Hard link failed ({e}); writing {} directly", path.display());
                let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
                // The file is ours, just made: a failed write must not leave the
                // name taken by an unreadable account.
                let written = f.write_all(text.as_bytes()).and_then(|_| f.sync_all());
                if written.is_err() {
                    let _ = fs::remove_file(&path);
                }
                written
            }
            other => other,
        }
    })();
    let _ = fs::remove_file(&tmp);
    result?;
    if let Ok(d) = fs::File::open(accounts_dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

pub fn write_account(accounts_dir: &Path, account: &AccountFile) -> io::Result<()> {
    let path = accounts_dir.join(format!("{}.json", account.username));
    write_atomic(&path, &serde_json::to_string_pretty(account)?)
}

// --- Character I/O ---

pub fn load_character(chars_dir: &Path, id: &str) -> Option<CharacterFile> {
    read_character(&chars_dir.join(format!("{id}.json"))).ok()
}

/// Reads one character file, converting older permissions to roles. Unlike
/// `load_character`, says why it failed.
pub fn read_character(path: &Path) -> Result<CharacterFile, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut file: CharacterFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.roles.is_empty() {
        file.roles = crate::roles::roles_from_legacy(&file.permissions);
    }
    file.permissions.clear();
    Ok(file)
}

pub fn write_character(chars_dir: &Path, character: &CharacterFile) -> io::Result<()> {
    let path = chars_dir.join(format!("{}.json", character.id));
    write_atomic(&path, &serde_json::to_string_pretty(character)?)
}

/// Whether the character file says it belongs to this account. An account's list
/// is only a pointer; the character file is the owner of record.
pub fn character_belongs_to(chars_dir: &Path, id: &str, account_id: &str) -> bool {
    load_character(chars_dir, id).is_some_and(|c| c.account_id == account_id)
}

pub fn character_name_taken(chars_dir: &Path, id: &str) -> bool {
    chars_dir.join(format!("{id}.json")).exists()
}

// --- World save I/O ---

/// A missing file means a fresh world and yields an empty save. Any other failure
/// is an error: falling back to an empty save here would let the next write
/// overwrite every offline character's progress.
pub fn load_world_save(path: &Path) -> io::Result<WorldSave> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(WorldSave::default()),
        Err(e) => return Err(e),
    };
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_world_save(save: &WorldSave, path: &Path) -> io::Result<()> {
    write_atomic(path, &serde_json::to_string_pretty(save)?)
}

/// `write_world_save`, skipped when nothing changed since the last write
/// through this `save`. The clock's `seen_ms` moves every tick but is only a
/// guard against the host clock stepping back, so it alone is no change: the
/// saved anchor still gives the right game time. Returns whether it wrote.
pub fn write_world_save_if_changed(save: &mut WorldSave, path: &Path) -> io::Result<bool> {
    use std::hash::{Hash, Hasher};
    let mut value = serde_json::to_value(&*save)?;
    if let Some(clock) = value.get_mut("clock").and_then(|c| c.as_object_mut()) {
        clock.remove("seen_ms");
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.to_string().hash(&mut hasher);
    let fingerprint = hasher.finish();
    let fresh = save.written.is_some_and(|(f, at)| f == fingerprint && at.elapsed() < REWRITE_UNCHANGED);
    if fresh && path.exists() {
        return Ok(false);
    }
    write_world_save(save, path)?;
    save.written = Some((fingerprint, std::time::Instant::now()));
    Ok(true)
}

/// Copies the save to `<path>.bak`. Called once at startup, after the save has
/// loaded cleanly, so the backup is the last known-good state rather than
/// something overwritten by every autosave.
pub fn backup_world_save(path: &Path) -> io::Result<()> {
    match fs::read_to_string(path) {
        Ok(text) => write_atomic(&backup_path(path), &text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

// --- Player state I/O ---

fn player_path(players_dir: &Path, id: &str) -> std::path::PathBuf {
    players_dir.join(format!("{id}.json"))
}

/// `Ok(None)` means the character has never been saved (a new character).
/// An unreadable or unparseable file is an error, so the caller can refuse the
/// login instead of starting the character fresh and overwriting the record.
pub fn load_player_save(players_dir: &Path, id: &str) -> io::Result<Option<CharacterSave>> {
    let text = match fs::read_to_string(player_path(players_dir, id)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes the player's record and keeps the previous good version as
/// `<id>.json.bak`. A previous file that doesn't parse is not copied, so a
/// damaged record can never overwrite a good backup.
/// An unchanged record is not rewritten, which keeps autosave cheap and the
/// backup one real change old rather than one autosave old.
pub fn write_player_save(players_dir: &Path, id: &str, save: &CharacterSave) -> io::Result<()> {
    let path = player_path(players_dir, id);
    let new_text = serde_json::to_string_pretty(save)?;
    let previous = fs::read_to_string(&path).ok();
    if previous.as_deref() == Some(new_text.as_str()) {
        return Ok(());
    }
    let previous = previous.filter(|text| serde_json::from_str::<CharacterSave>(text).is_ok());
    write_atomic(&path, &new_text)?;
    if let Some(text) = previous {
        // The record itself is safe on disk, so this is not a failed save.
        if let Err(e) = write_atomic(&backup_path(&path), &text) {
            eprintln!("Saved {id}, but could not update its backup: {e}");
        }
    }
    Ok(())
}

#[derive(Debug)]
pub enum PlayerLoad {
    /// Neither a record nor a backup exists: a character that has never been saved.
    New,
    Loaded(CharacterSave),
    /// Came from `<id>.json.bak` because the main record was damaged or missing.
    /// `main_error` is None when the main record was missing (e.g. it was
    /// quarantined after an earlier restore and no save has happened since).
    FromBackup { save: CharacterSave, main_error: Option<io::Error> },
}

/// `New` only when neither file exists. Any record that exists but cannot be
/// read is an error, so a damaged character is never silently restarted.
pub fn load_player_with_fallback(players_dir: &Path, id: &str) -> io::Result<PlayerLoad> {
    let main_error = match load_player_save(players_dir, id) {
        Ok(Some(cs)) => return Ok(PlayerLoad::Loaded(cs)),
        Ok(None)     => None,
        // Only a record that was read but doesn't parse is damaged. A failed read
        // (no file handles, I/O error, permissions) may pass, and falling back
        // would quarantine a good file and roll the player back.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Some(e),
        Err(e)       => return Err(e),
    };
    let backup = backup_path(&player_path(players_dir, id));
    let backup_result = match fs::read_to_string(&backup) {
        Ok(text) => serde_json::from_str::<CharacterSave>(&text)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData,
                format!("backup {}: {e}", backup.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    match (backup_result, main_error) {
        (Ok(Some(save)), main_error) => Ok(PlayerLoad::FromBackup { save, main_error }),
        (Ok(None), None)             => Ok(PlayerLoad::New),
        (_, Some(e))                 => Err(e),
        (Err(e), None)               => Err(e),
    }
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn rename_aside(path: &Path, tag: &str) -> io::Result<std::path::PathBuf> {
    let base = path.as_os_str().to_owned();
    let stamp = unix_secs();
    let mut n = 0;
    loop {
        let mut name = base.clone();
        if n == 0 {
            name.push(format!(".{tag}-{stamp}"));
        } else {
            name.push(format!(".{tag}-{stamp}-{n}"));
        }
        let dest = std::path::PathBuf::from(name);
        if !dest.exists() {
            fs::rename(path, &dest)?;
            return Ok(dest);
        }
        n += 1;
    }
}

/// Moves a damaged record aside for inspection, so the next save writes a
/// fresh file and the good backup is left alone. Timestamped so a later
/// incident never overwrites an earlier one.
pub fn quarantine_player_save(players_dir: &Path, id: &str) -> io::Result<std::path::PathBuf> {
    rename_aside(&player_path(players_dir, id), "corrupt")
}

/// A brand-new character must not inherit files left behind by a deleted
/// character with the same id. They are renamed aside, not deleted.
pub fn retire_player_files(players_dir: &Path, id: &str) -> io::Result<Vec<std::path::PathBuf>> {
    let main = player_path(players_dir, id);
    let mut moved = Vec::new();
    for path in [backup_path(&main), main] {
        if path.exists() {
            moved.push(rename_aside(&path, "orphaned")?);
        }
    }
    Ok(moved)
}

/// Deletes a character for good: drops it from its account, then removes its
/// files. The account is updated first, so a failure can never leave it listing
/// a name that someone else may then take. The character file goes last, so if
/// a removal fails the name stays taken rather than half-free.
pub fn delete_character(accounts_dir: &Path, chars_dir: &Path, players_dir: &Path, account_id: &str, id: &str)
    -> io::Result<()>
{
    let mut account = load_account(accounts_dir, account_id)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no account '{account_id}'")))?;
    if !account.characters.iter().any(|c| c.id == id) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("'{id}' is not on account '{account_id}'")));
    }
    if !character_belongs_to(chars_dir, id, account_id) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied,
            format!("'{id}' is listed on account '{account_id}' but its character file is missing or not theirs")));
    }
    account.characters.retain(|c| c.id != id);
    write_account(accounts_dir, &account)?;
    let player = player_path(players_dir, id);
    for path in [backup_path(&player), player, chars_dir.join(format!("{id}.json"))] {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// What `remove_bound_from_saves` did: items removed from the players' records
/// (backups are cleaned too but not counted twice), and every file it could
/// not read or rewrite.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BoundPurge {
    pub removed: usize,
    pub failed:  Vec<String>,
}

/// Removes items bound to `owner` from every saved character, so a bound item
/// left in someone else's bag does not outlive its owner. Each record and each
/// backup is cleaned on its own content, so a backup stays the previous version.
/// A file that doesn't parse is left untouched for the load path to quarantine,
/// and one failure never stops the rest.
pub fn remove_bound_from_saves(players_dir: &Path, owner: &str) -> BoundPurge {
    use crate::world::object::remove_bound;
    let mut purge = BoundPurge::default();
    let Ok(entries) = fs::read_dir(players_dir) else { return purge };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path())
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(".json") || s.ends_with(".json.bak")))
        .collect();
    paths.sort();
    for path in paths {
        let parsed = fs::read_to_string(&path).ok()
            .and_then(|text| serde_json::from_str::<CharacterSave>(&text).ok());
        let Some(mut save) = parsed else {
            purge.failed.push(path.display().to_string());
            continue;
        };
        let removed = remove_bound(&mut save.inventory, owner)
            + remove_bound(&mut save.locker, owner)
            + save.equipment.remove_bound(owner);
        if removed == 0 {
            continue;
        }
        let written = serde_json::to_string_pretty(&save).map_err(io::Error::from)
            .and_then(|text| write_atomic(&path, &text));
        match written {
            Err(_) => purge.failed.push(path.display().to_string()),
            Ok(()) if path.extension().is_some_and(|e| e == "json") => purge.removed += removed,
            Ok(()) => {}
        }
    }
    purge
}

pub fn load_all_player_saves(players_dir: &Path) -> (Vec<(String, CharacterSave)>, Vec<String>) {
    let mut saves = Vec::new();
    let mut unreadable = Vec::new();
    let Ok(entries) = fs::read_dir(players_dir) else { return (saves, unreadable) };
    // A character can be down to only `<id>.json.bak` (its main file was
    // quarantined and no save has happened since), so ids come from both.
    let mut ids = std::collections::BTreeSet::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let id = name.strip_suffix(".json").or_else(|| name.strip_suffix(".json.bak"));
        if let Some(id) = id {
            ids.insert(id.to_string());
        }
    }
    for id in &ids {
        let id = id.as_str();
        match load_player_with_fallback(players_dir, id) {
            Ok(PlayerLoad::Loaded(cs))                 => saves.push((id.to_string(), cs)),
            Ok(PlayerLoad::FromBackup { save, .. })    => saves.push((id.to_string(), save)),
            Ok(PlayerLoad::New)                        => {}
            Err(_)                                     => unreadable.push(id.to_string()),
        }
    }
    saves.sort_by(|a, b| a.0.cmp(&b.0));
    unreadable.sort();
    (saves, unreadable)
}

/// Moves player state from the legacy `WorldSave.characters` map into per-player
/// files. An existing player file is never overwritten. The map is only cleared
/// once every entry is safely on disk. Returns how many files were written.
pub fn migrate_character_saves(save: &mut WorldSave, players_dir: &Path) -> io::Result<usize> {
    let mut written = 0;
    for (id, cs) in &save.characters {
        if player_path(players_dir, id).exists() { continue; }
        write_player_save(players_dir, id, cs)?;
        written += 1;
    }
    save.characters.clear();
    Ok(written)
}

pub fn backup_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.into()
}

/// Write to a sibling temp file, fsync it, then rename over the target, so a
/// crash mid-write leaves either the old file or the new one, never a torn one.
pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp_name);
    {
        let mut f = fs::File::create(&tmp)?;
        // Before writing, so the contents are never readable with looser permissions.
        if let Ok(meta) = fs::metadata(path) {
            f.set_permissions(meta.permissions())?;
        }
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    // Persist the rename itself; without this a power loss can undo it.
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    fn make_obj(template_id: &str) -> ObjectInstance {
        ObjectInstance::new(template_id)
    }

    #[test]
    fn world_save_round_trips_area_objects() {
        let mut save = WorldSave::default();
        let key = "0:1:3".to_string();
        let objs = vec![make_obj("scrap"), make_obj("ration")];
        save.area_objects.insert(key.clone(), objs.clone());

        let json = serde_json::to_string(&save).unwrap();
        let restored: WorldSave = serde_json::from_str(&json).unwrap();
        let restored_objs = restored.area_objects.get(&key).unwrap();
        assert_eq!(restored_objs.len(), 2);
        assert_eq!(restored_objs[0].template_id, "scrap");
        assert_eq!(restored_objs[1].template_id, "ration");
    }

    #[test]
    fn world_save_round_trips_room_objects() {
        let mut save = WorldSave::default();
        let mut obj = make_obj("knife");
        obj.quantity = 3;
        save.room_objects.insert(42, vec![obj]);

        let json = serde_json::to_string(&save).unwrap();
        let restored: WorldSave = serde_json::from_str(&json).unwrap();
        let objs = restored.room_objects.get(&42).unwrap();
        assert_eq!(objs.len(), 1);
        assert_eq!(objs[0].template_id, "knife");
        assert_eq!(objs[0].quantity, 3);
    }

    #[test]
    fn world_save_preserves_bound_to() {
        let mut save = WorldSave::default();
        let mut obj = make_obj("pass");
        obj.bound_to = Some("alice".to_string());
        save.room_objects.insert(7, vec![obj]);

        let json = serde_json::to_string(&save).unwrap();
        let restored: WorldSave = serde_json::from_str(&json).unwrap();
        assert_eq!(
            restored.room_objects[&7][0].bound_to.as_deref(),
            Some("alice")
        );
    }

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rustmud_persist_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_world_save_missing_file_is_empty() {
        let dir = scratch_dir("missing");
        let save = load_world_save(&dir.join("state.json")).unwrap();
        assert!(save.characters.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_world_save_corrupt_file_is_error() {
        let dir = scratch_dir("corrupt");
        let path = dir.join("state.json");
        fs::write(&path, "{\"characters\": {\"alice\": ").unwrap();
        let err = load_world_save(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unchanged_world_is_not_written_again() {
        let dir = scratch_dir("unchanged");
        let path = dir.join("save").join("state.json");
        let mut save = WorldSave { clock: Some(GameClock::start(1_000, 120)), ..Default::default() };
        assert!(write_world_save_if_changed(&mut save, &path).unwrap(), "the first save writes");
        save.clock.as_mut().unwrap().observe(5_000);
        assert!(!write_world_save_if_changed(&mut save, &path).unwrap(), "only the clock guard moved");
        save.room_objects.insert(3, vec![make_obj("scrap")]);
        assert!(write_world_save_if_changed(&mut save, &path).unwrap(), "a real change writes");
        fs::remove_file(&path).unwrap();
        assert!(write_world_save_if_changed(&mut save, &path).unwrap(), "a missing file is written again");
        let (f, _) = save.written.unwrap();
        save.written = Some((f, std::time::Instant::now() - REWRITE_UNCHANGED));
        assert!(write_world_save_if_changed(&mut save, &path).unwrap(), "unchanged, but the clock guard is getting old");
        save.written = None;
        assert!(write_world_save_if_changed(&mut save, &path).unwrap(), "a final save always writes");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_world_save_round_trips_and_leaves_no_temp_file() {
        let dir = scratch_dir("roundtrip");
        let path = dir.join("save").join("state.json");
        let mut save = WorldSave::default();
        save.room_objects.insert(3, vec![make_obj("scrap")]);
        write_world_save(&save, &path).unwrap();

        let loaded = load_world_save(&path).unwrap();
        assert_eq!(loaded.room_objects[&3][0].template_id, "scrap");
        assert!(!dir.join("save").join("state.json.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn backup_path_appends_bak() {
        assert_eq!(
            backup_path(Path::new("data/save/state.json")),
            Path::new("data/save/state.json.bak")
        );
    }

    #[test]
    fn backup_world_save_snapshots_current_file() {
        let dir = scratch_dir("backup");
        let path = dir.join("state.json");
        let mut first = WorldSave::default();
        first.room_objects.insert(1, vec![make_obj("old")]);
        write_world_save(&first, &path).unwrap();
        backup_world_save(&path).unwrap();

        let mut second = WorldSave::default();
        second.room_objects.insert(1, vec![make_obj("new")]);
        write_world_save(&second, &path).unwrap();

        let backup = load_world_save(&backup_path(&path)).unwrap();
        assert_eq!(backup.room_objects[&1][0].template_id, "old");
        assert_eq!(load_world_save(&path).unwrap().room_objects[&1][0].template_id, "new");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn backup_world_save_missing_file_is_ok() {
        let dir = scratch_dir("backup_missing");
        let path = dir.join("state.json");
        backup_world_save(&path).unwrap();
        assert!(!backup_path(&path).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_preserves_existing_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("perms");
        let path = dir.join("acct.json");
        write_atomic(&path, "one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_atomic_replaces_existing_file() {
        let dir = scratch_dir("atomic");
        let path = dir.join("f.json");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert!(!dir.join("f.json.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_from_before_last_area_was_removed_still_loads() {
        let mut v = serde_json::to_value(sample_player(1)).unwrap();
        v["last_area"] = serde_json::json!({"Area": {"zone_q": 0, "zone_r": 0, "area_id": 1}});
        let cs: CharacterSave = serde_json::from_value(v).expect("the old key is ignored");
        assert_eq!(cs.health, sample_player(1).health);
    }

    fn sample_player(room_id: u32) -> CharacterSave {
        CharacterSave {
            location:   PlayerLocation::room(room_id),
            health:     40,
            max_health: 100,
            inventory:  vec![make_obj("knife")],
            equipment:  Equipment::default(),
            preferred_page_length: Some(30),
            preferred_page_width:  None,
            prompt:     None,
            bank_balance: 0,
            locker:     vec![make_obj("rope")],
            description: Some("A tall figure.".into()),
            description_facts: None,
            description_tries: 2,
            npc_history: HashMap::from([("priya".to_string(), crate::npcs::NpcHistory {
                first_met: 100, last_met: 200, times_talked: 2, topics: vec!["gate".into()],
            })]),
            stats:      Some(crate::stats::CharacterStats::default()),
            skills:     Some(crate::skills::CharacterSkills::default()),
            study:      crate::skills::StudyBank { insight: 12, minutes: 3 },
            taught:     serde_json::from_str(r#"{"navigation": [20431, 4]}"#).unwrap(),
        }
    }

    #[test]
    fn page_preferences_round_trip_and_old_saves_load() {
        let json = serde_json::to_string(&sample_player(1)).unwrap();
        let back: CharacterSave = serde_json::from_str(&json).unwrap();
        assert_eq!((back.preferred_page_length, back.preferred_page_width), (Some(30), None));
        let old: CharacterSave = serde_json::from_str(
            r#"{"location":{"type":"room","room_id":1},"health":1,"max_health":1}"#).unwrap();
        assert_eq!((old.preferred_page_length, old.preferred_page_width), (None, None));
        assert!(old.locker.is_empty());
    }

    #[test]
    fn character_profession_round_trips_and_old_files_have_none() {
        let json = r#"{"id":"ann","account_id":"a","name":"Ann","profession":"medical"}"#;
        let c: CharacterFile = serde_json::from_str(json).unwrap();
        assert_eq!(c.profession.as_deref(), Some("medical"));
        let back: CharacterFile = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.profession.as_deref(), Some("medical"));
        let old: CharacterFile = serde_json::from_str(r#"{"id":"bo","account_id":"a","name":"Bo"}"#).unwrap();
        assert!(old.profession.is_none());
    }

    struct DeleteDirs { root: std::path::PathBuf, accounts: std::path::PathBuf, chars: std::path::PathBuf,
                        players: std::path::PathBuf }

    /// Account "acct" owning character "ann", with a saved player file and its backup.
    fn delete_dirs(name: &str) -> DeleteDirs {
        let root = scratch_dir(name);
        let d = DeleteDirs { accounts: root.join("a"), chars: root.join("c"), players: root.join("p"), root };
        for dir in [&d.accounts, &d.chars, &d.players] {
            fs::create_dir_all(dir).unwrap();
        }
        let mut account: AccountFile = serde_json::from_str(r#"{"username":"acct","password_hash":"x"}"#).unwrap();
        account.characters = vec![CharacterRef { id: "ann".into(), name: "Ann".into() }];
        write_account(&d.accounts, &account).unwrap();
        fs::write(d.chars.join("ann.json"), r#"{"id":"ann","account_id":"acct","name":"Ann"}"#).unwrap();
        write_player_save(&d.players, "ann", &sample_player(1)).unwrap();
        write_player_save(&d.players, "ann", &sample_player(2)).unwrap();
        d
    }

    fn delete(d: &DeleteDirs, account: &str) -> io::Result<()> {
        delete_character(&d.accounts, &d.chars, &d.players, account, "ann")
    }

    #[test]
    fn deleting_a_character_removes_every_file_and_frees_the_name() {
        let d = delete_dirs("delete");
        assert!(d.players.join("ann.json.bak").exists());
        delete(&d, "acct").unwrap();
        assert!(load_account(&d.accounts, "acct").unwrap().unwrap().characters.is_empty());
        for f in [d.chars.join("ann.json"), d.players.join("ann.json"), d.players.join("ann.json.bak")] {
            assert!(!f.exists(), "{}", f.display());
        }
        assert!(!character_name_taken(&d.chars, "ann"));
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn only_the_owning_account_can_delete_a_character() {
        let d = delete_dirs("delete_owner");
        let other: AccountFile = serde_json::from_str(r#"{"username":"other","password_hash":"x"}"#).unwrap();
        write_account(&d.accounts, &other).unwrap();
        assert!(delete(&d, "other").is_err());
        assert!(d.chars.join("ann.json").exists(), "nothing removed");
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn a_stale_list_entry_cannot_delete_another_accounts_character() {
        let d = delete_dirs("delete_stale");
        fs::write(d.chars.join("ann.json"), r#"{"id":"ann","account_id":"other","name":"Ann"}"#).unwrap();
        let err = delete(&d, "acct").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(d.chars.join("ann.json").exists() && d.players.join("ann.json").exists(),
            "the other account's character is untouched");
        assert_eq!(load_account(&d.accounts, "acct").unwrap().unwrap().characters.len(), 1, "the list is left as it was");
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn an_account_that_cannot_be_written_leaves_the_character_alone() {
        let d = delete_dirs("delete_unwritable");
        // A directory where the temporary account file would go makes the write fail.
        fs::create_dir_all(d.accounts.join("acct.json.tmp")).unwrap();
        assert!(delete(&d, "acct").is_err());
        assert!(d.chars.join("ann.json").exists() && d.players.join("ann.json").exists(),
            "the files stay when the account was not updated");
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn bound_items_are_removed_from_every_save_and_its_backup() {
        let d = delete_dirs("delete_bound");
        let bound = |owner: &str| { let mut o = make_obj("charm"); o.bound_to = Some(owner.into()); o };
        let mut bag = make_obj("bag");
        bag.contents = vec![bound("ann"), make_obj("pebble")];
        let mut save = sample_player(1);
        save.inventory = vec![bag, bound("ann"), bound("bob")];
        save.locker = vec![bound("ann")];
        save.equipment.torso = Some(bound("ann"));
        write_player_save(&d.players, "bob", &save).unwrap();
        save.health = 12;
        write_player_save(&d.players, "bob", &save).unwrap();
        fs::write(d.players.join("carol.json"), "{ damaged").unwrap();
        let purge = remove_bound_from_saves(&d.players, "ann");
        assert_eq!(purge.removed, 4, "the backup's copies are not counted again");
        assert_eq!(purge.failed, vec![d.players.join("carol.json").display().to_string()]);
        assert_eq!(fs::read_to_string(d.players.join("carol.json")).unwrap(), "{ damaged", "a damaged file is left alone");
        for (file, health) in [("bob.json", 12), ("bob.json.bak", 40)] {
            let kept: CharacterSave = serde_json::from_str(&fs::read_to_string(d.players.join(file)).unwrap()).unwrap();
            assert_eq!(kept.health, health, "{file}: the backup stays the previous version");
            assert_eq!(kept.inventory.len(), 2, "{file}: the bag and Bob's own bound item stay");
            assert_eq!(kept.inventory[0].contents.len(), 1, "{file}: the bag keeps its pebble");
            assert!(kept.locker.is_empty() && kept.equipment.torso.is_none(), "{file}");
        }
        assert_eq!(remove_bound_from_saves(&d.players, "ann").removed, 0, "nothing left");
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn a_character_belongs_to_the_account_its_file_names() {
        let d = delete_dirs("belongs");
        assert!(character_belongs_to(&d.chars, "ann", "acct"));
        assert!(!character_belongs_to(&d.chars, "ann", "other"));
        assert!(!character_belongs_to(&d.chars, "bob", "acct"), "no file, no ownership");
        fs::remove_dir_all(&d.root).unwrap();
    }

    #[test]
    fn player_save_round_trips() {
        let dir = scratch_dir("player_rt");
        write_player_save(&dir, "alice", &sample_player(7)).unwrap();
        let cs = load_player_save(&dir, "alice").unwrap().unwrap();
        assert_eq!(cs.location, PlayerLocation::room(7));
        assert_eq!(cs.health, 40);
        assert_eq!(cs.inventory[0].template_id, "knife");
        assert_eq!(cs.locker[0].template_id, "rope");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_player_save_missing_is_none() {
        let dir = scratch_dir("player_missing");
        assert!(load_player_save(&dir, "nobody").unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_player_save_corrupt_is_error() {
        let dir = scratch_dir("player_corrupt");
        fs::write(dir.join("alice.json"), "{\"location\":").unwrap();
        assert_eq!(load_player_save(&dir, "alice").unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_all_player_saves_separates_unreadable() {
        let dir = scratch_dir("player_all");
        write_player_save(&dir, "bob", &sample_player(2)).unwrap();
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        fs::write(dir.join("carol.json"), "garbage").unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();

        let (saves, bad) = load_all_player_saves(&dir);
        let ids: Vec<&str> = saves.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["alice", "bob"]);
        assert_eq!(bad, vec!["carol".to_string()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_player_save_keeps_previous_version_as_backup() {
        let dir = scratch_dir("player_bak");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        assert!(!dir.join("alice.json.bak").exists());
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();

        let bak: CharacterSave =
            serde_json::from_str(&fs::read_to_string(dir.join("alice.json.bak")).unwrap()).unwrap();
        assert_eq!(bak.location, PlayerLocation::room(1));
        assert_eq!(load_player_save(&dir, "alice").unwrap().unwrap().location, PlayerLocation::room(2));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_player_save_never_backs_up_a_damaged_file() {
        let dir = scratch_dir("player_bak_damaged");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        fs::write(dir.join("alice.json"), "{ truncated").unwrap();
        write_player_save(&dir, "alice", &sample_player(3)).unwrap();

        let bak: CharacterSave =
            serde_json::from_str(&fs::read_to_string(dir.join("alice.json.bak")).unwrap()).unwrap();
        assert_eq!(bak.location, PlayerLocation::room(1));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_uses_main_when_readable() {
        let dir = scratch_dir("fallback_main");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        match load_player_with_fallback(&dir, "alice").unwrap() {
            PlayerLoad::Loaded(cs) => assert_eq!(cs.location, PlayerLocation::room(2)),
            other => panic!("expected Loaded, got {other:?}"),
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_uses_backup_when_main_damaged() {
        let dir = scratch_dir("fallback_bak");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        fs::write(dir.join("alice.json"), "{ truncated").unwrap();
        match load_player_with_fallback(&dir, "alice").unwrap() {
            PlayerLoad::FromBackup { save, main_error } => {
                assert_eq!(save.location, PlayerLocation::room(1));
                assert_eq!(main_error.unwrap().kind(), io::ErrorKind::InvalidData);
            }
            other => panic!("expected FromBackup, got {other:?}"),
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_uses_backup_when_main_missing() {
        let dir = scratch_dir("fallback_bak_missing");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        quarantine_player_save(&dir, "alice").unwrap();
        match load_player_with_fallback(&dir, "alice").unwrap() {
            PlayerLoad::FromBackup { save, main_error } => {
                assert_eq!(save.location, PlayerLocation::room(1));
                assert!(main_error.is_none());
            }
            other => panic!("expected FromBackup, got {other:?}"),
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_player_save_skips_unchanged_record() {
        let dir = scratch_dir("player_unchanged");
        let second = sample_player(2);
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &second).unwrap();
        write_player_save(&dir, "alice", &second).unwrap();
        let bak: CharacterSave =
            serde_json::from_str(&fs::read_to_string(dir.join("alice.json.bak")).unwrap()).unwrap();
        assert_eq!(bak.location, PlayerLocation::room(1));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn retire_player_files_moves_leftovers_aside() {
        let dir = scratch_dir("retire");
        write_player_save(&dir, "zed", &sample_player(1)).unwrap();
        write_player_save(&dir, "zed", &sample_player(2)).unwrap();
        let moved = retire_player_files(&dir, "zed").unwrap();
        assert_eq!(moved.len(), 2);
        assert!(moved.iter().all(|p| p.exists()));
        assert!(!dir.join("zed.json").exists() && !dir.join("zed.json.bak").exists());
        assert!(matches!(load_player_with_fallback(&dir, "zed").unwrap(), PlayerLoad::New));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn retire_player_files_with_nothing_is_ok() {
        let dir = scratch_dir("retire_none");
        assert!(retire_player_files(&dir, "nobody").unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_all_player_saves_uses_backup_for_damaged_main() {
        let dir = scratch_dir("player_all_fallback");
        write_player_save(&dir, "carol", &sample_player(1)).unwrap();
        write_player_save(&dir, "carol", &sample_player(2)).unwrap();
        fs::write(dir.join("carol.json"), "garbage").unwrap();
        let (saves, bad) = load_all_player_saves(&dir);
        assert_eq!(saves[0].1.location, PlayerLocation::room(1));
        assert!(bad.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_errors_when_both_damaged() {
        let dir = scratch_dir("fallback_both");
        fs::write(dir.join("alice.json"), "{ truncated").unwrap();
        fs::write(dir.join("alice.json.bak"), "also bad").unwrap();
        assert!(load_player_with_fallback(&dir, "alice").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_errors_when_main_missing_and_backup_damaged() {
        let dir = scratch_dir("fallback_bak_damaged");
        fs::write(dir.join("alice.json.bak"), "{ truncated").unwrap();
        assert!(load_player_with_fallback(&dir, "alice").is_err());
        let (saves, bad) = load_all_player_saves(&dir);
        assert!(saves.is_empty());
        assert_eq!(bad, vec!["alice".to_string()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn fallback_load_refuses_when_main_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("fallback_unreadable");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        let main = dir.join("alice.json");
        fs::set_permissions(&main, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_to_string(&main).is_ok() {
            // Running as root: permissions don't stop reads, so the case can't be made.
            fs::set_permissions(&main, fs::Permissions::from_mode(0o644)).unwrap();
            fs::remove_dir_all(&dir).unwrap();
            return;
        }
        let result = load_player_with_fallback(&dir, "alice");
        fs::set_permissions(&main, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(result.is_err(), "expected Err, got {result:?}");
        assert!(main.exists(), "main record must be left in place");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fallback_load_missing_is_new() {
        let dir = scratch_dir("fallback_new");
        assert!(matches!(load_player_with_fallback(&dir, "nobody").unwrap(), PlayerLoad::New));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn quarantine_moves_damaged_file_aside() {
        let dir = scratch_dir("quarantine");
        fs::write(dir.join("alice.json"), "{ truncated").unwrap();
        let dest = quarantine_player_save(&dir, "alice").unwrap();
        assert!(dest.file_name().unwrap().to_str().unwrap().starts_with("alice.json.corrupt-"));
        assert!(!dir.join("alice.json").exists());
        assert_eq!(fs::read_to_string(dest).unwrap(), "{ truncated");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn quarantine_never_overwrites_earlier_incident() {
        let dir = scratch_dir("quarantine_twice");
        fs::write(dir.join("alice.json"), "first").unwrap();
        let first = quarantine_player_save(&dir, "alice").unwrap();
        fs::write(dir.join("alice.json"), "second").unwrap();
        let second = quarantine_player_save(&dir, "alice").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(first).unwrap(), "first");
        assert_eq!(fs::read_to_string(second).unwrap(), "second");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_all_player_saves_ignores_backup_and_corrupt_files() {
        let dir = scratch_dir("player_all_bak");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        fs::write(dir.join("bob.json.corrupt-1700000000"), "bad").unwrap();
        let (saves, bad) = load_all_player_saves(&dir);
        assert_eq!(saves.len(), 1);
        assert!(bad.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_all_player_saves_includes_backup_only_characters() {
        let dir = scratch_dir("player_all_bak_only");
        write_player_save(&dir, "alice", &sample_player(1)).unwrap();
        write_player_save(&dir, "alice", &sample_player(2)).unwrap();
        quarantine_player_save(&dir, "alice").unwrap();
        let (saves, bad) = load_all_player_saves(&dir);
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].0, "alice");
        assert_eq!(saves[0].1.location, PlayerLocation::room(1));
        assert!(bad.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_all_player_saves_missing_dir_is_empty() {
        let dir = scratch_dir("player_nodir").join("absent");
        let (saves, bad) = load_all_player_saves(&dir);
        assert!(saves.is_empty() && bad.is_empty());
    }

    #[test]
    fn migrate_moves_legacy_entries_without_overwriting() {
        let dir = scratch_dir("migrate");
        write_player_save(&dir, "alice", &sample_player(9)).unwrap();
        let mut save = WorldSave::default();
        save.characters.insert("alice".to_string(), sample_player(1));
        save.characters.insert("bob".to_string(), sample_player(2));

        assert_eq!(migrate_character_saves(&mut save, &dir).unwrap(), 1);
        assert!(save.characters.is_empty());
        assert_eq!(load_player_save(&dir, "alice").unwrap().unwrap().location, PlayerLocation::room(9));
        assert_eq!(load_player_save(&dir, "bob").unwrap().unwrap().location, PlayerLocation::room(2));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn migrated_world_save_omits_characters_key() {
        let json = serde_json::to_string(&WorldSave::default()).unwrap();
        assert!(!json.contains("characters"));
    }

    fn sample_account(name: &str, hash: &str) -> AccountFile {
        AccountFile { username: name.to_string(), password_hash: hash.to_string(), characters: vec![] }
    }

    #[test]
    fn load_account_missing_is_none() {
        let dir = scratch_dir("acct_missing");
        assert!(load_account(&dir, "nobody").unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_account_corrupt_is_error() {
        let dir = scratch_dir("acct_corrupt");
        fs::write(dir.join("bob.json"), "{ \"username\": ").unwrap();
        assert_eq!(load_account(&dir, "bob").unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn create_account_then_load() {
        let dir = scratch_dir("acct_create");
        create_account(&dir, &sample_account("bob", "h1")).unwrap();
        assert_eq!(load_account(&dir, "bob").unwrap().unwrap().password_hash, "h1");
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().into_string().unwrap()).collect();
        assert_eq!(leftovers, vec!["bob.json".to_string()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn create_account_never_overwrites_existing() {
        let dir = scratch_dir("acct_race");
        create_account(&dir, &sample_account("bob", "real")).unwrap();
        let err = create_account(&dir, &sample_account("bob", "attacker")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(load_account(&dir, "bob").unwrap().unwrap().password_hash, "real");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn create_account_works_without_hard_links_and_still_never_overwrites() {
        let dir = scratch_dir("acct_nolink");
        let no_links = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
        create_account_with(&dir, &sample_account("bob", "real"), no_links).unwrap();
        assert_eq!(load_account(&dir, "bob").unwrap().unwrap().password_hash, "real");
        let err = create_account_with(&dir, &sample_account("bob", "attacker"), no_links).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(load_account(&dir, "bob").unwrap().unwrap().password_hash, "real");
        let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["bob.json"], "no temp file left behind");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn world_save_defaults_to_empty_on_missing_area() {
        let save = WorldSave::default();
        assert!(save.area_objects.get("9:9:99").is_none());
    }
}
