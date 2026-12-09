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
    fn the_shipped_roles_are_the_starting_roles_in_the_format_the_game_writes() {
        let path = Path::new(ROLES_FILE);
        assert_eq!(Roles::load(path).unwrap(), Roles::starting());
        let shipped = std::fs::read_to_string(path).unwrap();
        assert_eq!(shipped.trim_end(), serde_json::to_string_pretty(&Roles::starting()).unwrap(),
                   "a role change should rewrite only what changed");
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
