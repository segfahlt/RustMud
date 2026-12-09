//! Roles and permissions (`design/roles.md`): a fixed list of permissions in
//! code, roles made at runtime as named sets of them, and the built-in owner
//! role, which holds every permission and cannot be changed.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const ROLES_FILE: &str = "data/world/roles.json";
/// Holds every permission; not stored in the roles file and never editable.
pub const OWNER: &str = "owner";
/// Which account owns the server, so the owner role goes to that account's
/// first character and never to a stranger's.
pub const OWNER_FILE: &str = "data/state/owner.json";

#[derive(Debug, Serialize, Deserialize)]
struct OwnerRecord {
    account_id: String,
}

/// The owning account on record, if that account still exists (after a
/// wipe it does not, and the first-character rule applies again). `Err` when
/// anything cannot be read, so callers fail closed.
fn owner_on_record(owner_file: &Path, accounts_dir: &Path) -> Result<Option<String>, String> {
    let account = match std::fs::read_to_string(owner_file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", owner_file.display())),
        Ok(text) => serde_json::from_str::<OwnerRecord>(&text)
            .map_err(|e| format!("{}: {e}", owner_file.display()))?.account_id,
    };
    match crate::persist::load_account(accounts_dir, &account) {
        Ok(Some(_)) => Ok(Some(account)),
        Ok(None) => Ok(None),
        Err(e) => Err(format!("account '{account}': {e}")),
    }
}

/// The character files. `Err` when the folder or
/// any file in it cannot be read or understood.
fn character_files(chars_dir: &Path) -> Result<Vec<crate::persist::CharacterFile>, String> {
    let entries = match std::fs::read_dir(chars_dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", chars_dir.display())),
        Ok(entries) => entries,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", chars_dir.display()))?.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        files.push(crate::persist::read_character(&path)?);
    }
    Ok(files)
}

/// Every account with a character holding the owner role.
fn owner_accounts(chars_dir: &Path) -> Result<BTreeSet<String>, String> {
    Ok(character_files(chars_dir)?.into_iter()
        .filter(|f| f.roles.contains(OWNER))
        .map(|f| f.account_id)
        .collect())
}

/// Writes the owner record from the character files when there is none yet,
/// for servers whose owner was made before the record existed. Refuses to
/// choose when several accounts hold the owner role.
pub fn ensure_owner_record(chars_dir: &Path, accounts_dir: &Path, owner_file: &Path) -> Result<(), String> {
    if owner_on_record(owner_file, accounts_dir)?.is_some() {
        return Ok(());
    }
    let owners = owner_accounts(chars_dir)?;
    match owners.len() {
        0 => Ok(()),
        1 => record_owner(owner_file, owners.first().unwrap()),
        _ => Err(format!("several accounts hold the owner role ({}); write {} by hand with the right one",
                         owners.into_iter().collect::<Vec<_>>().join(", "), owner_file.display())),
    }
}

/// Whether a new character made by `account_id` gets the owner role: the
/// first character on the server, or the owning account's next one after the
/// owner character was deleted. Anything unreadable means no.
pub fn new_character_owns(account_id: &str, chars_dir: &Path, accounts_dir: &Path, owner_file: &Path) -> bool {
    let decide = || -> Result<bool, String> {
        Ok(match owner_on_record(owner_file, accounts_dir)? {
            Some(owner) => owner == account_id && owner_accounts(chars_dir)?.is_empty(),
            None => character_files(chars_dir)?.is_empty(),
        })
    };
    decide().unwrap_or_else(|e| {
        eprintln!("Cannot tell whether a new character owns the server ({e}); it does not.");
        false
    })
}

pub fn record_owner(owner_file: &Path, account_id: &str) -> Result<(), String> {
    if let Some(dir) = owner_file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&OwnerRecord { account_id: account_id.to_string() })
        .map_err(|e| e.to_string())?;
    crate::persist::write_atomic(owner_file, &text).map_err(|e| format!("{}: {e}", owner_file.display()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Perm {
    Set,
    Teleport,
    Shutdown,
    Reboot,
    Build,
    Events,
    SeeHidden,
    AiUnlimited,
    Roles,
}

impl Perm {
    pub const ALL: [Perm; 9] = [Perm::Set, Perm::Teleport, Perm::Shutdown, Perm::Reboot, Perm::Build,
                                Perm::Events, Perm::SeeHidden, Perm::AiUnlimited, Perm::Roles];

    pub fn name(self) -> &'static str {
        match self {
            Perm::Set         => "set",
            Perm::Teleport    => "teleport",
            Perm::Shutdown    => "shutdown",
            Perm::Reboot      => "reboot",
            Perm::Build       => "build",
            Perm::Events      => "events",
            Perm::SeeHidden   => "see_hidden",
            Perm::AiUnlimited => "ai_unlimited",
            Perm::Roles       => "roles",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Perm::Set         => "change a player's stats, skills and vitals (set)",
            Perm::Teleport    => "teleport / goto",
            Perm::Shutdown    => "shutdown, and reboot refresh (resets players)",
            Perm::Reboot      => "reboot",
            Perm::Build       => "world tools: ofind, mobgen, areainfo",
            Perm::Events      => "the event log",
            Perm::SeeHidden   => "room numbers and other hidden details",
            Perm::AiUnlimited => "no per-player limits on AI descriptions",
            Perm::Roles       => "make, change and grant roles (role)",
        }
    }

    pub fn parse(word: &str) -> Option<Perm> {
        Perm::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(word))
    }
}

/// The roles a server has made, by name. The owner role is not among them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Roles(BTreeMap<String, BTreeSet<Perm>>);

impl Roles {
    /// The roles a new server starts with.
    pub fn starting() -> Roles {
        use Perm::{AiUnlimited, Build, Events, Reboot, SeeHidden};
        Roles(BTreeMap::from([
            ("admin".to_string(), Perm::ALL.into_iter().collect()),
            ("dev".to_string(), [Reboot, Events, SeeHidden, Build, AiUnlimited].into()),
            ("builder".to_string(), [Build, SeeHidden].into()),
        ]))
    }

    /// The saved roles, or the starting roles when there is no file yet.
    pub fn load(path: &Path) -> Result<Roles, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let raw: BTreeMap<String, Vec<String>> =
                    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                if raw.contains_key(OWNER) {
                    return Err(format!("{}: '{OWNER}' is built in and may not be defined there", path.display()));
                }
                // A permission the code no longer has is skipped, not fatal,
                // so removing one never stops the server from starting.
                let roles = raw.into_iter().map(|(role, names)| {
                    let perms = names.iter().filter_map(|n| {
                        let p = Perm::parse(n);
                        if p.is_none() {
                            eprintln!("{}: role '{role}' names unknown permission '{n}'; skipped", path.display());
                        }
                        p
                    }).collect();
                    (role, perms)
                }).collect();
                Ok(Roles(roles))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Roles::starting()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::persist::write_atomic(path, &serde_json::to_string_pretty(self)?)
    }

    pub fn exists(&self, role: &str) -> bool {
        role == OWNER || self.0.contains_key(role)
    }

    /// The permissions a role grants; the owner's are all of them.
    pub fn perms_of(&self, role: &str) -> BTreeSet<Perm> {
        if role == OWNER {
            return Perm::ALL.into_iter().collect();
        }
        self.0.get(role).cloned().unwrap_or_default()
    }

    /// Everything a set of roles allows, combined.
    pub fn perms(&self, roles: &BTreeSet<String>) -> BTreeSet<Perm> {
        roles.iter().flat_map(|r| self.perms_of(r)).collect()
    }

    pub fn allows(&self, roles: &BTreeSet<String>, perm: Perm) -> bool {
        roles.iter().any(|r| r == OWNER || self.0.get(r).is_some_and(|p| p.contains(&perm)))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &BTreeSet<Perm>)> {
        self.0.iter()
    }

    pub(crate) fn create(&mut self, role: &str) {
        self.0.insert(role.to_string(), BTreeSet::new());
    }

    pub(crate) fn delete(&mut self, role: &str) {
        self.0.remove(role);
    }

    /// Adds or takes away a permission; false if the role is unknown.
    pub(crate) fn change(&mut self, role: &str, perm: Perm, grant: bool) -> bool {
        let Some(perms) = self.0.get_mut(role) else { return false };
        if grant { perms.insert(perm) } else { perms.remove(&perm) };
        true
    }
}

/// The permissions characters held before roles, kept to read older files.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyPermission {
    Player,
    Remort,
    Builder,
    Monitor,
    Dev,
    Admin,
}

/// The roles that stand for an older character's permissions.
pub fn roles_from_legacy(old: &[LegacyPermission]) -> BTreeSet<String> {
    old.iter().filter_map(|p| match p {
        LegacyPermission::Admin   => Some(OWNER),
        LegacyPermission::Dev     => Some("dev"),
        LegacyPermission::Builder => Some("builder"),
        _                         => None,
    }).map(str::to_string).collect()
}

/// A role name: lowercase letters, digits and '_', 2 to 24 long.
pub fn valid_role_name(name: &str) -> bool {
    (2..=24).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn owner_holds_everything_and_roles_combine() {
        let roles = Roles::starting();
        assert!(Perm::ALL.iter().all(|&p| roles.allows(&set(&[OWNER]), p)));
        let both = set(&["builder", "dev"]);
        assert!(roles.allows(&both, Perm::Reboot) && roles.allows(&both, Perm::Build));
        assert!(!roles.allows(&both, Perm::Set));
        assert!(!roles.allows(&set(&["gone"]), Perm::Build), "an unknown role allows nothing");
        assert_eq!(roles.perms(&set(&["builder"])), [Perm::Build, Perm::SeeHidden].into());
    }

    #[test]
    fn roles_change_and_round_trip() {
        let mut roles = Roles::default();
        roles.create("mod");
        assert!(roles.change("mod", Perm::Events, true));
        assert!(!roles.change("nobody", Perm::Events, true));
        let text = serde_json::to_string(&roles).unwrap();
        assert_eq!(text, r#"{"mod":["events"]}"#);
        assert_eq!(serde_json::from_str::<Roles>(&text).unwrap(), roles);
        roles.change("mod", Perm::Events, false);
        assert!(roles.perms_of("mod").is_empty());
    }

    #[test]
    fn loading_a_missing_file_gives_the_starting_roles_and_owner_cannot_be_defined() {
        let dir = std::env::temp_dir().join(format!("roles-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roles.json");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Roles::load(&path).unwrap(), Roles::starting());
        std::fs::write(&path, r#"{"owner":["set"]}"#).unwrap();
        assert!(Roles::load(&path).unwrap_err().contains("built in"));
        std::fs::write(&path, r#"{"mod":["fly","events"]}"#).unwrap();
        assert_eq!(Roles::load(&path).unwrap().perms_of("mod"), [Perm::Events].into(), "unknown permissions are skipped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shipped_roles_load_and_are_in_the_format_the_game_writes() {
        let path = Path::new(ROLES_FILE);
        let roles = Roles::load(path).unwrap();
        let shipped = std::fs::read_to_string(path).unwrap();
        assert_eq!(shipped.trim_end(), serde_json::to_string_pretty(&roles).unwrap(),
                   "a role change should rewrite only what changed");
    }

    #[test]
    fn the_owner_is_the_first_character_and_stays_with_its_account() {
        use crate::persist::{write_character, CharacterFile};
        let dir = std::env::temp_dir().join(format!("rustmud-owner-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let chars = dir.join("characters");
        let accounts = dir.join("accounts");
        let record = dir.join("owner.json");
        let owns = |account: &str| new_character_owns(account, &chars, &accounts, &record);
        let make = |id: &str, account: &str, roles: &[&str]| {
            let mut f: CharacterFile = serde_json::from_value(serde_json::json!({
                "id": id, "account_id": account, "name": id })).unwrap();
            f.roles = roles.iter().map(|r| r.to_string()).collect();
            write_character(&chars, &f).unwrap();
        };
        std::fs::create_dir_all(&accounts).unwrap();
        for account in ["bill", "stranger"] {
            std::fs::write(accounts.join(format!("{account}.json")),
                serde_json::json!({ "id": account, "username": account, "password_hash": "x" }).to_string()).unwrap();
        }

        assert!(owns("bill"), "the very first character");
        std::fs::create_dir_all(&chars).unwrap();
        std::fs::write(chars.join("seg.json.tmp"), "half written").unwrap();
        assert!(owns("bill"), "a leftover temporary file is not a character");
        make("seg", "bill", &[OWNER]);
        record_owner(&record, "bill").unwrap();
        make("ash", "stranger", &[]);
        assert!(!owns("stranger"));
        assert!(!owns("bill"), "the owner's second character is not owner");
        std::fs::remove_file(chars.join("seg.json")).unwrap();
        assert!(!owns("stranger"), "deleting the owner hands nothing to strangers");
        assert!(owns("bill"), "the owning account gets it back");
        std::fs::write(chars.join("bad.json"), "{").unwrap();
        assert!(!owns("bill"), "an unreadable character file fails closed");
        std::fs::remove_file(chars.join("bad.json")).unwrap();
        std::fs::write(&record, "not json").unwrap();
        assert!(!owns("bill"), "an unreadable record fails closed");

        std::fs::remove_file(&record).unwrap();
        make("seg", "bill", &[OWNER]);
        ensure_owner_record(&chars, &accounts, &record).unwrap();
        assert!(std::fs::read_to_string(&record).unwrap().contains("bill"), "older servers get a record");
        std::fs::remove_file(&record).unwrap();
        std::fs::write(chars.join("seg.json"), serde_json::json!({
            "id": "seg", "account_id": "bill", "name": "Seg", "permissions": ["player", "admin"] }).to_string()).unwrap();
        ensure_owner_record(&chars, &accounts, &record).unwrap();
        assert!(std::fs::read_to_string(&record).unwrap().contains("bill"), "older permissions count too");
        std::fs::remove_file(&record).unwrap();
        make("ash", "stranger", &[OWNER]);
        assert!(ensure_owner_record(&chars, &accounts, &record).unwrap_err().contains("several accounts"));
        assert!(!record.exists(), "no guess between two owners");

        record_owner(&record, "gone").unwrap();
        std::fs::remove_dir_all(&chars).unwrap();
        assert!(owns("stranger"), "after a wipe the record names nobody, so the first character owns again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_permissions_become_roles() {
        use LegacyPermission::*;
        assert_eq!(roles_from_legacy(&[Player, Admin]), set(&[OWNER]));
        assert_eq!(roles_from_legacy(&[Player, Dev, Builder, Remort, Monitor]), set(&["builder", "dev"]));
        assert!(roles_from_legacy(&[Player]).is_empty());
    }

    #[test]
    fn perm_names_parse_back() {
        for p in Perm::ALL {
            assert_eq!(Perm::parse(p.name()), Some(p));
        }
        assert_eq!(Perm::parse("SEE_HIDDEN"), Some(Perm::SeeHidden));
        assert_eq!(Perm::parse("fly"), None);
        assert!(valid_role_name("mod") && valid_role_name("night_mod2"));
        assert!(!valid_role_name("m") && !valid_role_name("Mod") && !valid_role_name("a-b"));
    }
}
