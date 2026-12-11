use super::*;

pub fn describe_location(client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return "(You don't exist. This is a bug.)\n".to_string(),
    };
    match player.core.location {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            match state.world.get_area(area_ref) {
                Some(area) => {
                    let zone_name = state.world.get_zone_name(area_ref.zone).unwrap_or("Unknown");
                    let mob_lines = state.mob_lines_at(player.core.location, client_id);
                    let mut dirs: Vec<String> = area_exits(&state.world, area_ref).into_iter()
                        .map(|(d, _)| d.to_string())
                        .collect();
                    dirs.sort();
                    render_area(area, zone_name, &state.world.object_registry, &mob_lines, &dirs, &state.unseen_here(client_id))
                }
                None => "(You are nowhere. This is a bug.)\n".to_string(),
            }
        }
        PlayerLocation::Room { room_id } => {
            let is_admin = state.can(client_id, crate::roles::Perm::SeeHidden);
            let mob_lines = state.mob_lines_at(player.core.location, client_id);
            match state.world.get_room(room_id) {
                Some(room) => room.render(&state.world.object_registry, is_admin, &mob_lines, &state.unseen_here(client_id)),
                None       => "(You are in an unregistered room. This is a bug.)\n".to_string(),
            }
        }
    }
}

/// Every way out of an outdoor area that walking really takes: its exits to
/// other areas, then gateways into buildings. An area exit wins over a gateway
/// the same way, as it does when walking. Only gateways that name a direction
/// are listed (one with no direction accepts any), and never up or down, which
/// can't be walked outdoors.
pub(super) fn area_exits(world: &World, area_ref: AreaRef) -> Vec<(Direction, PlayerLocation)> {
    let Some(area) = world.get_area(area_ref) else { return vec![] };
    let mut exits: Vec<(Direction, PlayerLocation)> = area.exits.iter()
        .map(|(dir, dest)| (*dir, PlayerLocation::area(dest.zone, dest.area_id)))
        .collect();
    for obj in &area.objects {
        let Some(tmpl) = world.object_registry.get(&obj.template_id) else { continue };
        let Some(dir) = tmpl.direction.as_deref().and_then(|d| d.parse::<Direction>().ok()) else { continue };
        if exits.iter().any(|(d, _)| *d == dir) || !is_valid_direction(dir, true) {
            continue;
        }
        if let Some(room_id) = world.find_gateway(area_ref, dir) {
            exits.push((dir, PlayerLocation::room(room_id)));
        }
    }
    exits
}

fn render_area(area: &Area, zone_name: &str, registry: &crate::world::ObjectRegistry, mob_lines: &[String],
    dirs: &[String], unseen: &std::collections::HashSet<String>) -> String
{
    let exits = if dirs.is_empty() { "none".to_string() } else { dirs.join(", ") };

    let header = format!("{{Y}}[ {} > {} ]{{/}}", zone_name, area.name);
    let mut out = format!("{}\n{}", header, area.description);
    if let Some(line) = stage_line(area.evolution.stage) {
        out.push(' ');
        out.push_str(line);
    }

    let mut extras: Vec<&str> = Vec::new();
    for obj in area.objects.iter().filter(|o| !unseen.contains(&o.id)) {
        let line = obj.visible_line(registry);
        if !line.is_empty() {
            extras.push(line);
        }
    }
    let mob_refs: Vec<&str> = mob_lines.iter().map(|s| s.as_str()).collect();
    let all_extras: Vec<&str> = extras.into_iter().chain(mob_refs).collect();
    if !all_extras.is_empty() {
        out.push('\n');
        for line in all_extras {
            out.push('\n');
            out.push_str(line);
        }
    }

    out.push_str(&format!("\n{{c}}Exits:{{/}} {}\n", exits));
    out
}

pub fn area_info(client_id: u32, state: &GameState) -> String {
    let Some(area_ref) = state.players.get(&client_id).and_then(|p| p.core.location.as_area_ref()) else {
        return "areainfo only works in an outdoor area.\n".to_string();
    };
    let (Some(zone), Some(area)) = (state.world.get_zone(area_ref.zone), state.world.get_area(area_ref)) else {
        return "(You are nowhere. This is a bug.)\n".to_string();
    };
    let cfg = &state.time_cfg.evolution;
    let now = state.clock.now();
    let floor = fixture_floor(&area.objects, &state.world.object_registry);
    // Brought up to date as the next tick would, so the report is not a tick stale.
    let mut evo = area.evolution.clone();
    evo.update(now, zone.coherence, floor, cfg);
    let recent = evo.recent_visits(now, cfg);
    let mut out = format!("=== AREA INFO — {} [zone {},{} area {}] ===\n",
        area.name, area_ref.zone.q, area_ref.zone.r, area_ref.area_id);
    out.push_str(&format!("Game time:   {}\n", format_game_time(now)));
    out.push_str(&format!("Stage:       {:?} (since {})\n", evo.stage, format_game_time(evo.stage_since)));
    out.push_str(&format!("Visits:      {} total, {} in the last {} game days\n",
        evo.visit_count, recent, cfg.window_game_days));
    out.push_str(&format!("Last visit:  {}\n", evo.last_visited.map_or("never".to_string(), format_game_time)));
    out.push_str(&match evo.next_threshold(cfg) {
        Some((next, need)) => format!("Next stage:  {next:?} at {need} recent visits ({} to go)\n", need.saturating_sub(recent)),
        None               => "Next stage:  none by traffic (a Road must be built)\n".to_string(),
    });
    out.push_str(&match (evo.low_traffic_below(cfg), evo.slides_back_at(zone.coherence, cfg)) {
        (None, _)                          => "Slide back:  —\n".to_string(),
        (Some(_), _) if floor >= evo.stage => "Slide back:  held here by a permanent fixture\n".to_string(),
        (Some(limit), None)                => format!("Slide back:  not pending (needs fewer than {limit} recent visits)\n"),
        (Some(limit), Some(t))             => format!("Slide back:  traffic under {limit}; due {}\n", format_game_time(t)),
    });
    out.push_str(&format!("Floor:       {floor:?}\n"));
    out.push_str(&format!("Coherence:   {} (reclaiming {:.2}x as fast)\n",
        zone.coherence, 1.0 + zone.coherence.min(100) as f32 / 100.0));
    out
}

fn place_name(world: &World, place: PlayerLocation) -> Option<String> {
    match place {
        PlayerLocation::Area { zone_q, zone_r, area_id } =>
            world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).map(|a| a.name.clone()),
        PlayerLocation::Room { room_id } => world.get_room(room_id).map(|r| r.name.clone()),
    }
}

pub(super) fn look_direction(dir: Direction, client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return "(You don't exist. This is a bug.)\n".to_string(),
    };
    match player.core.location {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            if state.world.get_area(area_ref).is_none() {
                return "(You are nowhere. This is a bug.)\n".to_string();
            }
            // Where walking that way leads: the Exits line's exits, gateways into
            // buildings included, then a gateway that names no direction.
            let dest = area_exits(&state.world, area_ref).into_iter()
                .find(|(d, _)| *d == dir)
                .map(|(_, dest)| dest)
                .or_else(|| state.world.find_gateway(area_ref, dir).map(PlayerLocation::room));
            let name = dest.and_then(|dest| place_name(&state.world, dest));
            match name {
                Some(name) => format!("To the {dir}: {name}\n"),
                None       => format!("There is nothing to the {dir}.\n"),
            }
        }
        PlayerLocation::Room { room_id } => {
            let room = match state.world.get_room(room_id) {
                Some(r) => r,
                None    => return "(You are nowhere. This is a bug.)\n".to_string(),
            };
            match room.exits.get(&dir) {
                Some(ExitDestination::Room { room_id: dest_id }) => {
                    match state.world.get_room(*dest_id) {
                        Some(dest_room) => format!("To the {}: {}\n", dir, dest_room.name),
                        None            => format!("There is nothing to the {dir}.\n"),
                    }
                }
                Some(ExitDestination::Fixture(fixture_ref)) => {
                    let outside = AreaRef { zone: fixture_ref.zone, area_id: fixture_ref.area_id };
                    match state.world.get_area(outside) {
                        Some(area) => format!("To the {dir}, the way out: {}\n", area.name),
                        None       => format!("The way out leads {dir}.\n"),
                    }
                }
                None => format!("There is nothing to the {}.\n", dir),
            }
        }
    }
}

/// A place's GMCP id: a room by its number, an outdoor area as "area:<q>:<r>:<id>"
/// so the two can never collide.
pub(super) fn gmcp_place_id(loc: PlayerLocation) -> serde_json::Value {
    match loc {
        PlayerLocation::Room { room_id } => room_id.into(),
        PlayerLocation::Area { zone_q, zone_r, area_id } => format!("area:{zone_q}:{zone_r}:{area_id}").into(),
    }
}

/// How closely a player looks: `look <thing>` glances, `examine <thing>`
/// adds what a careful look turns up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth { Glance, Close }

/// A careful look at a creature is study: it trains Xenobiology, harder the
/// higher the creature sits in the food chain.
pub(super) fn cmd_examine(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (mut out, creature) = inspect(target, client_id, state, Depth::Close);
    if let Some(tier) = creature
        && let Some(&difficulty) = state.skills_cfg.training.exertion.creatures.get(tier_key(&tier))
    {
        out.extend(state.practise(client_id, super::training::XENOBIOLOGY, difficulty));
    }
    out
}

pub(super) fn cmd_look_at(target: &str, client_id: u32, state: &GameState) -> String {
    inspect(target, client_id, state, Depth::Glance).0
}

fn tier_key(tier: &crate::world::mob_template::FoodChainTier) -> &'static str {
    use crate::world::mob_template::FoodChainTier::*;
    match tier {
        Grazer    => "grazer",
        Scavenger => "scavenger",
        Predator  => "predator",
        Apex      => "apex",
        Coherence => "coherence",
    }
}

/// What the player sees, and the food-chain tier when it was a creature.
fn inspect(target: &str, client_id: u32, state: &GameState, depth: Depth)
           -> (String, Option<crate::world::mob_template::FoodChainTier>) {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return (String::new(), None),
    };

    let registry = &state.world.object_registry;

    let objects: &[ObjectInstance] = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            match state.world.get_area(area_ref) {
                Some(a) => a.objects.as_slice(),
                None    => return ("(You are nowhere.)\n".to_string(), None),
            }
        }
        PlayerLocation::Room { room_id } => {
            match state.world.get_room(room_id) {
                Some(r) => r.objects.as_slice(),
                None    => return ("(You are nowhere.)\n".to_string(), None),
            }
        }
    };

    let shown = |obj: &ObjectInstance, place: Found| {
        let tmpl = registry.get(&obj.template_id);
        let text = match (depth, tmpl.and_then(|t| t.look.as_deref())) {
            (Depth::Glance, Some(look)) => look,
            _ => obj.description(registry),
        };
        let mut out = format!("{}{text}\n{}", found_header(obj.short(registry), place), open_line(obj, client_id, state));
        if depth == Depth::Close {
            out.push_str(&close_details(obj, place, client_id, state));
        }
        out
    };

    let unseen = state.unseen_here(client_id);
    let mut seen: Vec<(&ObjectInstance, Found)> = objects.iter()
        .filter(|o| !unseen.contains(&o.id))
        .map(|o| (o, Found::Here))
        .collect();
    if let Some(p) = state.players.get(&client_id) {
        seen.extend(p.inventory.iter().map(|o| (o, Found::Carried)));
        seen.extend(EquipSlot::all().into_iter()
            .filter_map(|s| p.equipment.slot(s).as_ref())
            .map(|o| (o, Found::Worn)));
    }
    if let Some(i) = best_match(seen.iter().map(|(o, _)| *o), target, registry) {
        let (obj, place) = seen[i];
        return (shown(obj, place), None);
    }

    let wanted = target.to_lowercase();
    let person = state.players.values()
        .filter(|p| p.core.location == loc && !wanted.is_empty())
        .filter(|p| p.core.name.to_lowercase().starts_with(&wanted))
        .min_by_key(|p| (p.core.name.to_lowercase() != wanted, p.core.name.to_lowercase()));
    if let Some(p) = person {
        let desc = p.description.as_deref().map_or_else(
            || "Nothing about them stands out.".to_string(),
            crate::color::escape_player_text);
        let mut out = format!("{}{desc}\n", found_header(&p.core.name, Found::Player));
        if depth == Depth::Close {
            let all = p.character_id == state.players.get(&client_id).map(|v| v.character_id.as_str()).unwrap_or_default()
                || state.can(client_id, crate::roles::Perm::SeeHidden);
            out.push_str(&equipment_seen(&p.equipment, registry, all));
        }
        return (out, None);
    }

    if let Some(npc) = crate::npcs::find_here(state, loc, target) {
        let mut out = format!("{}{}\n", found_header(&npc.short, Found::Person), npc.description);
        if depth == Depth::Close
            && let Some(inst) = state.npcs.iter().find(|n| n.id == npc.id)
        {
            out.push_str(&equipment_seen(&inst.equipment, registry, state.can(client_id, crate::roles::Perm::SeeHidden)));
        }
        return (out, None);
    }

    let creature = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc)
        .filter_map(|m| state.world.mob_registry.get(&m.template_id).map(|t| (m, t)))
        .find(|(_, t)| t.matches_name(target));
    if let Some((m, t)) = creature {
        let mut out = format!("{}{}\n", found_header(&t.short, Found::Creature), t.description);
        if depth == Depth::Close {
            out.push_str(&format!("{{c}}It looks {}.{{/}}\n", health_word(m.core.health, m.core.max_health)));
            if !m.equipment.is_empty() {
                out.push_str(&equipment_seen(&m.equipment, registry, state.can(client_id, crate::roles::Perm::SeeHidden)));
            }
        }
        return (out, Some(t.food_chain_tier.clone()));
    }

    (format!("You don't see any '{}' here.\n", target), None)
}

/// What a careful look at an object adds: what it is made of, its size and
/// weight and condition, and the contents of an open container. Fixtures
/// have their own detailed text instead.
fn close_details(obj: &ObjectInstance, place: Found, client_id: u32, state: &GameState) -> String {
    let Some(tmpl) = state.world.object_registry.get(&obj.template_id) else { return String::new() };
    if tmpl.state_lines.is_some() {
        return String::new();
    }
    let size = format!("{} and {}, in {} condition", volume_word(&tmpl.volume), weight_word(&tmpl.weight), obj.condition.label());
    let mut out = match tmpl.material {
        crate::world::object::Material::Unknown => format!("{{c}}{}.{{/}}\n", capitalize(&size)),
        ref m => format!("{{c}}Made of {}; {size}.{{/}}\n", material_word(m)),
    };
    // Like `look in`: only what the player has on them; a container on the
    // floor has to be picked up first.
    let theirs = matches!(place, Found::Carried | Found::Worn);
    if theirs && tmpl.is_container() && open_line(obj, client_id, state) != "It is closed.\n" {
        let registry = &state.world.object_registry;
        if obj.contents.is_empty() {
            out.push_str("It is empty.\n");
        } else {
            let carry = &state.stats_cfg.carrying;
            let used = obj.contents.iter().fold(0u64, |v, o| v + u64::from(carry.volume_of(o, registry)));
            let full = used * 100 / u64::from(tmpl.capacity.max(1));
            out.push_str(&format!("It is {}.\n", match full {
                100.. => "full",
                75..  => "nearly full",
                25..  => "partly full",
                _     => "mostly empty",
            }));
            out.push_str("Inside:\n");
            for inner in &obj.contents {
                let name = plain_name(inner.short(registry));
                if inner.quantity > 1 {
                    out.push_str(&format!("  {name} x{}\n", inner.quantity));
                } else {
                    out.push_str(&format!("  {name}\n"));
                }
            }
        }
    }
    out
}

/// A name with its colour codes removed and any braces a player typed kept
/// escaped, so it is safe inside a coloured line.
fn plain_name(name: &str) -> String {
    crate::color::escape_player_text(&crate::color::colorize(name, false))
}

fn material_word(m: &crate::world::object::Material) -> &'static str {
    use crate::world::object::Material::*;
    match m {
        Metal        => "metal",
        Composite    => "composite",
        Fabric       => "fabric",
        Organic      => "organic material",
        AlienOrganic => "alien organic material",
        Electronic   => "electronics",
        Paper        => "paper",
        Ceramic      => "ceramic",
        Crystal      => "crystal",
        Unknown      => "something unfamiliar",
    }
}

fn volume_word(b: &crate::world::object::Volume) -> &'static str {
    use crate::world::object::Volume::*;
    match b {
        Tiny   => "pocket-sized",
        Small  => "small",
        Medium => "mid-sized",
        Large  => "large",
        Huge   => "huge",
    }
}

fn weight_word(w: &crate::world::object::Weight) -> &'static str {
    use crate::world::object::Weight::*;
    match w {
        Tiny   => "almost weightless",
        Light  => "light",
        Medium => "of some weight",
        Heavy  => "heavy",
    }
}

fn health_word(health: u32, max: u32) -> &'static str {
    match health * 100 / max.max(1) {
        100..   => "unhurt",
        75..=99 => "lightly hurt",
        40..=74 => "wounded",
        15..=39 => "badly wounded",
        _       => "close to death",
    }
}

/// What can be seen someone wearing and holding: a player, an NPC or a creature.
/// Someone else's gear as an onlooker sees it: HIDDEN items stay concealed
/// unless `all` (staff who see hidden things).
fn equipment_seen(equipment: &crate::mob::player::Equipment, registry: &crate::world::ObjectRegistry, all: bool) -> String {
    let mut held = Vec::new();
    let mut worn = Vec::new();
    for slot in EquipSlot::all() {
        let concealed = |o: &ObjectInstance| !all && registry.get(&o.template_id).is_some_and(|t| t.is_hidden());
        if let Some(obj) = equipment.slot(slot).as_ref().filter(|o| !concealed(o)) {
            let name = plain_name(obj.short(registry));
            match slot {
                EquipSlot::MainHand | EquipSlot::OffHand => held.push(name),
                _ => worn.push(name),
            }
        }
    }
    let mut out = String::new();
    for (heading, items) in [("Wearing", worn), ("Holding", held)] {
        if !items.is_empty() {
            out.push_str(&format!("{{c}}{heading}:{{/}}\n"));
            for item in items {
                out.push_str(&format!("  * {item}\n"));
            }
        }
    }
    if out.is_empty() {
        out.push_str("{c}Nothing worn or held.{/}\n");
    }
    out
}

/// Where `examine` found what it shows. Several places are searched, so the
/// answer names the thing and, in its own colour, where it is.
#[derive(Clone, Copy)]
enum Found { Here, Carried, Worn, Creature, Player, Person }

fn found_header(name: &str, place: Found) -> String {
    let (color, label) = match place {
        Found::Here     => ("C", "here"),
        Found::Carried  => ("G", "carried"),
        Found::Worn     => ("Y", "worn"),
        Found::Creature => ("R", "creature"),
        Found::Player   => ("M", "player"),
        Found::Person   => ("M", "person"),
    };
    format!("{{{color}}}{} [{label}]{{/}}\n", capitalize(&plain_name(name)))
}

pub(super) fn cmd_read(target: &str, client_id: u32, state: &GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let registry = &state.world.object_registry;

    // Search inventory first, then the current location.
    let inventory = state.players.get(&client_id).map_or(&[][..], |p| p.inventory.as_slice());
    let unseen = state.unseen_here(client_id);
    let all: Vec<&ObjectInstance> = inventory.iter()
        .chain(location_objects(loc, &state.world).iter().filter(|o| !unseen.contains(&o.id)))
        .collect();
    let tmpl = best_match(all.iter().copied(), target, registry)
        .and_then(|i| registry.get(&all[i].template_id).map(|t| (all[i], t)));

    match tmpl {
        None => format!("You don't see any '{}' here.\n", target),
        Some((obj, t)) => {
            let is_data = matches!(t.category, ObjectCategory::Data);
            match &t.read {
                Some(text) => format!("{}\n", text),
                None if is_data => format!("{}\n", obj.description(registry)),
                None => format!("There's nothing to read on {}.\n", t.short),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;

    fn look(s: &mut GameState, dir: Direction) -> String {
        execute(Command::Look(Some(dir)), CLIENT, s).0
    }

    #[test]
    fn look_in_a_direction_matches_the_exits_line() {
        let mut s = make_state();
        assert_eq!(look(&mut s, Direction::North), "To the north: North Area\n");
        assert_eq!(look(&mut s, Direction::East), "There is nothing to the east.\n");

        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(look(&mut s, Direction::East), "To the east: Test Room\n",
                   "a gate naming no direction is reached from any side, so look agrees with walking");
        s.world.object_registry.get_mut("gate").unwrap().direction = Some("north".into());
        assert!(describe_location(CLIENT, &s).contains("north"), "the Exits line lists the gate");
        assert_eq!(look(&mut s, Direction::North), "To the north: Test Room\n", "and look agrees");

        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        assert_eq!(look(&mut s, Direction::South), "To the south, the way out: North Area\n");
        assert_eq!(look(&mut s, Direction::West), "There is nothing to the west.\n");

        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::area(HexCoord::new(9, 9), 1);
        assert_eq!(look(&mut s, Direction::North), "(You are nowhere. This is a bug.)\n");
    }

    #[test]
    fn look_shows_other_players_here_but_not_yourself() {
        let mut state = make_state();
        state.add_player(1, "ash", "Ash", start_loc());
        state.add_player(2, "bo", "Bo", PlayerLocation::room(ROOM_ID));
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(out.contains("Ash is here."), "{out}");
        assert!(!out.contains("Bo is here.") && !out.contains("Tester is here."), "{out}");
        let (out, _) = execute(Command::Look(None), 2, &mut state);
        assert!(!out.contains("is here."), "alone in the room: {out}");
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let (out, _) = execute(Command::Look(None), 2, &mut state);
        assert!(out.contains("Tester is here."), "a room lists players too: {out}");
    }

    // --- read ---

    #[test]
    fn read_shows_read_field_when_present() {
        let mut state = make_state_with_data_items();
        let (out, _) = execute(Command::Read("note".to_string()), CLIENT, &mut state);
        assert!(out.contains("meet me at dawn"), "got: {out}");
    }

    #[test]
    fn read_falls_back_to_description_for_data_without_read_field() {
        let mut state = make_state_with_data_items();
        let (out, _) = execute(Command::Read("photo".to_string()), CLIENT, &mut state);
        assert!(out.contains("faded photograph"), "got: {out}");
    }

    #[test]
    fn read_non_data_item_says_nothing_to_read() {
        let mut state = make_state_with_data_items();
        let (out, _) = execute(Command::Read("knife".to_string()), CLIENT, &mut state);
        assert!(out.contains("nothing to read"), "got: {out}");
    }

    #[test]
    fn read_missing_item_says_not_here() {
        let mut state = make_state();
        let (out, _) = execute(Command::Read("widget".to_string()), CLIENT, &mut state);
        assert!(out.contains("don't see"), "got: {out}");
    }
}
