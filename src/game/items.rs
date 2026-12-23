use super::*;

pub(super) fn cmd_consume(target: &str, client_id: u32, state: &mut GameState) -> String {
    let registry = &state.world.object_registry;
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };

    let found = best_match(&player.inventory, target, registry)
        .and_then(|idx| registry.get(&player.inventory[idx].template_id).map(|t| (idx, t.clone())));

    let (idx, tmpl) = match found {
        None => return format!("You aren't carrying any '{}'.\n", target),
        Some(x) => x,
    };

    if !matches!(tmpl.category, ObjectCategory::Consumable) {
        return format!("You can't consume {}.\n", tmpl.short);
    }

    let inventory = &mut state.players.get_mut(&client_id).unwrap().inventory;
    if inventory[idx].quantity > 1 {
        inventory[idx].quantity -= 1;
    } else {
        inventory.remove(idx);
    }

    let mut heal = tmpl.health_restore;
    let hurt = state.players.get(&client_id).is_some_and(|p| p.core.health < p.core.max_health);
    let mut after = String::new();
    // Only a real wound is a task: treating someone unhurt neither tests nor trains.
    if let (Some(t), true, true) = (&tmpl.treatment, hurt, heal > 0) {
        let tried = state.attempt(client_id, &t.skill, t.difficulty);
        if !tried.success {
            heal /= 2;
            after.push_str("{y}The treatment goes badly; it helps, but less than it should.{/}\n");
        }
        after.extend(tried.lines);
    }
    if heal > 0 {
        let player = state.players.get_mut(&client_id).unwrap();
        player.core.health = (player.core.health + heal).min(player.core.max_health);
    }

    let said = match tmpl.consume_message {
        Some(msg) => format!("{}\n", msg),
        None      => format!("You consume {}.\n", tmpl.short),
    };
    said + &after
}

pub(super) fn parse_qty_target(input: &str) -> (u32, &str) {
    let Some((first, rest)) = input.split_once(' ') else { return (0, input) };
    let rest = rest.trim();
    match first.parse::<u32>() {
        Ok(n) if n > 0 && !rest.is_empty() => (n, rest),
        _                                  => (0, input),  // 0 = "all"
    }
}

pub(super) fn cmd_get(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (qty_req, name) = parse_qty_target(target);
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let unseen = state.unseen_here(client_id);
    let result: Option<(usize, ObjectInstance, String, bool)> = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            let area = match state.world.get_area(area_ref) {
                Some(a) => a,
                None    => return "(You are nowhere.)\n".to_string(),
            };
            let registry = &state.world.object_registry;
            super::search::best_visible(&area.objects, name, registry, &unseen).and_then(|idx| {
                let obj = &area.objects[idx];
                registry.get(&obj.template_id)
                    .map(|tmpl| (idx, obj.clone(), tmpl.short.clone(), tmpl.is_stackable()))
            })
        }
        PlayerLocation::Room { room_id } => {
            let room = match state.world.get_room(room_id) {
                Some(r) => r,
                None    => return "(You are nowhere.)\n".to_string(),
            };
            let registry = &state.world.object_registry;
            super::search::best_visible(&room.objects, name, registry, &unseen).and_then(|idx| {
                let obj = &room.objects[idx];
                registry.get(&obj.template_id)
                    .map(|tmpl| (idx, obj.clone(), tmpl.short.clone(), tmpl.is_stackable()))
            })
        }
    };

    // Fixture-category objects are fixed in place and cannot be picked up.
    // Bonded items bound to another character cannot be picked up.
    if let Some((_, ref obj, _, _)) = result {
        if let Some(tmpl) = state.world.object_registry.get(&obj.template_id) {
            // `get 3 locker`: the number is the item's place in the listing, not a quantity.
            if qty_req > 0 && tmpl.is_personal() && tmpl.is_container() {
                return take_from(Take::Nth(qty_req as usize), name, client_id, state);
            }
            if tmpl.category.is_fixture() {
                return "You can't pick that up.\n".to_string();
            }
        }
        if let Some(ref owner) = obj.bound_to {
            let char_id = state.players.get(&client_id).map(|p| p.character_id.as_str()).unwrap_or("");
            if owner != char_id {
                return format!("That item belongs to someone else.\n");
            }
        }
    }

    let char_id = state.players.get(&client_id).map(|p| p.character_id.clone()).unwrap_or_default();

    match result {
        // Short forms of `get <item> from <container>`: `get <item> <container>`
        // and `get <container>.<all|*|number|item>`.
        None => {
            let dotted = target.split_once('.').map(|(c, i)| (Take::parse(i.trim(), true), i.trim(), c.trim()));
            let spaced = target.rsplit_once(' ').map(|(i, c)| (Take::parse(i.trim(), false), i.trim(), c));
            let usable = |form: &(Take, &str, &str)| !form.1.is_empty() && find_container(form.2, client_id, state).is_ok();
            // Without a dot the split is a guess, so it needs the item to be there.
            let holds = |form: &(Take, &str, &str)| match form.0 {
                Take::First(item) => container_holds(item, form.2, client_id, state),
                _                 => true,
            };
            match dotted.filter(usable).or(spaced.filter(|f| usable(f) && holds(f))) {
                Some((take, _, container)) => take_from(take, container, client_id, state),
                None                       => format!("You don't see any '{}' here.\n", name),
            }
        }
        Some((idx, mut obj, short, stackable)) => {
            let (room, each) = {
                let carry = &state.stats_cfg.carrying;
                let Some(p) = state.players.get(&client_id) else { return String::new() };
                let registry = &state.world.object_registry;
                let one = ObjectInstance { quantity: 1, ..obj.clone() };
                (carry.limit(p).saturating_sub(carry.load(p, registry)), carry.weight_of(&one, registry))
            };
            if each > room {
                return too_heavy(&short, client_id, state);
            }
            if stackable {
                let available = obj.quantity;
                let wanted = if qty_req == 0 { available } else { qty_req.min(available) };
                let taking = room.checked_div(each).map_or(wanted, |n| wanted.min(n));
                let remaining = available - taking;

                if remaining > 0 {
                    // Leave the rest on the floor by mutating the floor stack.
                    match loc {
                        PlayerLocation::Area { zone_q, zone_r, area_id } => {
                            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
                            if let Some(area) = state.world.get_area_mut(area_ref) {
                                area.objects[idx].quantity = remaining;
                            }
                        }
                        PlayerLocation::Room { room_id } => {
                            if let Some(room) = state.world.get_room_mut(room_id) {
                                room.objects[idx].quantity = remaining;
                            }
                        }
                    }
                } else {
                    // Take the whole floor stack.
                    match loc {
                        PlayerLocation::Area { zone_q, zone_r, area_id } => {
                            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
                            if let Some(area) = state.world.get_area_mut(area_ref) {
                                area.objects.remove(idx);
                            }
                        }
                        PlayerLocation::Room { room_id } => {
                            if let Some(room) = state.world.get_room_mut(room_id) {
                                room.objects.remove(idx);
                            }
                        }
                    }
                }

                obj.quantity = taking;
                obj.dropped_at = None;
                if remaining == 0 {
                    state.forget_found(&obj.id);
                }
                if remaining > 0 {
                    // Ids name one stack each; clients key their item lists on them.
                    obj.id = uuid::Uuid::new_v4().to_string();
                }
                if obj.bound_to.is_none() && state.world.object_registry.get(&obj.template_id).is_some_and(|t| t.is_bonded_flag()) {
                    obj.bound_to = Some(char_id.clone());
                }
                let player = state.players.get_mut(&client_id).unwrap();
                add_stacked(&mut player.inventory, obj, &state.world.object_registry);
                let mut out = if taking == 1 {
                    format!("You pick up {}.\n", short)
                } else {
                    format!("You pick up {} x{}.\n", short, taking)
                };
                if taking < wanted {
                    out.push_str("That is as many as you can carry.\n");
                }
                out
            } else {
                // Non-stackable: remove whole object, push to inventory.
                match loc {
                    PlayerLocation::Area { zone_q, zone_r, area_id } => {
                        let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
                        if let Some(area) = state.world.get_area_mut(area_ref) {
                            area.objects.remove(idx);
                        }
                    }
                    PlayerLocation::Room { room_id } => {
                        if let Some(room) = state.world.get_room_mut(room_id) {
                            room.objects.remove(idx);
                        }
                    }
                }
                obj.dropped_at = None;
                state.forget_found(&obj.id);
                // Bind on first pickup for Bonded items.
                if obj.bound_to.is_none() {
                    if let Some(tmpl) = state.world.object_registry.get(&obj.template_id) {
                        if tmpl.is_bonded_flag() {
                            obj.bound_to = Some(char_id);
                        }
                    }
                }
                if let Some(p) = state.players.get_mut(&client_id) {
                    p.inventory.push(obj);
                }
                format!("You pick up {}.\n", short)
            }
        }
    }
}

/// The refusal for something that would take the player over their limit.
pub(super) fn too_heavy(short: &str, client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let carry = &state.stats_cfg.carrying;
    format!("You can't carry {short} as well. You carry {} of the {} you can manage.\n",
        crate::carrying::kg(carry.load(p, &state.world.object_registry)), crate::carrying::kg(carry.limit(p)))
}

pub(super) fn cmd_drop(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (qty_req, name) = parse_qty_target(target);
    let (loc, result) = {
        let player = match state.players.get(&client_id) {
            Some(p) => p,
            None    => return String::new(),
        };
        let registry = &state.world.object_registry;
        let result = best_match(&player.inventory, name, registry).and_then(|idx| {
            let obj = &player.inventory[idx];
            registry.get(&obj.template_id)
                .map(|tmpl| (idx, obj.clone(), tmpl.short.clone(), tmpl.is_stackable()))
        });
        (player.core.location, result)
    };

    match result {
        None => format!("You aren't carrying any '{}'.\n", name),
        Some((idx, mut obj, short, stackable)) => {
            // NoDrop / Quest / Bonded items cannot be dropped.
            if let Some(tmpl) = state.world.object_registry.get(&obj.template_id) {
                if tmpl.is_no_drop() || tmpl.is_bonded_flag() {
                    return format!("You can't drop {}.\n", short);
                }
            }
            if let Some(inner) = undroppable_content(&obj, &state.world.object_registry) {
                return format!("You can't drop {} while it holds {}.\n", short, inner);
            }
            if stackable {
                let held = obj.quantity;
                let dropping = if qty_req == 0 { held } else { qty_req.min(held) };
                let remaining = held - dropping;

                if remaining > 0 {
                    state.players.get_mut(&client_id).unwrap().inventory[idx].quantity = remaining;
                } else {
                    state.players.get_mut(&client_id).unwrap().inventory.remove(idx);
                }

                obj.quantity = dropping;
                let now = state.clock.now();
                obj.dropped_at = Some(now);
                if remaining > 0 {
                    obj.id = uuid::Uuid::new_v4().to_string();
                }
                // Never into a stack this player has not found: that would reveal it.
                let unseen = state.unseen_here(client_id);
                let here = location_objects(loc, &state.world);
                let target = merge_target(here, &obj, &state.world.object_registry)
                    .filter(|&i| !unseen.contains(&here[i].id));
                let floor = match loc {
                    PlayerLocation::Area { zone_q, zone_r, area_id } => state.world
                        .get_area_mut(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
                        .map(|a| &mut a.objects),
                    PlayerLocation::Room { room_id } => state.world.get_room_mut(room_id).map(|r| &mut r.objects),
                };
                let mut landed = obj.id.clone();
                if let Some(floor) = floor {
                    match target {
                        // The stack keeps its older drop time, so adding to it
                        // never puts off its decay.
                        Some(i) => {
                            floor[i].quantity += dropping;
                            landed = floor[i].id.clone();
                        }
                        None    => floor.push(obj),
                    }
                }
                state.mark_found(client_id, &landed);
                if dropping == 1 {
                    format!("You drop {}.\n", short)
                } else {
                    format!("You drop {} x{}.\n", short, dropping)
                }
            } else {
                state.players.get_mut(&client_id).unwrap().inventory.remove(idx);
                state.mark_found(client_id, &obj.id);
                obj.dropped_at = Some(state.clock.now());
                match loc {
                    PlayerLocation::Area { zone_q, zone_r, area_id } => {
                        let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
                        if let Some(area) = state.world.get_area_mut(area_ref) {
                            area.objects.push(obj);
                        }
                    }
                    PlayerLocation::Room { room_id } => {
                        if let Some(room) = state.world.get_room_mut(room_id) {
                            room.objects.push(obj);
                        }
                    }
                }
                format!("You drop {}.\n", short)
            }
        }
    }
}

/// Short name of the first NoDrop/Bonded item inside `obj`, at any depth.
fn undroppable_content(obj: &ObjectInstance, registry: &ObjectRegistry) -> Option<String> {
    obj.contents.iter().find_map(|inner| {
        let tmpl = registry.get(&inner.template_id)?;
        if tmpl.is_no_drop() || tmpl.is_bonded_flag() {
            Some(tmpl.short.clone())
        } else {
            undroppable_content(inner, registry)
        }
    })
}

/// The stack in `objects` that `obj` would join. Items with a player-written
/// name or description never merge, and the rest merge only with a stack that
/// is the same in every other way, since a stack has one condition, state,
/// owner and set of properties. A dropped item joins only dropped stacks, so a
/// stack the world files placed never starts to decay.
pub(super) fn merge_target(objects: &[ObjectInstance], obj: &ObjectInstance, registry: &ObjectRegistry) -> Option<usize> {
    let stacks = registry.get(&obj.template_id).is_some_and(|t| t.is_stackable());
    let plain = |o: &ObjectInstance| o.custom_name.is_none() && o.custom_desc.is_none() && o.contents.is_empty();
    if !stacks || !plain(obj) {
        return None;
    }
    objects.iter().position(|o| o.template_id == obj.template_id && plain(o)
        && o.bound_to == obj.bound_to
        && o.condition == obj.condition
        && o.state == obj.state
        && o.properties == obj.properties
        && o.dropped_at.is_some() == obj.dropped_at.is_some())
}

pub(super) fn add_stacked(objects: &mut Vec<ObjectInstance>, obj: ObjectInstance, registry: &ObjectRegistry) {
    match merge_target(objects, &obj, registry) {
        Some(i) => objects[i].quantity += obj.quantity,
        None    => objects.push(obj),
    }
}

pub(super) fn cmd_inventory(client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };
    let registry = &state.world.object_registry;
    let carry = &state.stats_cfg.carrying;
    // Worn things count too, so the line shows even with empty hands.
    let load = format!("{{c}}Load:{{/}} {} of the {} you can carry.\n",
        crate::carrying::kg(carry.load(player, registry)), crate::carrying::kg(carry.limit(player)));
    if player.inventory.is_empty() {
        return format!("You are carrying nothing.\n{load}");
    }
    let mut out = "You are carrying:\n".to_string();
    for obj in &player.inventory {
        let name = obj.short(registry);
        let tmpl = registry.get(&obj.template_id);
        let tag = if tmpl.is_some_and(|t| t.is_quest()) {
            " {Y}[quest]{/}"
        } else if obj.bound_to.is_some() {
            " {C}[bound]{/}"
        } else {
            ""
        };
        let wt = crate::carrying::kg(carry.weight_of(obj, registry));
        if obj.quantity > 1 {
            out.push_str(&format!("  {} x{} {{K}}[{wt}]{{/}}{}\n", name, obj.quantity, tag));
        } else {
            out.push_str(&format!("  {} ({}) {{K}}[{wt}]{{/}}{}\n", name, obj.condition.colored_label(), tag));
        }
    }
    out.push_str(&load);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::{AreaRef, HexCoord};

    #[test]
    fn dropped_items_decay_but_world_placed_ones_do_not() {
        let mut state = make_state_with_stackables();
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new_stack("scrap", 2));
        execute(Command::Drop("2 scrap".into()), CLIENT, &mut state);
        let floor = &state.world.get_area(start).unwrap().objects;
        let scrap: Vec<_> = floor.iter().filter(|o| o.template_id == "scrap").collect();
        assert_eq!(scrap.len(), 2, "the dropped stack stays apart from the five placed by the world");
        let dropped = scrap.iter().find_map(|o| o.dropped_at).expect("drop time set");

        let day = crate::clock::game_days(1);
        assert!(state.world.decay_dropped(dropped + day, 2 * day).is_empty(), "not yet");
        assert_eq!(state.world.decay_dropped(dropped + 2 * day, 2 * day).len(), 1);
        let left: Vec<u32> = state.world.get_area(start).unwrap().objects.iter()
            .filter(|o| o.template_id == "scrap").map(|o| o.quantity).collect();
        assert_eq!(left, vec![5], "the world's own scrap remains");

        execute(Command::Get("scrap".into()), CLIENT, &mut state);
        assert!(state.players[&CLIENT].inventory.iter().all(|o| o.dropped_at.is_none()));
    }

    #[test]
    fn quest_bonded_and_filled_items_do_not_decay() {
        let mut state = make_state_with_stackables();
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let dated = |mut o: ObjectInstance| { o.dropped_at = Some(0); o };
        let mut bag = ObjectInstance::new("scrap");
        bag.contents.push(ObjectInstance::new("scrap"));
        let mut owned = ObjectInstance::new("scrap");
        owned.bound_to = Some("someone".into());
        let floor = &mut state.world.get_area_mut(start).unwrap().objects;
        floor.clear();
        floor.extend([dated(bag), dated(owned), dated(ObjectInstance::new("scrap"))]);
        assert_eq!(state.world.decay_dropped(crate::clock::game_days(10), crate::clock::game_days(2)).len(), 1);
        assert_eq!(state.world.get_area(start).unwrap().objects.len(), 2);
        state.world.object_registry.get_mut("scrap").unwrap().flags.push(crate::world::object::ObjectFlag::Quest);
        state.world.get_area_mut(start).unwrap().objects.clear();
        state.world.get_area_mut(start).unwrap().objects.push(dated(ObjectInstance::new("scrap")));
        assert!(state.world.decay_dropped(crate::clock::game_days(10), crate::clock::game_days(2)).is_empty());
    }

    #[test]
    fn pickups_stop_at_the_carry_limit_and_inventory_shows_the_load() {
        let mut state = make_state_with_stackables();
        state.players.get_mut(&CLIENT).unwrap().stats.abilities.str = 0;
        state.stats_cfg.carrying.base = 25;
        let (out, _) = execute(Command::Get("scrap".into()), CLIENT, &mut state);
        assert_eq!(out, "You pick up scrap metal x2.\nThat is as many as you can carry.\n", "1 kg each, 2.5 kg allowed");
        let (out, _) = execute(Command::Get("scrap".into()), CLIENT, &mut state);
        assert_eq!(out, "You can't carry scrap metal as well. You carry 2.0 kg of the 2.5 kg you can manage.\n");
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.ends_with("{c}Load:{/} 2.0 kg of the 2.5 kg you can carry.\n"), "{out}");
    }

    #[test]
    fn stacks_merge_only_when_alike() {
        let mut state = make_state_with_stackables();
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let mut worn = ObjectInstance::new("scrap");
        worn.condition = crate::world::object::Condition::Damaged;
        let mut marked = ObjectInstance::new("scrap");
        marked.properties.insert("field".into(), "botany".into());
        state.players.get_mut(&CLIENT).unwrap().inventory = vec![worn, marked];
        execute(Command::Get("scrap".into()), CLIENT, &mut state);
        let inv = &state.players[&CLIENT].inventory;
        assert_eq!(inv.len(), 3, "a damaged stack and a marked one stay apart from fresh scrap");
        assert_eq!(inv.iter().map(|o| o.quantity).sum::<u32>(), 7);
        assert!(state.world.get_area(start).unwrap().objects.iter().all(|o| o.template_id != "scrap"));
    }

    #[test]
    fn a_stackable_bonded_item_is_bound_when_picked_up() {
        let mut state = make_state_with_stackables();
        state.world.object_registry.get_mut("scrap").unwrap().flags.push(crate::world::object::ObjectFlag::Bonded);
        execute(Command::Get("2 scrap".into()), CLIENT, &mut state);
        let owner = state.players[&CLIENT].character_id.clone();
        assert_eq!(state.players[&CLIENT].inventory[0].bound_to.as_deref(), Some(owner.as_str()));
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let floor = &state.world.get_area(start).unwrap().objects;
        assert!(floor.iter().any(|o| o.template_id == "scrap" && o.bound_to.is_none()), "what stays on the floor is unbound");
    }

    #[test]
    fn the_quest_flag_counts_like_the_quest_category() {
        let mut state = make_state_with_stackables();
        state.world.object_registry.get_mut("scrap").unwrap().flags.push(crate::world::object::ObjectFlag::Quest);
        assert!(state.world.object_registry["scrap"].is_no_drop());
        execute(Command::Get("scrap".into()), CLIENT, &mut state);
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("[quest]"), "{out}");
        let (out, _) = execute(Command::Drop("scrap".into()), CLIENT, &mut state);
        assert!(!out.starts_with("You drop"), "{out}");
    }
    
    
    
    
    

    #[test]
    fn inventory_empty() {
        let mut state = make_state();
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("nothing"));
    }

    // --- behavior gates (quest / bonded / no_drop) ---

    #[test]
    fn quest_item_cannot_be_dropped() {
        let mut state = make_state_with_gated_items();
        execute(Command::Get("relic".to_string()), CLIENT, &mut state);
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "relic"));
        let (out, _) = execute(Command::Drop("relic".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't drop"), "got: {out}");
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "relic"));
    }

    #[test]
    fn nodrop_item_cannot_be_dropped() {
        let mut state = make_state_with_gated_items();
        let (out, _) = execute(Command::Drop("key".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't drop"), "got: {out}");
    }

    #[test]
    fn bonded_item_binds_to_picker() {
        let mut state = make_state_with_gated_items();
        execute(Command::Get("pass".to_string()), CLIENT, &mut state);
        let pass = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "pass").unwrap();
        assert_eq!(pass.bound_to.as_deref(), Some("tester"));
    }

    #[test]
    fn bonded_item_cannot_be_dropped() {
        let mut state = make_state_with_gated_items();
        execute(Command::Get("pass".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Drop("pass".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't drop"), "got: {out}");
    }

    #[test]
    fn bonded_item_cannot_be_picked_up_by_another() {
        let mut state = make_state_with_gated_items();
        // Pre-bind the pass to a different character.
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let pass = state.world.get_area_mut(start).unwrap()
            .objects.iter_mut().find(|o| o.template_id == "pass").unwrap();
        pass.bound_to = Some("alice".to_string());

        let (out, _) = execute(Command::Get("pass".to_string()), CLIENT, &mut state);
        assert!(out.contains("belongs to someone else"), "got: {out}");
    }

    #[test]
    fn inventory_colors_the_condition() {
        let mut state = make_state_with_container();
        state.players.get_mut(&CLIENT).unwrap().inventory[1].condition = crate::world::object::Condition::Worn;
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("a canvas bag ({g}good{/})"), "got: {out}");
        assert!(out.contains("a pebble ({Y}worn{/})"), "got: {out}");
    }

    #[test]
    fn equipment_colors_the_condition() {
        let mut state = make_state_with_container();
        let knife = ObjectInstance::new("pebble").with_condition(crate::world::object::Condition::Broken);
        state.players.get_mut(&CLIENT).unwrap().equipment.main_hand = Some(knife);
        let (out, _) = execute(Command::Equipment, CLIENT, &mut state);
        assert!(out.contains("a pebble ({R}broken{/})"), "got: {out}");
    }

    #[test]
    fn quest_items_show_tag_in_inventory() {
        let mut state = make_state_with_gated_items();
        execute(Command::Get("relic".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("[quest]"), "got: {out}");
    }

    #[test]
    fn bonded_items_show_tag_in_inventory() {
        let mut state = make_state_with_gated_items();
        execute(Command::Get("pass".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("[bound]"), "got: {out}");
    }

    // --- stacking (get / drop with qty) ---

    #[test]
    fn get_stackable_merges_into_inventory() {
        let mut state = make_state_with_stackables();
        // Pre-seed inventory with 3 scraps
        let mut seed = ObjectInstance::new("scrap");
        seed.quantity = 3;
        state.players.get_mut(&CLIENT).unwrap().inventory.push(seed);

        let (out, _) = execute(Command::Get("scrap".to_string()), CLIENT, &mut state);
        assert!(out.contains("scrap"), "got: {out}");
        let inv = &state.players[&CLIENT].inventory;
        let stack = inv.iter().find(|o| o.template_id == "scrap").unwrap();
        assert_eq!(stack.quantity, 8, "3 held + 5 floor = 8");
    }

    #[test]
    fn get_partial_quantity_leaves_rest_on_floor() {
        let mut state = make_state_with_stackables();
        let (out, _) = execute(Command::Get("2 scrap".to_string()), CLIENT, &mut state);
        assert!(out.contains("x2"), "got: {out}");
        assert_eq!(state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "scrap").unwrap().quantity, 2);
        // Floor stack should have 3 remaining
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let floor = state.world.get_area(start).unwrap().objects.iter().find(|o| o.template_id == "scrap").unwrap();
        assert_eq!(floor.quantity, 3);
    }

    #[test]
    fn drop_partial_quantity_leaves_rest_in_inventory() {
        let mut state = make_state_with_stackables();
        execute(Command::Get("scrap".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Drop("2 scrap".to_string()), CLIENT, &mut state);
        assert!(out.contains("x2"), "got: {out}");
        assert_eq!(state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "scrap").unwrap().quantity, 3);
    }

    #[test]
    fn drop_stackable_merges_onto_floor_stack() {
        let mut state = make_state_with_stackables();
        execute(Command::Get("scrap".to_string()), CLIENT, &mut state);
        execute(Command::Drop("scrap".to_string()), CLIENT, &mut state);
        // Original 5 dropped back → floor should have 5, merged
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        let floor_qty: u32 = state.world.get_area(start).unwrap().objects.iter()
            .filter(|o| o.template_id == "scrap").map(|o| o.quantity).sum();
        assert_eq!(floor_qty, 5);
    }

    #[test]
    fn inventory_shows_quantity_for_stacks() {
        let mut state = make_state_with_stackables();
        execute(Command::Get("scrap".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("x5"), "got: {out}");
    }

    // --- consume (eat / drink / use) ---

    #[test]
    fn eat_heals_and_removes_item() {
        let mut state = make_state_with_consumables();
        state.players.get_mut(&CLIENT).unwrap().core.health = 60;
        let (out, _) = execute(Command::Eat("ration".to_string()), CLIENT, &mut state);
        assert!(out.contains("consume") || out.contains("ration"), "got: {out}");
        assert_eq!(state.players[&CLIENT].core.health, 80);
        assert!(!state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "ration"));
    }

    #[test]
    fn consume_capped_at_max_health() {
        let mut state = make_state_with_consumables();
        // player starts at full health (100)
        let (_, _) = execute(Command::Eat("ration".to_string()), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.health, state.players[&CLIENT].core.max_health);
    }

    #[test]
    fn use_item_shows_custom_message() {
        let mut state = make_state_with_consumables();
        let (out, _) = execute(Command::UseItem("stimpak".to_string()), CLIENT, &mut state);
        assert!(out.contains("injector"), "got: {out}");
    }

    #[test]
    fn consume_non_consumable_rejected() {
        let mut state = make_state_with_consumables();
        let (out, _) = execute(Command::Eat("rock".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't consume"), "got: {out}");
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "rock"));
    }

    #[test]
    fn consume_missing_item_gives_error() {
        let mut state = make_state_with_consumables();
        let (out, _) = execute(Command::Eat("widget".to_string()), CLIENT, &mut state);
        assert!(out.contains("aren't carrying"), "got: {out}");
    }
}
