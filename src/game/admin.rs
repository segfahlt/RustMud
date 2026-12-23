use std::path::Path;

use super::*;
use crate::persist::{load_all_player_saves, PLAYERS_DIR};
use crate::roles::Perm;

/// One entry per copy of `id` in `objects`, at any depth: " x3" for a
/// stack, " (in bag)" naming the container that holds it.
fn count_in_objects(objects: &[crate::world::ObjectInstance], id: &str) -> Vec<String> {
    fn walk(objects: &[crate::world::ObjectInstance], id: &str, inside: Option<&str>, hits: &mut Vec<String>) {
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
fn holder_lines(name: &str, inventory: &[crate::world::ObjectInstance], locker: &[crate::world::ObjectInstance],
                equipment: &crate::mob::Equipment, id: &str) -> Vec<String> {
    let mut lines: Vec<String> = count_in_objects(inventory, id).into_iter()
        .map(|h| format!("    {:<16} inventory{}", name, h))
        .collect();
    lines.extend(count_in_objects(locker, id).into_iter().map(|h| format!("    {:<16} locker{}", name, h)));
    for slot in crate::world::object::EquipSlot::all() {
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
    let empty: [crate::world::ObjectInstance; 0] = [];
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

pub fn builder_report(cmd: Command, client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Build) {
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

pub fn event_log(count: usize, client_id: u32, state: &GameState) -> String {
    if state.can(client_id, Perm::Events) {
        crate::events::log_report(state, count)
    } else {
        "Permission denied.\n".to_string()
    }
}

fn plain_char_id(name: &str) -> Option<String> {
    let id = name.to_lowercase();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase())).then_some(id)
}

fn format_location(loc: PlayerLocation) -> String {
    match loc {
        PlayerLocation::Room { room_id } => format!("room {room_id}"),
        PlayerLocation::Area { zone_q, zone_r, area_id } => format!("area {zone_q},{zone_r},{area_id}"),
    }
}

pub fn cmd_players(client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Roles) {
        return "Permission denied.\n".to_string();
    }
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    let mut unreadable = Vec::new();
    let entries = match std::fs::read_dir(&state.chars_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return "No characters found.\n".to_string(),
        Err(e) => return format!("Could not read characters folder: {e}\n"),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        match crate::persist::read_character(&path) {
            Ok(cf) => {
                let status = match state.client_for_character(&cf.id).and_then(|cid| state.players.get(&cid)) {
                    Some(p) => format!("online ({})", format_location(p.core.location)),
                    None    => "offline".to_string(),
                };
                let roles = if cf.roles.is_empty() {
                    "-".to_string()
                } else {
                    cf.roles.iter().cloned().collect::<Vec<_>>().join(", ")
                };
                rows.push((cf.name, cf.account_id, status, roles));
            }
            Err(_) => {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    unreadable.push(stem.to_string());
                }
            }
        }
    }
    rows.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    unreadable.sort();
    if rows.is_empty() && unreadable.is_empty() {
        return "No characters found.\n".to_string();
    }
    let online_count = rows.iter().filter(|r| r.2.starts_with("online")).count();
    let mut out = format!("{{W}}Characters{{/}} {{K}}({} total, {{G}}{} online{{K}}){{/}}\n", rows.len(), online_count);
    for (name, account, status, roles) in &rows {
        let is_online = status.starts_with("online");
        let name_col = if is_online {
            format!("{{C}}{name:<18}{{/}}")
        } else {
            format!("{{w}}{name:<18}{{/}}")
        };
        let status_col = if is_online {
            format!("{{G}}{status:<26}{{/}}")
        } else {
            format!("{{K}}{status:<26}{{/}}")
        };
        let roles_col = if roles == "-" {
            "{K}-{/}".to_string()
        } else if roles.split(", ").any(|r| r == crate::roles::OWNER || r == "admin") {
            format!("{{Y}}{roles}{{/}}")
        } else {
            format!("{{c}}{roles}{{/}}")
        };
        out.push_str(&format!("  {name_col} {{K}}acct:{{/}} {account:<16} {status_col} {{K}}roles:{{/}} {roles_col}\n"));
    }
    for bad in &unreadable {
        out.push_str(&format!("  {{R}}{bad:<18} (unreadable character file){{/}}\n"));
    }
    out
}

pub fn cmd_delchar(name: &str, confirmed: bool, client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, Perm::Shutdown) {
        return "Permission denied.\n".to_string();
    }
    let Some(id) = plain_char_id(name) else {
        return format!("There is no character called '{}'.\n", escape_player_text(name));
    };
    let Some(cf) = crate::persist::load_character(&state.chars_dir, &id).filter(|f| f.id == id) else {
        return format!("There is no character called '{}'.\n", escape_player_text(name));
    };
    if cf.roles.contains(crate::roles::OWNER) {
        return format!("{} holds the owner role and cannot be deleted with 'delchar'.\n", cf.name);
    }
    if state.client_for_character(&id).is_some() {
        return format!("{} is currently online. Have them quit first.\n", cf.name);
    }
    if !confirmed {
        let roles = if cf.roles.is_empty() {
            "none".to_string()
        } else {
            cf.roles.iter().cloned().collect::<Vec<_>>().join(", ")
        };
        return format!(
            "{{R}}Delete {} permanently?{{/}} (account: {}, roles: {})\n\
             This removes the character, its save, and every item bound to it.\n\
             To proceed, type: delchar {} confirm\n",
            cf.name, cf.account_id, roles, cf.id,
        );
    }
    if let Err(e) = crate::persist::delete_character(
        &state.accounts_dir, &state.chars_dir, &state.players_dir, &cf.account_id, &cf.id,
    ) {
        eprintln!("ADMIN: failed to delete character '{}': {e}", cf.id);
        return format!("Could not delete {}: {e}\n", cf.name);
    }
    let purge = crate::persist::remove_bound_from_saves(&state.players_dir, &cf.id);
    for file in &purge.failed {
        eprintln!("ADMIN: could not check {file} for items bound to '{}'", cf.id);
    }
    let destroyed = state.remove_bound(&cf.id) + purge.removed;
    state.forget_character(&cf.id);
    let actor = state.players.get(&client_id).map_or_else(String::new, |p| p.core.name.clone());
    eprintln!("ADMIN: {actor} deleted character '{}' (account '{}'); {destroyed} bound item(s) destroyed",
        cf.id, cf.account_id);
    let mut out = format!("Deleted {} (account '{}').", cf.name, cf.account_id);
    if destroyed > 0 {
        out.push_str(&format!(" {destroyed} bound item(s) destroyed."));
    }
    out.push('\n');
    out
}

pub fn cmd_set_password(account: &str, password: &str, client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Shutdown) {
        return "Permission denied.\n".to_string();
    }
    let id = account.to_lowercase();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return format!("There is no account called '{}'.\n", escape_player_text(account));
    }
    if password.len() < 8 {
        return "Password must be at least 8 characters.\n".to_string();
    }
    let mut acct = match crate::persist::load_account(&state.accounts_dir, &id) {
        Ok(Some(a)) => a,
        Ok(None) => return format!("There is no account called '{}'.\n", escape_player_text(account)),
        Err(e) => return format!("Could not load account '{}': {e}\n", escape_player_text(&id)),
    };
    acct.password_hash = crate::persist::hash_password(password);
    if let Err(e) = crate::persist::write_account(&state.accounts_dir, &acct) {
        return format!("Could not save account '{}': {e}\n", escape_player_text(&id));
    }
    let actor = state.players.get(&client_id).map_or_else(String::new, |p| p.core.name.clone());
    eprintln!("ADMIN: {actor} reset password for account '{id}'");
    format!("Password updated for account '{}'.\n", acct.username)
}

pub fn cmd_password(current: &str, new_password: &str, client_id: u32, state: &GameState) -> String {
    let Some(player) = state.players.get(&client_id) else {
        return "You are not in the world.\n".to_string();
    };
    let Some(cf) = crate::persist::load_character(&state.chars_dir, &player.character_id) else {
        return "Could not find your character file.\n".to_string();
    };
    let mut acct = match crate::persist::load_account(&state.accounts_dir, &cf.account_id) {
        Ok(Some(a)) => a,
        Ok(None) => return "Could not find your account.\n".to_string(),
        Err(e) => return format!("Could not load your account: {e}\n"),
    };
    if !crate::persist::verify_password(current, &acct.password_hash) {
        return "Current password is incorrect.\n".to_string();
    }
    if new_password.len() < 8 {
        return "New password must be at least 8 characters.\n".to_string();
    }
    if new_password == current {
        return "New password must be different from your current password.\n".to_string();
    }
    acct.password_hash = crate::persist::hash_password(new_password);
    if let Err(e) = crate::persist::write_account(&state.accounts_dir, &acct) {
        return format!("Could not save your account: {e}\n");
    }
    eprintln!("ACCOUNT: {} changed password for account '{}'", player.core.name, cf.account_id);
    "Your password has been updated.\n".to_string()
}

pub fn cmd_osearch(args: &str, client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.as_slice() {
        ["-flag"] => {
            use crate::world::object::ObjectFlag::*;
            let mut vals: Vec<&str> = [
                NoDrop, NoSell, NoGive, NoTrade, Bonded,
                EarthOrigin, CorporateIssue, SettlerMade, AlienMade, Salvaged,
                Stackable, TwoHanded, LightSource, Perishable, Restricted,
                Hidden, Quest, Personal, Closeable, ClearingTool,
            ].iter().map(super::ohelp::obj_flag_label).collect();
            vals.sort();
            return format!("{{Y}}Flags:{{/}}\n  {}\n", vals.join(", "));
        }
        ["-cat"] => {
            use crate::world::object::ObjectCategory::*;
            let mut vals: Vec<&str> = [
                Weapon, Armor, Tool, Consumable, Component, Container, Data,
                Currency, TradeGood, Quest, Bonded, Structural, CraftingStation,
                Environmental, Toggle, Commerce, Coherence,
            ].iter().map(super::ohelp::obj_category_label).collect();
            vals.sort();
            return format!("{{Y}}Categories:{{/}}\n  {}\n", vals.join(", "));
        }
        ["-mat"] => {
            use crate::world::object::Material::*;
            let mut vals: Vec<&str> = [
                Metal, Composite, Fabric, Organic, AlienOrganic,
                Electronic, Paper, Ceramic, Crystal, Unknown,
            ].iter().map(super::ohelp::obj_material_label).collect();
            vals.sort();
            return format!("{{Y}}Materials:{{/}}\n  {}\n", vals.join(", "));
        }
        ["-slot"] => {
            let mut vals: Vec<&str> = crate::world::object::EquipSlot::all()
                .iter().map(|s| s.label()).collect();
            vals.sort();
            return format!("{{Y}}Equip slots:{{/}}\n  {}\n", vals.join(", "));
        }
        _ => {}
    }
    let (mode, needle) = match words.as_slice() {
        ["-flag", rest @ ..] if !rest.is_empty() => ("flag", rest.join(" ").to_lowercase()),
        ["-cat",  rest @ ..] if !rest.is_empty() => ("cat",  rest.join(" ").to_lowercase()),
        ["-mat",  rest @ ..] if !rest.is_empty() => ("mat",  rest.join(" ").to_lowercase()),
        ["-slot", rest @ ..] if !rest.is_empty() => ("slot", rest.join(" ").to_lowercase()),
        _ => ("any", args.trim().to_lowercase()),
    };
    if needle.is_empty() {
        return "Usage: osearch <text> | -flag <flag> | -cat <cat> | -mat <mat> | -slot <slot>\n".to_string();
    }
    let flag_matches = |t: &ObjectTemplate, q: &str| {
        t.flags.iter().any(|f| {
            let lbl = super::ohelp::obj_flag_label(f).to_lowercase();
            lbl.contains(q) || lbl.replace('_', "").contains(&q.replace('_', ""))
        })
    };
    let mut hits: Vec<&ObjectTemplate> = state.world.object_registry.values()
        .filter(|t| {
            let cat = super::ohelp::obj_category_label(&t.category).to_lowercase();
            let mat = super::ohelp::obj_material_label(&t.material).to_lowercase();
            let slot = t.equip_slot.as_ref().map(|s| s.label().to_lowercase()).unwrap_or_default();
            match mode {
                "flag" => flag_matches(t, &needle),
                "cat"  => cat.contains(&needle),
                "mat"  => mat.contains(&needle),
                "slot" => slot.contains(&needle),
                _ => t.id.to_lowercase().contains(&needle)
                    || t.short.to_lowercase().contains(&needle)
                    || t.names.iter().any(|n| n.to_lowercase().contains(&needle))
                    || t.description.to_lowercase().contains(&needle)
                    || flag_matches(t, &needle)
                    || cat.contains(&needle)
                    || mat.contains(&needle)
                    || slot.contains(&needle),
            }
        })
        .collect();
    let shown_args = escape_player_text(args);
    if hits.is_empty() {
        return format!("No objects match '{shown_args}'.\n");
    }
    hits.sort_by_key(|t| t.id.as_str());
    let mut out = format!("{{Y}}osearch:{{/}} {shown_args}  {{K}}({} match{}){{/}}\n\n",
        hits.len(), if hits.len() == 1 { "" } else { "es" });
    for t in hits {
        let flags: Vec<&str> = t.flags.iter().map(super::ohelp::obj_flag_label).collect();
        let flags_str = if flags.is_empty() { String::new() } else { format!("  {{K}}[{}]{{/}}", flags.join(", ")) };
        out.push_str(&format!(
            "  {{c}}{:<24}{{/}} {:<32} {{K}}{}/{}{{/}}{flags_str}\n",
            t.id,
            t.short,
            super::ohelp::obj_category_label(&t.category),
            super::ohelp::obj_material_label(&t.material),
        ));
    }
    out
}

pub fn cmd_give(args: &str, client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, Perm::Set) {
        return "Permission denied.\n".to_string();
    }
    let words: Vec<&str> = args.split_whitespace().collect();
    let (target_id, template_id, qty): (u32, String, u32) = match words.as_slice() {
        [tid] => (client_id, tid.to_lowercase(), 1),
        [tid, n] if n.chars().all(|c| c.is_ascii_digit()) => {
            let count = n.parse::<u32>().unwrap_or(0).clamp(1, 20);
            (client_id, tid.to_lowercase(), count)
        }
        [player, tid] => {
            let Some(cid) = state.find_player_by_name(player) else {
                return format!("'{}' is not online.\n", escape_player_text(player));
            };
            (cid, tid.to_lowercase(), 1)
        }
        [player, tid, n] if n.chars().all(|c| c.is_ascii_digit()) => {
            let Some(cid) = state.find_player_by_name(player) else {
                return format!("'{}' is not online.\n", escape_player_text(player));
            };
            let count = n.parse::<u32>().unwrap_or(0).clamp(1, 20);
            (cid, tid.to_lowercase(), count)
        }
        _ => return "Usage: give [<player>] <template_id> [count]\n".to_string(),
    };
    let Some(tmpl) = state.world.object_registry.get(&template_id).cloned() else {
        return format!("No object template '{template_id}'. Try 'osearch {template_id}'.\n");
    };
    let target_name = state.players.get(&target_id).map_or_else(String::new, |p| p.core.name.clone());
    let actor_name = state.players.get(&client_id).map_or_else(String::new, |p| p.core.name.clone());
    let stackable = tmpl.flags.contains(&ObjectFlag::Stackable);
    {
        let p = state.players.get_mut(&target_id).unwrap();
        if stackable {
            if let Some(existing) = p.inventory.iter_mut().find(|o| o.template_id == template_id) {
                existing.quantity = existing.quantity.saturating_add(qty);
            } else {
                let mut obj = ObjectInstance::new(&template_id);
                obj.quantity = qty;
                p.inventory.push(obj);
            }
        } else {
            for _ in 0..qty {
                p.inventory.push(ObjectInstance::new(&template_id));
            }
        }
    }
    eprintln!("ADMIN: {actor_name} gave {qty}x '{template_id}' to {target_name}");
    if target_id != client_id {
        state.push_outbox(target_id, format!("{{y}}{actor_name} gives you {} (x{qty}).{{/}}\n", tmpl.short));
        format!("Gave {qty}x {} ({template_id}) to {target_name}.\n", tmpl.short)
    } else if qty == 1 {
        format!("You conjure {} ({template_id}).\n", tmpl.short)
    } else {
        format!("You conjure {qty}x {} ({template_id}).\n", tmpl.short)
    }
}

pub fn cmd_moblist(args: &str, client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let words: Vec<&str> = args.split_whitespace().collect();
    let filter_zone: Option<HexCoord> = match words.as_slice() {
        [] | ["all"] => None,
        ["here"] | ["zone"] => {
            let Some(loc) = state.players.get(&client_id).map(|p| p.core.location) else {
                return "You are not in the world.\n".to_string();
            };
            match loc.as_area_ref() {
                Some(r) => Some(r.zone),
                None => return "You are inside a building; pass zone coords like 'moblist 0 -1'.\n".to_string(),
            }
        }
        [qs, rs] => {
            let (Ok(q), Ok(r)) = (qs.parse::<i32>(), rs.parse::<i32>()) else {
                return "Usage: moblist [here | <q> <r>]\n".to_string();
            };
            Some(HexCoord::new(q, r))
        }
        _ => return "Usage: moblist [here | <q> <r>]\n".to_string(),
    };

    let mut mobs: Vec<&crate::mob::MonsterInstance> = state.monsters.values()
        .filter(|m| !m.dead)
        .filter(|m| match (filter_zone, m.core.location) {
            (None, _) => true,
            (Some(z), PlayerLocation::Area { zone_q, zone_r, .. }) => zone_q == z.q && zone_r == z.r,
            (Some(_), PlayerLocation::Room { .. }) => false,
        })
        .collect();
    mobs.sort_by_key(|m| m.id);

    let title = match filter_zone {
        None => "Live Creatures — Entire World".to_string(),
        Some(z) => {
            let zname = state.world.get_zone_name(z).unwrap_or("unknown");
            format!("Live Creatures — {zname} ({},{})", z.q, z.r)
        }
    };
    let mut out = format!("{{W}}{title}{{/}} {{K}}({} alive){{/}}\n", mobs.len());
    out.push_str(&format!("{{K}}{}{{/}}\n", "─".repeat(76)));
    if mobs.is_empty() {
        out.push_str("  No live creatures.\n");
        return out;
    }
    for m in mobs {
        let stage = m.stage.label();
        let stage_col = match m.stage {
            crate::world::LifeStage::Juvenile => format!("{{G}}{stage:<8}{{/}}"),
            crate::world::LifeStage::Adult    => format!("{{C}}{stage:<8}{{/}}"),
            crate::world::LifeStage::Elder    => format!("{{y}}{stage:<8}{{/}}"),
        };
        let hp = format!("{}/{}", m.core.health, m.core.max_health);
        let loc = format_location(m.core.location);
        let age_days = m.age_game_secs / 86_400.0;
        let int_tag = if m.stats.int >= 9 { format!(" {{M}}[int:{}]{{/}}", m.stats.int) } else { String::new() };
        out.push_str(&format!(
            "  {{K}}#{:<4}{{/}} {stage_col} {{C}}{:<18}{{/}} {{K}}hp:{{/}} {hp:<8} {{K}}{loc:<15}{{/}} {{K}}age:{{/}} {age_days:.1}d{int_tag}\n",
            m.id, m.template_id
        ));
    }
    out
}

pub fn cmd_mobtemplates(client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for m in state.monsters.values().filter(|m| !m.dead) {
        *counts.entry(m.template_id.as_str()).or_insert(0) += 1;
    }
    let mut templates: Vec<&crate::world::MonsterTemplate> = state.world.mob_registry.values().collect();
    templates.sort_by_key(|t| t.id.as_str());
    let mut out = format!("{{W}}Mob Templates{{/}} {{K}}({} total){{/}}\n", templates.len());
    out.push_str(&format!("{{K}}{}{{/}}\n", "─".repeat(76)));
    if templates.is_empty() {
        out.push_str("  No mob templates registered.\n");
        return out;
    }
    for t in templates {
        let live = counts.get(t.id.as_str()).copied().unwrap_or(0);
        let tier = format!("{:?}", t.food_chain_tier).to_lowercase();
        let hp = format!("{}-{}", t.health_min, t.health_max);
        let mut flags = Vec::new();
        if t.aggressive { flags.push("aggro"); }
        if t.wanders { flags.push("wanders"); }
        if t.generated { flags.push("gen"); }
        let flag_str = if flags.is_empty() { String::new() } else { format!("  {{y}}[{}]{{/}}", flags.join(", ")) };
        let live_col = if live > 0 { format!("{{G}}{live:>3}{{/}}") } else { format!("{{K}}{live:>3}{{/}}") };
        out.push_str(&format!(
            "  {{C}}{:<18}{{/}} {:<20} {{K}}{tier:<10}{{/}} hp:{hp:<7} live:{live_col}{flag_str}\n",
            t.id, t.short
        ));
    }
    out
}

/// Staff command (`Perm::Build`): fully restores HP, stamina, Exposure and Composure.
pub fn cmd_heal(target: Option<&str>, client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let tid = match target {
        Some(name) => match state.find_player_by_name(name) {
            Some(id) => id,
            None => return format!("No online player named '{}'.\n", escape_player_text(name)),
        },
        None => client_id,
    };
    let stats_cfg = state.stats_cfg.clone();
    let Some(t_name) = state.players.get_mut(&tid).map(|p| {
        p.core.health = p.core.max_health;
        p.stats.stamina = p.max_stamina(&stats_cfg);
        p.stats.exposure = 0.0;
        p.stats.composure = 100.0;
        p.core.name.clone()
    }) else {
        return "No such player online.\n".to_string();
    };
    if tid == client_id {
        "{G}You are fully healed (HP, stamina, Exposure cleared, Composure 100).{/}\n".to_string()
    } else {
        state.push_outbox(tid, "{G}A warm wave washes over you — you are fully healed!{/}\n".to_string());
        format!("{{G}}{t_name} is fully healed.{{/}}\n")
    }
}

pub fn cmd_inspect(target: &str, client_id: u32, state: &GameState) -> String {
    if !state.can(client_id, Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let q = target.trim().to_lowercase();
    if let Some(num) = q.strip_prefix('#') {
        let Ok(id) = num.parse::<u32>() else {
            return format!("Invalid mob ID '{}'.\n", escape_player_text(target));
        };
        let Some(m) = state.monsters.get(&id).filter(|m| !m.dead) else {
            return format!("No live creature with ID #{id}.\n");
        };
        return format_mob_inspect(m, state);
    }
    let Some(loc) = state.players.get(&client_id).map(|p| p.core.location) else {
        return "You are not in the world.\n".to_string();
    };
    if let Some(m) = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc)
        .find(|m| state.world.mob_registry.get(&m.template_id).is_some_and(|t| t.matches_name(&q))
            || m.core.name.to_lowercase().contains(&q))
    {
        return format_mob_inspect(m, state);
    }
    if let Some(npc) = state.npcs.iter()
        .filter(|n| n.location == loc)
        .find(|n| n.id == q || state.world.npc_templates.get(&n.id).is_some_and(|t| t.match_rank(&q).is_some()))
    {
        let Some(t) = state.world.npc_templates.get(&npc.id) else { return String::new() };
        let mut out = format!("{{W}}{}{{/}} {{K}}[NPC: {}]{{/}}\n{{K}}{}{{/}}\n", t.short, t.id, "─".repeat(60));
        out.push_str(&format!("  {{c}}Location:{{/}}   {}\n", format_location(npc.location)));
        if let Some(f) = &t.faction { out.push_str(&format!("  {{c}}Faction:{{/}}    {f:?}\n")); }
        if let Some(p) = &t.profession { out.push_str(&format!("  {{c}}Profession:{{/}} {p}\n")); }
        if let Some(teaches) = &t.teaches {
            let gap = u32::from(state.skills_cfg.training.teaching.below_teacher);
            let list: Vec<String> = teaches.skills.iter()
                .map(|(id, &v)| format!("{id} {v} (cap {})", v.saturating_sub(gap)))
                .collect();
            out.push_str(&format!("  {{c}}Teaches:{{/}}    {}\n", list.join(", ")));
        }
        return out;
    }
    if let Some(cid) = state.find_player_by_name(&q) && let Some(p) = state.players.get(&cid) {
        let a = &p.stats.abilities;
        let fmt_stat = |lbl: &str, v: u8| format!("{lbl} {v:>2} ({:+})", crate::stats::modifier(v));
        let mut out = format!("{{W}}{}{{/}} {{K}}[Player: {}]{{/}}\n{{K}}{}{{/}}\n", p.core.name, p.character_id, "─".repeat(60));
        out.push_str(&format!("  {{c}}Location:{{/}} {}\n", format_location(p.core.location)));
        out.push_str(&format!("  {{c}}Vitals:{{/}}   HP {}/{}  Stamina {}/{}\n",
            p.core.health, p.core.max_health, p.stats.stamina, p.max_stamina(&state.stats_cfg)));
        out.push_str(&format!("  {{c}}Stats:{{/}}    {}  {}  {}\n",
            fmt_stat("STR", a.str), fmt_stat("DEX", a.dex), fmt_stat("CON", a.con)));
        out.push_str(&format!("            {}  {}  {}\n",
            fmt_stat("INT", a.int), fmt_stat("WIS", a.wis), fmt_stat("CHA", a.cha)));
        out.push_str(&format!("  {{c}}Eye:{{/}}      Attunement {:.1}  Exposure {:.1}  Composure {:.1}  Friction {:.1}\n",
            p.stats.attunement, p.stats.exposure, p.stats.composure, p.stats.friction));
        out.push_str(&format!("  {{c}}Insight:{{/}}  {}\n", p.study.insight));
        let roles: Vec<&str> = p.roles.iter().map(String::as_str).collect();
        out.push_str(&format!("  {{c}}Roles:{{/}}    {}\n", if roles.is_empty() { "-".to_string() } else { roles.join(", ") }));
        return out;
    }
    format!("No mob, NPC, or online player matching '{}'.\n", escape_player_text(target))
}

fn format_mob_inspect(m: &crate::mob::MonsterInstance, state: &GameState) -> String {
    let tmpl = state.world.mob_registry.get(&m.template_id);
    let s = &m.stats;
    let fmt_stat = |lbl: &str, v: u8| format!("{lbl} {v:>2} ({:+})", crate::world::MobStats::modifier(v));
    let mut out = format!("{{W}}{}{{/}} {{K}}[Mob #{} · {}]{{/}}\n{{K}}{}{{/}}\n",
        capitalize(&m.core.name), m.id, m.template_id, "─".repeat(60));
    out.push_str(&format!("  {{c}}Location:{{/}}  {}\n", format_location(m.core.location)));
    out.push_str(&format!("  {{c}}Stage:{{/}}     {}  {{K}}(age {:.2}d, mate cd {:.2}d){{/}}\n",
        m.stage.label(), m.age_game_secs / 86_400.0, m.mate_cooldown_game_secs / 86_400.0));
    out.push_str(&format!("  {{c}}HP:{{/}}        {}/{}\n", m.core.health, m.core.max_health));
    out.push_str(&format!("  {{c}}Stats:{{/}}     {}  {}  {}\n",
        fmt_stat("STR", s.str), fmt_stat("DEX", s.dex), fmt_stat("CON", s.con)));
    out.push_str(&format!("             {}  {}  {}   {{C}}COH {}{{/}}\n",
        fmt_stat("INT", s.int), fmt_stat("WIS", s.wis), fmt_stat("CHA", s.cha), s.coherence));
    if let Some(t) = tmpl {
        out.push_str(&format!("  {{c}}Tier:{{/}}      {:?}  {{c}}Combat:{{/}} atk {} def {} dmg {}-{} ({:?}) flee {}%\n",
            t.food_chain_tier, t.combat.attack, t.combat.defense,
            t.combat.damage_min, t.combat.damage_max, t.combat.attack_type, t.flee_threshold));
        let mut flags = Vec::new();
        if t.aggressive { flags.push("aggressive"); }
        if t.calls_for_help { flags.push("calls_for_help"); }
        if t.wanders { flags.push("wanders"); }
        if t.stationary { flags.push("stationary"); }
        if t.generated { flags.push("generated"); }
        out.push_str(&format!("  {{c}}Flags:{{/}}     {}\n",
            if flags.is_empty() { "none".to_string() } else { flags.join(", ") }));
        if !t.loot_table.is_empty() {
            let entries: Vec<String> = t.loot_table.iter().map(|e| {
                let qty = if e.qty_min == e.qty_max {
                    format!("x{}", e.qty_min)
                } else {
                    format!("x{}-{}", e.qty_min, e.qty_max)
                };
                format!("{} {}% ({qty})", e.template_id, e.chance)
            }).collect();
            out.push_str(&format!("  {{c}}Loot:{{/}}      {}% roll — {}\n",
                t.chance_of_loot, entries.join(", ")));
        }
    }
    if let Some(w) = &m.equipment.main_hand {
        let wname = state.world.object_registry.get(&w.template_id)
            .map_or(w.template_id.as_str(), |t| t.short.as_str());
        out.push_str(&format!("  {{c}}Wielding:{{/}}  {wname}\n"));
    }
    if !m.parent_ids.is_empty() {
        out.push_str(&format!("  {{c}}Parents:{{/}}   {:?}\n", m.parent_ids));
    }
    if !m.memory.is_empty() {
        out.push_str(&format!("  {{c}}Memory:{{/}}    {}\n", m.memory.join(", ")));
    }
    if let Some(cid) = m.combat_target {
        let who = state.players.get(&cid).map_or_else(|| format!("client {cid}"), |p| p.core.name.clone());
        out.push_str(&format!("  {{R}}Fighting:{{/}}  {who}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_player() -> GameState {
        let mut world = World::new();
        let mut zone = crate::world::Zone::new(HexCoord::new(0, 0), "Z", "");
        zone.add_area(crate::world::Area { id: 1, name: "Here".to_string(), ..Default::default() });
        world.add_zone(zone);
        let mut state = GameState::new(world);
        state.add_player(1, "p", "P", PlayerLocation::area(HexCoord::new(0, 0), 1));
        state
    }

    #[test]
    fn ofind_looks_inside_worn_containers() {
        let mut state = GameState::new(World::new());
        state.add_player(1, "zzofindtest", "Zzofindtest", PlayerLocation::room(1));
        let mut pack = crate::world::ObjectInstance::new("pack");
        pack.contents.push(crate::world::ObjectInstance::new("pistol"));
        state.players.get_mut(&1).unwrap().equipment.back = Some(pack);
        let out = cmd_ofind("pistol", &state);
        assert!(out.contains("Zzofindtest      equipment [back] (in pack)"), "{out}");
        assert!(cmd_ofind("pack", &state).contains("Zzofindtest      equipment [back]\n"));
        let mut bag = crate::world::ObjectInstance::new("bag");
        bag.contents.push(crate::world::ObjectInstance::new("pistol"));
        state.players.get_mut(&1).unwrap().locker.push(bag);
        let out = cmd_ofind("pistol", &state);
        assert!(out.contains("Zzofindtest      locker (in bag)"), "lockers, at any depth: {out}");
        let mut npc_gear = crate::mob::Equipment::default();
        npc_gear.waist = Some(crate::world::ObjectInstance::new("pistol"));
        state.npcs.push(crate::npcs::NpcInstance { id: "priya".into(), location: PlayerLocation::room(10), equipment: npc_gear });
        assert!(cmd_ofind("pistol", &state).contains("  NPCs\n    priya            equipment [waist]"), "NPC gear");
    }
    fn with_roles(state: &mut GameState, client: u32, roles: &[&str]) {
        state.players.get_mut(&client).unwrap().roles = roles.iter().map(|r| r.to_string()).collect();
    }

    #[test]
    fn the_event_log_needs_the_events_permission() {
        let mut state = state_with_player();
        state.add_player(2, "q", "Q", PlayerLocation::area(HexCoord::new(0, 0), 1));
        state.remove_player(1);
        with_roles(&mut state, 2, &["builder"]);
        assert_eq!(event_log(20, 2, &state), "Permission denied.\n");
        with_roles(&mut state, 2, &["dev"]);
        let out = event_log(20, 2, &state);
        assert!(out.contains("Last 1 of 1 log entries") && out.contains("Logout  P"), "{out}");
    }
    #[test]
    fn areainfo_is_refused_to_plain_players() {
        let state = state_with_player();
        let out = builder_report(Command::AreaInfo, 1, &state);
        assert_eq!(out, "Permission denied.\n");
    }
    #[test]
    fn areainfo_is_shown_to_builders_and_admins() {
        let mut state = state_with_player();
        for role in ["builder", "admin", crate::roles::OWNER] {
            with_roles(&mut state, 1, &[role]);
            let out = builder_report(Command::AreaInfo, 1, &state);
            assert!(out.contains("AREA INFO — Here"), "got: {out}");
        }
    }

    fn temp_dirs(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rustmud-admin-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("accounts")).unwrap();
        std::fs::create_dir_all(dir.join("characters")).unwrap();
        std::fs::create_dir_all(dir.join("players")).unwrap();
        dir
    }

    fn seed_character(state: &GameState, account_id: &str, id: &str, name: &str, roles: &[&str]) {
        let account = crate::persist::AccountFile {
            username: account_id.to_string(),
            password_hash: "h".to_string(),
            characters: vec![crate::persist::CharacterRef { id: id.to_string(), name: name.to_string() }],
        };
        crate::persist::write_account(&state.accounts_dir, &account).unwrap();
        let cf: crate::persist::CharacterFile = serde_json::from_value(serde_json::json!({
            "id": id,
            "account_id": account_id,
            "name": name,
            "roles": roles,
        })).unwrap();
        crate::persist::write_character(&state.chars_dir, &cf).unwrap();
        let save: CharacterSave = serde_json::from_value(serde_json::json!({
            "location": PlayerLocation::room(1),
            "health": 10,
            "max_health": 10,
        })).unwrap();
        crate::persist::write_player_save(&state.players_dir, id, &save).unwrap();
    }

    #[test]
    fn players_requires_roles_permission_and_lists_online_and_offline() {
        let dir = temp_dirs("players");
        let mut state = state_with_player();
        state.accounts_dir = dir.join("accounts");
        state.chars_dir = dir.join("characters");
        state.players_dir = dir.join("players");
        seed_character(&state, "acctone", "p", "P", &["admin"]);
        seed_character(&state, "accttwo", "bob", "Bob", &[]);

        assert_eq!(cmd_players(1, &state), "Permission denied.\n");
        with_roles(&mut state, 1, &["admin"]);
        let out = crate::color::colorize(&cmd_players(1, &state), false);
        assert!(out.contains("2 total, 1 online"), "{out}");
        assert!(out.contains("Bob") && out.contains("accttwo") && out.contains("offline"), "{out}");
        assert!(out.contains("P") && out.contains("online (area 0,0,1)") && out.contains("admin"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delchar_validates_warns_and_deletes_offline_character() {
        let dir = temp_dirs("delchar");
        let mut state = state_with_player();
        state.accounts_dir = dir.join("accounts");
        state.chars_dir = dir.join("characters");
        state.players_dir = dir.join("players");
        seed_character(&state, "acctadm", "adm", "Adm", &["admin"]);
        seed_character(&state, "acctown", "own", "Own", &[crate::roles::OWNER]);
        seed_character(&state, "acctbob", "bob", "Bob", &[]);
        state.add_player(2, "adm", "Adm", PlayerLocation::room(1));
        with_roles(&mut state, 2, &["admin"]);

        // Denied without Shutdown perm
        assert_eq!(cmd_delchar("bob", true, 1, &mut state), "Permission denied.\n");
        // Refuses path-like names
        assert!(cmd_delchar("../bob", true, 2, &mut state).contains("no character called"));
        // Refuses owner
        assert!(cmd_delchar("own", true, 2, &mut state).contains("owner role"));
        // Refuses online character
        assert!(cmd_delchar("adm", true, 2, &mut state).contains("currently online"));
        // Without confirm: warns and keeps files
        let warn = cmd_delchar("bob", false, 2, &mut state);
        assert!(warn.contains("delchar bob confirm"), "{warn}");
        assert!(state.chars_dir.join("bob.json").exists());
        // With confirm: deletes char, player save, and account ref
        let done = cmd_delchar("bob", true, 2, &mut state);
        assert!(done.contains("Deleted Bob"), "{done}");
        assert!(!state.chars_dir.join("bob.json").exists());
        assert!(!state.players_dir.join("bob.json").exists());
        let acct = crate::persist::load_account(&state.accounts_dir, "acctbob").unwrap().unwrap();
        assert!(acct.characters.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_password_validates_and_updates_hash_with_case_preserved() {
        let dir = temp_dirs("setpw");
        let mut state = state_with_player();
        state.accounts_dir = dir.join("accounts");
        state.chars_dir = dir.join("characters");
        state.players_dir = dir.join("players");
        seed_character(&state, "acctbob", "bob", "Bob", &[]);

        assert_eq!(cmd_set_password("acctbob", "NewPass123", 1, &mut state), "Permission denied.\n");
        with_roles(&mut state, 1, &["admin"]);
        assert!(cmd_set_password("../acctbob", "NewPass123", 1, &state).contains("no account called"));
        assert!(cmd_set_password("nobody", "NewPass123", 1, &state).contains("no account called"));
        assert!(cmd_set_password("acctbob", "short", 1, &state).contains("at least 8"));
        let done = cmd_set_password("acctbob", "MixEd!Pass99", 1, &state);
        assert!(done.contains("Password updated for account 'acctbob'"), "{done}");
        let acct = crate::persist::load_account(&state.accounts_dir, "acctbob").unwrap().unwrap();
        assert!(crate::persist::verify_password("MixEd!Pass99", &acct.password_hash));
        assert!(!crate::persist::verify_password("mixed!pass99", &acct.password_hash));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn player_password_checks_current_and_updates_hash() {
        let dir = temp_dirs("selfpw");
        let mut state = state_with_player();
        state.accounts_dir = dir.join("accounts");
        state.chars_dir = dir.join("characters");
        state.players_dir = dir.join("players");
        seed_character(&state, "acctp", "p", "P", &[]);
        // Give seeded account a real hash for "OldPass123"
        let mut acct = crate::persist::load_account(&state.accounts_dir, "acctp").unwrap().unwrap();
        acct.password_hash = crate::persist::hash_password("OldPass123");
        crate::persist::write_account(&state.accounts_dir, &acct).unwrap();

        assert!(cmd_password("WrongPass!", "NewPass456", 1, &state).contains("incorrect"));
        assert!(cmd_password("OldPass123", "short", 1, &state).contains("at least 8"));
        assert!(cmd_password("OldPass123", "OldPass123", 1, &state).contains("different"));
        assert!(cmd_password("OldPass123", "NewPass456", 1, &state).contains("updated"));
        let acct = crate::persist::load_account(&state.accounts_dir, "acctp").unwrap().unwrap();
        assert!(crate::persist::verify_password("NewPass456", &acct.password_hash));
        assert!(!crate::persist::verify_password("OldPass123", &acct.password_hash));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn logout_alerts_holders_of_the_events_permission() {
        let dir = temp_dirs("logout");
        let mut state = state_with_player();
        state.accounts_dir = dir.join("accounts");
        state.chars_dir = dir.join("characters");
        state.players_dir = dir.join("players");
        seed_character(&state, "acctbob", "bob", "Bob", &[]);
        state.add_player(2, "bob", "Bob", PlayerLocation::room(99));
        state.add_player(3, "ev", "Ev", PlayerLocation::room(99));
        with_roles(&mut state, 3, &["dev"]);
        state.client_ips.insert(2, "203.0.113.42".parse().unwrap());
        state.remove_player(2);
        let out = state.take_outbox();
        assert!(out.iter().all(|(c, _)| *c != 1 && *c != 2), "plain player and self do not get alert: {out:?}");
        let alert = out.iter().find(|(c, _)| *c == 3).map(|(_, t)| t.as_str()).expect("events holder gets alert");
        assert!(alert.contains("[EVENT]") && alert.contains("Logout") && alert.contains("Bob")
            && alert.contains("acctbob") && alert.contains("203.0.113.42"), "{alert}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn osearch_and_give_work_with_permissions() {
        let mut state = state_with_player();
        state.world.object_registry.insert("machete".into(), ObjectTemplate {
            id: "machete".into(), names: vec!["machete".into()], short: "a machete".into(),
            room_look: "A machete.".into(), description: "Heavy blade.".into(),
            look: None, read: None, persist_state: false,
            category: ObjectCategory::Weapon, weight: Weight::Medium, volume: Volume::Medium,
            material: Material::Metal, flags: vec![ObjectFlag::ClearingTool], value: 30,
            equip_slot: None, health_restore: 0, consume_message: None, treatment: None,
            study: None, teaches: None, capacity: 0, state_lines: None, permanence: None,
            minimum_stage: None, coherence_driven: false, connects_to_room: None, direction: None,
        });
        assert_eq!(cmd_osearch("-flag clearing_tool", 1, &state), "Permission denied.\n");
        assert_eq!(cmd_give("machete", 1, &mut state), "Permission denied.\n");
        with_roles(&mut state, 1, &["admin"]);
        let found = cmd_osearch("-flag clearing_tool", 1, &state);
        assert!(found.contains("machete") && found.contains("CLEARING_TOOL"), "{found}");
        assert!(cmd_osearch("-flag", 1, &state).contains("CLEARING_TOOL"));
        assert!(!cmd_osearch("-cat", 1, &state).contains("Flags:") && cmd_osearch("-cat", 1, &state).contains("Categories:"));
        assert!(cmd_osearch("-mat", 1, &state).contains("Materials:"));
        assert!(cmd_osearch("-slot", 1, &state).contains("Equip slots:"));
        let gave = cmd_give("machete", 1, &mut state);
        assert!(gave.contains("a machete"), "{gave}");
        assert_eq!(state.players[&1].inventory.len(), 1);
    }

    #[test]
    fn moblist_and_mobtemplates_require_build_and_filter_by_zone() {
        let mut state = state_with_player();
        assert_eq!(cmd_moblist("", 1, &state), "Permission denied.\n");
        assert_eq!(cmd_mobtemplates(1, &state), "Permission denied.\n");
        let tmpl: crate::world::MonsterTemplate = serde_json::from_value(serde_json::json!({
            "id": "kith", "names": ["kith"], "short": "a kith", "description": "d", "room_look": "l",
            "health_min": 10, "health_max": 20,
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 5 },
            "generated": true
        })).unwrap();
        state.world.mob_registry.insert("kith".into(), tmpl.clone());
        state.monsters.insert(1, crate::mob::MonsterInstance::spawn(1, &tmpl, PlayerLocation::area(HexCoord::new(0, 0), 1)));
        state.monsters.insert(2, crate::mob::MonsterInstance::spawn(2, &tmpl, PlayerLocation::area(HexCoord::new(1, 0), 1)));
        with_roles(&mut state, 1, &["builder"]);
        let all = crate::color::colorize(&cmd_moblist("", 1, &state), false);
        assert!(all.contains("2 alive") && all.contains("#1") && all.contains("#2"), "{all}");
        let here = crate::color::colorize(&cmd_moblist("here", 1, &state), false);
        assert!(here.contains("1 alive") && here.contains("#1") && !here.contains("#2"), "{here}");
        let tmpls = crate::color::colorize(&cmd_mobtemplates(1, &state), false);
        assert!(tmpls.contains("kith") && tmpls.contains("gen") && tmpls.contains("live:  2"), "{tmpls}");
        let insp = crate::color::colorize(&cmd_inspect("#1", 1, &state), false);
        assert!(insp.contains("Mob #1") && insp.contains("STR") && insp.contains("COH"), "{insp}");
        with_roles(&mut state, 1, &[]);
        assert_eq!(cmd_inspect("#1", 1, &state), "Permission denied.\n");
    }

    #[test]
    fn heal_requires_build_and_restores_vitals() {
        let mut state = state_with_player();
        assert_eq!(cmd_heal(None, 1, &mut state), "Permission denied.\n");
        with_roles(&mut state, 1, &["builder"]);
        let p = state.players.get_mut(&1).unwrap();
        p.core.health = 5;
        p.stats.stamina = 0;
        p.stats.exposure = 42.0;
        p.stats.composure = 15.0;
        let out = cmd_heal(None, 1, &mut state);
        assert!(out.contains("fully healed"), "{out}");
        let p = &state.players[&1];
        assert_eq!(p.core.health, p.core.max_health);
        assert_eq!(p.stats.stamina, p.max_stamina(&state.stats_cfg));
        assert_eq!(p.stats.exposure, 0.0);
        assert_eq!(p.stats.composure, 100.0);
    }
}
