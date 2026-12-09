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
}
