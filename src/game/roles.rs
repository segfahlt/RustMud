//! The `role` command (`design/roles.md`): list, make and change roles, and
//! give them to characters, online or off. Needs the `roles` permission, and
//! nobody can hand out a permission they do not hold.

use std::collections::BTreeSet;

use super::*;
use crate::persist::{load_character, write_character};
use crate::roles::{valid_role_name, Perm, OWNER};

const USAGE: &str = "Usage: role, role perms, role create|delete <role>, role grant|revoke <role> <perm>,\n\
    role assign|remove <player> <role>, role who <role>\n";

pub fn cmd_role(args: &str, client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, Perm::Roles) {
        return "Permission denied.\n".to_string();
    }
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.as_slice() {
        [] => list(state),
        ["perms"] => Perm::ALL.iter().map(|p| format!("  {:<13} {}\n", p.name(), p.describe())).collect(),
        ["create", role] => create(role, client_id, state),
        ["delete", role] => delete(role, client_id, state),
        ["grant", role, perm] => change(role, perm, true, client_id, state),
        ["revoke", role, perm] => change(role, perm, false, client_id, state),
        ["assign", player, role] => assign(player, role, true, client_id, state),
        ["remove", player, role] => assign(player, role, false, client_id, state),
        ["who", role] => who(role, state),
        _ => USAGE.to_string(),
    }
}

fn list(state: &GameState) -> String {
    let mut out = format!("{{W}}Roles{{/}}\n  {:<12} every permission (built in)\n", OWNER);
    for (name, perms) in state.roles.iter() {
        let names: Vec<&str> = perms.iter().map(|p| p.name()).collect();
        let shown = if names.is_empty() { "(none)".to_string() } else { names.join(", ") };
        out.push_str(&format!("  {name:<12} {shown}\n"));
    }
    out.push_str("'role perms' lists what each permission allows.\n");
    out
}

fn actor_perms(client_id: u32, state: &GameState) -> BTreeSet<Perm> {
    state.players.get(&client_id).map(|p| state.roles.perms(&p.roles)).unwrap_or_default()
}

fn actor_name(client_id: u32, state: &GameState) -> String {
    state.players.get(&client_id).map_or_else(String::new, |p| p.core.name.clone())
}

/// Saves the roles, and reports a failure to the admin rather than hiding it.
fn saved(state: &GameState, done: String) -> String {
    match state.roles.save(&state.roles_path) {
        Ok(()) => done,
        Err(e) => format!("{done}Could not save the roles ({e}); the change lasts until a restart.\n"),
    }
}

fn create(role: &str, client_id: u32, state: &mut GameState) -> String {
    if !valid_role_name(role) {
        return "A role name is 2 to 24 lowercase letters, digits or '_'.\n".to_string();
    }
    if state.roles.exists(role) {
        return format!("There is already a role called '{role}'.\n");
    }
    state.roles.create(role);
    eprintln!("ROLE: {} created role {role}", actor_name(client_id, state));
    saved(state, format!("Created role '{role}', with no permissions yet. Add some with 'role grant {role} <perm>'.\n"))
}

fn delete(role: &str, client_id: u32, state: &mut GameState) -> String {
    if role == OWNER {
        return "The owner role is built in and cannot be deleted.\n".to_string();
    }
    if !state.roles.exists(role) {
        return format!("There is no role called '{}'.\n", escape_player_text(role));
    }
    if !state.roles.perms_of(role).is_subset(&actor_perms(client_id, state)) {
        return format!("You can only delete a role whose permissions you hold yourself; '{role}' has more.\n");
    }
    state.roles.delete(role);
    for p in state.players.values_mut() {
        p.roles.remove(role);
    }
    let mut failed = Vec::new();
    for mut file in character_files(state).into_iter().filter(|f| f.roles.contains(role)) {
        file.roles.remove(role);
        if write_character(&state.chars_dir, &file).is_err() {
            failed.push(file.name);
        }
    }
    eprintln!("ROLE: {} deleted role {role}", actor_name(client_id, state));
    let mut done = format!("Deleted role '{role}'. Characters who held it lose it.\n");
    if !failed.is_empty() {
        done.push_str(&format!("Could not update {}; they lose it when they next log in.\n", failed.join(", ")));
    }
    saved(state, done)
}

fn change(role: &str, perm: &str, grant: bool, client_id: u32, state: &mut GameState) -> String {
    if role == OWNER {
        return "The owner role is built in and always holds every permission.\n".to_string();
    }
    if !state.roles.exists(role) {
        return format!("There is no role called '{}'.\n", escape_player_text(role));
    }
    let Some(perm) = Perm::parse(perm) else {
        return format!("There is no permission called '{}'. 'role perms' lists them.\n", escape_player_text(perm));
    };
    let mine = actor_perms(client_id, state);
    if !mine.contains(&perm) {
        return format!("You can only {} permissions you hold yourself, and you do not hold '{}'.\n",
            if grant { "grant" } else { "revoke" }, perm.name());
    }
    if !state.roles.perms_of(role).is_subset(&mine) {
        return format!("You can only change a role whose permissions you hold yourself; '{role}' has more.\n");
    }
    state.roles.change(role, perm, grant);
    let who = actor_name(client_id, state);
    let verb = if grant { "granted" } else { "revoked" };
    eprintln!("ROLE: {who} {verb} {} on role {role}", perm.name());
    let done = if grant { format!("Role '{role}' can now: {}.\n", perm.describe()) }
               else { format!("Role '{role}' can no longer: {}.\n", perm.describe()) };
    saved(state, done)
}

fn assign(player: &str, role: &str, give: bool, client_id: u32, state: &mut GameState) -> String {
    if role == OWNER {
        return "The owner role cannot be given or taken away with 'role'.\n".to_string();
    }
    if !state.roles.exists(role) {
        return format!("There is no role called '{}'.\n", escape_player_text(role));
    }
    if !state.roles.perms_of(role).is_subset(&actor_perms(client_id, state)) {
        return format!("You can only {} a role whose permissions you hold yourself; '{role}' has more.\n",
            if give { "assign" } else { "remove" });
    }
    let id = player.to_lowercase();
    // Character ids are the name in lowercase letters; anything else is not a
    // character, and must never reach a file path.
    let file = (!id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase()))
        .then(|| load_character(&state.chars_dir, &id)).flatten()
        .filter(|f| f.id == id);
    let Some(mut file) = file else {
        return format!("There is no character called '{}'.\n", escape_player_text(player));
    };
    let online = state.client_for_character(&id);
    let changed = if give { file.roles.insert(role.to_string()) } else { file.roles.remove(role) };
    if !changed {
        return format!("{} {} the role '{role}'.\n", file.name, if give { "already has" } else { "does not have" });
    }
    if let Err(e) = write_character(&state.chars_dir, &file) {
        return format!("Could not save {}'s character file ({e}); nothing changed.\n", file.name);
    }
    let who = actor_name(client_id, state);
    if let Some(c) = online {
        if let Some(p) = state.players.get_mut(&c) {
            p.roles = file.roles.clone();
        }
        let text = if give { format!("{{y}}{who} has given you the role '{role}'.{{/}}\n") }
                   else { format!("{{y}}{who} has taken the role '{role}' from you.{{/}}\n") };
        if c != client_id {
            state.push_outbox(c, text);
        }
    }
    eprintln!("ROLE: {who} {} role {role} {} {}", if give { "gave" } else { "took" }, if give { "to" } else { "from" }, file.name);
    if give { format!("{} now has the role '{role}'.\n", file.name) }
    else { format!("{} no longer has the role '{role}'.\n", file.name) }
}

/// Every character file in the characters folder.
fn character_files(state: &GameState) -> Vec<crate::persist::CharacterFile> {
    std::fs::read_dir(&state.chars_dir).into_iter().flatten().flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| e.path().file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .filter_map(|id| load_character(&state.chars_dir, &id))
        .collect()
}

fn who(role: &str, state: &GameState) -> String {
    if !state.roles.exists(role) {
        return format!("There is no role called '{}'.\n", escape_player_text(role));
    }
    let mut names: Vec<String> = character_files(state).into_iter()
        .filter(|f| f.roles.contains(role))
        .map(|f| f.name)
        .collect();
    names.sort();
    if names.is_empty() {
        return format!("Nobody has the role '{role}'.\n");
    }
    format!("Role '{role}': {}.\n", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::persist::CharacterFile;

    const ASH: u32 = 1;

    /// Tester is the owner; Ash, online, and Bo, offline, have character files
    /// in a temporary folder.
    fn state(dir: &std::path::Path) -> GameState {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        let mut s = make_state();
        s.chars_dir = dir.to_path_buf();
        s.roles_path = dir.join("roles.json");
        for (id, name) in [("tester", "Tester"), ("ash", "Ash"), ("bo", "Bo")] {
            let file: CharacterFile = serde_json::from_value(serde_json::json!({
                "id": id, "account_id": id, "name": name,
            })).unwrap();
            write_character(dir, &file).unwrap();
        }
        s.add_player(ASH, "ash", "Ash", start_loc());
        s.players.get_mut(&CLIENT).unwrap().roles = [OWNER.to_string()].into();
        s
    }

    fn dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rustmud-roles-{name}-{}", std::process::id()))
    }

    fn role(s: &mut GameState, who: u32, args: &str) -> String {
        execute(Command::Role(args.to_string()), who, s).0
    }

    #[test]
    fn make_a_role_grant_it_and_assign_it() {
        let d = dir("make");
        let mut s = state(&d);
        assert_eq!(role(&mut s, ASH, "create mod"), "Permission denied.\n");
        assert!(role(&mut s, CLIENT, "create mod").starts_with("Created role 'mod'"));
        assert_eq!(role(&mut s, CLIENT, "grant mod events"), "Role 'mod' can now: the event log.\n");
        assert_eq!(role(&mut s, CLIENT, "assign ash mod"), "Ash now has the role 'mod'.\n");
        assert!(s.can(ASH, Perm::Events) && !s.can(ASH, Perm::Set), "takes effect at once");
        let told: String = s.take_outbox().into_iter().filter(|(c, _)| *c == ASH).map(|(_, t)| t).collect();
        assert!(told.contains("Tester has given you the role 'mod'."), "{told}");
        assert!(load_character(&d, "ash").unwrap().roles.contains("mod"), "saved to the character file");
        assert_eq!(crate::roles::Roles::load(&s.roles_path).unwrap().perms_of("mod"), [Perm::Events].into());
        assert!(role(&mut s, CLIENT, "").contains("mod          events"));
        assert_eq!(role(&mut s, CLIENT, "who mod"), "Role 'mod': Ash.\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn offline_characters_and_deleted_roles() {
        let d = dir("offline");
        let mut s = state(&d);
        assert_eq!(role(&mut s, CLIENT, "assign bo builder"), "Bo now has the role 'builder'.\n");
        assert!(load_character(&d, "bo").unwrap().roles.contains("builder"));
        assert_eq!(role(&mut s, CLIENT, "remove bo builder"), "Bo no longer has the role 'builder'.\n");
        assert_eq!(role(&mut s, CLIENT, "remove bo builder"), "Bo does not have the role 'builder'.\n");
        assert_eq!(role(&mut s, CLIENT, "assign nobody builder"), "There is no character called 'nobody'.\n");
        role(&mut s, CLIENT, "assign ash dev");
        role(&mut s, CLIENT, "assign bo dev");
        assert!(s.can(ASH, Perm::Reboot));
        role(&mut s, CLIENT, "delete dev");
        assert!(!s.can(ASH, Perm::Reboot), "a deleted role allows nothing");
        assert!(!load_character(&d, "bo").unwrap().roles.contains("dev"), "and is gone from the files");
        role(&mut s, CLIENT, "create dev");
        role(&mut s, CLIENT, "grant dev set");
        assert!(!s.can(ASH, Perm::Set), "a new role of the same name is not inherited");
        assert_eq!(role(&mut s, CLIENT, "who dev"), "Nobody has the role 'dev'.\n");
        assert_eq!(role(&mut s, CLIENT, "assign ../bo builder"), "There is no character called '../bo'.\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nobody_climbs_above_themselves() {
        let d = dir("climb");
        let mut s = state(&d);
        role(&mut s, CLIENT, "create rolekeeper");
        role(&mut s, CLIENT, "grant rolekeeper roles");
        role(&mut s, CLIENT, "assign ash rolekeeper");
        assert_eq!(role(&mut s, ASH, "grant rolekeeper shutdown"),
                   "You can only grant permissions you hold yourself, and you do not hold 'shutdown'.\n");
        assert!(role(&mut s, ASH, "assign ash admin").starts_with("You can only assign a role whose permissions"));
        assert!(role(&mut s, ASH, "delete admin").starts_with("You can only delete a role"));
        assert!(role(&mut s, ASH, "revoke admin roles").starts_with("You can only change a role"), "nor weaken one above");
        assert_eq!(role(&mut s, ASH, "grant modd roles"), "There is no role called 'modd'.\n");
        assert_eq!(role(&mut s, ASH, "create helper"), "Created role 'helper', with no permissions yet. Add some with 'role grant helper <perm>'.\n");
        assert_eq!(role(&mut s, ASH, "assign bo helper"), "Bo now has the role 'helper'.\n", "a role within your own");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_owner_role_is_untouchable() {
        let d = dir("owner");
        let mut s = state(&d);
        assert_eq!(role(&mut s, CLIENT, "delete owner"), "The owner role is built in and cannot be deleted.\n");
        assert_eq!(role(&mut s, CLIENT, "revoke owner set"), "The owner role is built in and always holds every permission.\n");
        assert_eq!(role(&mut s, CLIENT, "assign ash owner"), "The owner role cannot be given or taken away with 'role'.\n");
        assert_eq!(role(&mut s, CLIENT, "create owner"), "There is already a role called 'owner'.\n");
        assert_eq!(role(&mut s, CLIENT, "create Bad-Name"), "A role name is 2 to 24 lowercase letters, digits or '_'.\n");
        assert_eq!(role(&mut s, CLIENT, "grant admin fly"), "There is no permission called 'fly'. 'role perms' lists them.\n");
        assert!(role(&mut s, CLIENT, "perms").contains("see_hidden"));
        assert_eq!(role(&mut s, CLIENT, "frob"), USAGE);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn admin_commands_go_through_execute_and_check_permissions() {
        let d = dir("exec");
        let mut s = state(&d);
        let (out, _) = execute(Command::GotoPlayer("tester".into()), ASH, &mut s);
        assert_eq!(out, "Permission denied.\n");
        let (out, _) = execute(Command::Set("tester str 5".into()), ASH, &mut s);
        assert_eq!(out, "Permission denied.\n");
        role(&mut s, CLIENT, "assign ash admin");
        let (out, _) = execute(Command::GotoPlayer("tester".into()), ASH, &mut s);
        assert_eq!(out, "You are already where Tester is.\n");
        let _ = std::fs::remove_dir_all(&d);
    }
}
