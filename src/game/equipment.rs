use super::*;

pub(super) fn cmd_wield(target: &str, client_id: u32, state: &mut GameState) -> String {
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

    if !matches!(tmpl.category, ObjectCategory::Weapon) {
        return format!("You can't wield {}.\n", tmpl.short);
    }

    let player = state.players.get(&client_id).unwrap();
    if let Some(current) = &player.equipment.main_hand {
        let cur_short = current.short(registry).to_string();
        return format!("You are already wielding {}. Remove it first.\n", cur_short);
    }
    let is_two_handed = tmpl.flags.contains(&ObjectFlag::TwoHanded);
    if is_two_handed {
        if let Some(current) = &player.equipment.off_hand {
            let cur_short = current.short(registry).to_string();
            return format!("You need a free off hand — {} is in the way. Remove it first.\n", cur_short);
        }
    }

    let obj = state.players.get_mut(&client_id).unwrap().inventory.remove(idx);
    let short = obj.short(registry).to_string();
    state.players.get_mut(&client_id).unwrap().equipment.main_hand = Some(obj);
    format!("You wield {}.\n", short)
}

pub(super) fn cmd_equip(target: &str, client_id: u32, state: &mut GameState) -> String {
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

    let slot = match tmpl.equip_slot {
        Some(s) if s != EquipSlot::MainHand                  => s,
        _ if matches!(tmpl.category, ObjectCategory::Weapon) => return cmd_wield(target, client_id, state),
        _                                                    => return format!("You can't wear {}.\n", tmpl.short),
    };

    let player = state.players.get(&client_id).unwrap();
    let Some(slot) = player.equipment.free_position(slot) else {
        if slot.positions().len() > 1 {
            return format!("You already wear something on each {}. Remove one first.\n", slot.kind());
        }
        let cur_short = player.equipment.slot(slot).as_ref().map_or("something", |o| o.short(registry)).to_string();
        return format!("You are already wearing {} on your {}. Remove it first.\n", cur_short, slot.label());
    };
    if slot == EquipSlot::OffHand
        && let Some(weapon) = player.equipment.two_handed(registry)
    {
        return format!("{} takes both hands. Remove it first.\n", capitalize(weapon.short(registry)));
    }

    let obj = state.players.get_mut(&client_id).unwrap().inventory.remove(idx);
    let short = obj.short(registry).to_string();
    *state.players.get_mut(&client_id).unwrap().equipment.slot_mut(slot) = Some(obj);
    match slot {
        EquipSlot::OffHand => format!("You hold {} in your off hand.\n", short),
        _                  => format!("You wear {} on your {}.\n", short, slot.label()),
    }
}

pub(super) fn cmd_remove(target: &str, client_id: u32, state: &mut GameState) -> String {
    let registry = &state.world.object_registry;
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };

    let slot = match player.equipment.find_equipped(target, registry) {
        Some(s) => s,
        None    => return format!("You aren't wearing or wielding any '{}'.\n", target),
    };

    let obj = state.players.get_mut(&client_id).unwrap().equipment.slot_mut(slot).take().unwrap();
    let short = obj.short(registry).to_string();
    state.players.get_mut(&client_id).unwrap().inventory.push(obj);
    format!("You remove {}.\n", short)
}

pub(super) fn cmd_equipment(client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };
    let registry = &state.world.object_registry;
    let carry = &state.stats_cfg.carrying;
    let mut out = "{Y}Equipment{/}\n".to_string();
    for slot in EquipSlot::all() {
        let entry = match player.equipment.slot(slot) {
            Some(obj) => {
                let wt = crate::carrying::kg(carry.weight_of(obj, registry));
                format!("{} ({}) {{K}}[{wt}]{{/}}", obj.short(registry), obj.condition.colored_label())
            }
            None      => "\u{2014}".to_string(),
        };
        out.push_str(&format!("  {:<19}{}\n", format!("{}:", slot.label()), entry));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    
    
    use crate::world::object::ObjectCategory;
    
    
    

    // --- equip (wield / wear / remove / equipment) ---

    #[test]
    fn wield_moves_weapon_to_main_hand() {
        let mut state = make_state_with_equip_items();
        let (out, _) = execute(Command::Wield("knife".to_string()), CLIENT, &mut state);
        assert!(out.contains("wield"), "got: {out}");
        assert!(state.players[&CLIENT].equipment.main_hand.is_some());
        assert!(!state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "knife"));
    }

    #[test]
    fn wield_blocked_when_hand_occupied() {
        let mut state = make_state_with_equip_items();
        execute(Command::Wield("knife".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Wield("baton".to_string()), CLIENT, &mut state);
        assert!(out.contains("already wielding"), "got: {out}");
        assert_eq!(state.players[&CLIENT].equipment.main_hand.as_ref().unwrap().template_id, "knife");
    }

    #[test]
    fn wield_non_weapon_rejected() {
        let mut state = make_state_with_equip_items();
        let (out, _) = execute(Command::Wield("vest".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't wield"), "got: {out}");
    }

    #[test]
    fn wear_moves_armor_to_correct_slot() {
        let mut state = make_state_with_equip_items();
        let (out, _) = execute(Command::Equip("vest".to_string()), CLIENT, &mut state);
        assert!(out.contains("wear"), "got: {out}");
        assert!(state.players[&CLIENT].equipment.torso.is_some());
    }

    #[test]
    fn wear_blocked_when_slot_occupied() {
        let mut state = make_state_with_equip_items();
        execute(Command::Equip("vest".to_string()), CLIENT, &mut state);
        // Add a second vest to inventory to try wearing
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("vest"));
        let (out, _) = execute(Command::Equip("vest".to_string()), CLIENT, &mut state);
        assert!(out.contains("already wearing"), "got: {out}");
    }

    #[test]
    fn two_rings_go_on_two_fingers() {
        let mut state = make_state_with_equip_items();
        give_gear(&mut state, &[("band", "ring", false), ("signet", "ring", false), ("opal", "ring", false)]);
        let wear = |s: &mut GameState, what: &str| execute(Command::Equip(what.into()), CLIENT, s).0;
        assert_eq!(wear(&mut state, "band"), "You wear a band on your left ring finger.\n");
        assert_eq!(wear(&mut state, "signet"), "You wear a signet on your right ring finger.\n");
        assert_eq!(wear(&mut state, "opal"), "You already wear something on each ring finger. Remove one first.\n");
        execute(Command::Remove("band".into()), CLIENT, &mut state);
        assert_eq!(wear(&mut state, "opal"), "You wear a opal on your left ring finger.\n");
        let out = execute(Command::Equipment, CLIENT, &mut state).0;
        assert!(out.contains("  left ring finger:  a opal (") && out.contains("  right ring finger: a signet ("), "{out}");
    }

    #[test]
    fn the_off_hand_stays_free_under_a_two_handed_weapon() {
        let mut state = make_state_with_equip_items();
        give_gear(&mut state, &[("rifle", "weapon", true), ("buckler", "off_hand", false)]);
        execute(Command::Wield("rifle".into()), CLIENT, &mut state);
        let out = execute(Command::Equip("buckler".into()), CLIENT, &mut state).0;
        assert_eq!(out, "A rifle takes both hands. Remove it first.\n");
        assert!(state.players[&CLIENT].equipment.off_hand.is_none());
    }

    #[test]
    fn a_worn_backpack_holds_things() {
        let mut state = make_state_with_equip_items();
        give_gear(&mut state, &[("pack", "back", false), ("belt", "waist", false)]);
        state.world.object_registry.get_mut("pack").unwrap().capacity = 50;
        assert_eq!(execute(Command::Equip("pack".into()), CLIENT, &mut state).0, "You wear a pack on your back.\n");
        assert_eq!(execute(Command::Equip("belt".into()), CLIENT, &mut state).0, "You wear a belt on your waist.\n");
        let put = Command::PutIn { item: "gloves".into(), container: "pack".into() };
        assert_eq!(execute(put, CLIENT, &mut state).0, "You put work gloves in a pack.\n");
        assert_eq!(state.players[&CLIENT].equipment.back.as_ref().unwrap().contents.len(), 1);
        assert!(execute(Command::LookIn("pack".into()), CLIENT, &mut state).0.contains("work gloves"));
        let get = Command::GetFrom { item: "gloves".into(), container: "pack".into() };
        assert!(execute(get, CLIENT, &mut state).0.contains("work gloves"));
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "gloves"));
        let put = Command::PutIn { item: "vest".into(), container: "belt".into() };
        assert!(execute(put, CLIENT, &mut state).0.contains("isn't a container"), "a worn non-container is named as such");
    }

    #[test]
    fn equip_wields_a_weapon_and_refuses_what_has_no_slot() {
        let mut state = make_state_with_equip_items();
        let (out, _) = execute(Command::Equip("knife".to_string()), CLIENT, &mut state);
        assert!(out.contains("You wield"), "got: {out}");
        assert_eq!(state.players[&CLIENT].equipment.main_hand.as_ref().unwrap().template_id, "knife");
        give_gear(&mut state, &[("rock", "head", false)]);
        state.world.object_registry.get_mut("rock").unwrap().equip_slot = None;
        state.world.object_registry.get_mut("rock").unwrap().category = ObjectCategory::Tool;
        let (out, _) = execute(Command::Equip("rock".to_string()), CLIENT, &mut state);
        assert_eq!(out, "You can't wear a rock.\n");
    }

    #[test]
    fn remove_returns_item_to_inventory() {
        let mut state = make_state_with_equip_items();
        execute(Command::Equip("gloves".to_string()), CLIENT, &mut state);
        assert!(state.players[&CLIENT].equipment.hands.is_some());
        let (out, _) = execute(Command::Remove("gloves".to_string()), CLIENT, &mut state);
        assert!(out.contains("remove"), "got: {out}");
        assert!(state.players[&CLIENT].equipment.hands.is_none());
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "gloves"));
    }

    #[test]
    fn remove_not_equipped_gives_error() {
        let mut state = make_state_with_equip_items();
        let (out, _) = execute(Command::Remove("knife".to_string()), CLIENT, &mut state);
        assert!(out.contains("aren't wearing"), "got: {out}");
    }

    #[test]
    fn equipment_shows_all_slots() {
        let mut state = make_state_with_equip_items();
        execute(Command::Wield("knife".to_string()), CLIENT, &mut state);
        let (out, _) = execute(Command::Equipment, CLIENT, &mut state);
        assert!(out.contains("main hand"), "got: {out}");
        assert!(out.contains("hunting knife"), "got: {out}");
    }
}
